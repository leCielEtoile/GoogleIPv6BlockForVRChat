use gpui::{
    div, prelude::*, px, rgb, size, Bounds, Context, Div, FontWeight, Hsla, KeyDownEvent, Role,
    SharedString, Stateful, Task, TitlebarOptions, Toggled, Window, WindowAppearance, WindowBounds,
    WindowHandle, WindowOptions,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::Arc;
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    task::spawn_blocking,
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{IsIconic, ShowWindowAsync, SW_HIDE, SW_RESTORE},
};

use crate::{
    autostart::{Autostart, AutostartError, Registration},
    connection_test::{self, TestOutcome},
    firewall,
    google_ip::{self, Ipv6Cidr},
    launch::Launch,
    log_manager::LogManager,
    process_monitor,
    settings::Settings,
    state::{retry_delay, AutostartState, Blocking, Operation, Status, VRChatLink},
    tray::{TrayAction, TrayHandle},
    update_check::{self, Trigger, UpdateState, Version},
};

// 常駐したままでも脆弱性の修正に気付けるよう、定期的に確認する
const UPDATE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_hours(24);

const WINDOW_TITLE: &str = "Google IPv6 Block Tool for VRChat";

// Windows 標準の日本語フォント(優先順)
const FONT_CANDIDATES: [&str; 4] = ["BIZ UDGothic", "Yu Gothic UI", "Meiryo UI", "MS UI Gothic"];

// GUI → バックグラウンドへの指示
pub enum AppCommand {
    Initialize,
    Run(Operation),
}

// バックグラウンド → GUI への通知
pub enum AppEvent {
    InitializeDone {
        blocking: Blocking,
        /// 取得できた範囲の数、または取得に失敗した理由。
        ranges: Result<usize, String>,
    },
    InitializeFailed(String),
    BlockingEnabled,
    BlockingDisabled,
    TestResult(TestOutcome),
    OperationFailed(String),
    VRChatStateChanged {
        running: bool,
    },
    AutostartUpdated {
        registration: Registration,
        message: Option<(String, Tone)>,
    },
    UpdateChecked {
        latest: Option<Version>,
        trigger: Trigger,
    },
}

/// 文字色の意味。実際の色はライト/ダークに応じて決める。
#[derive(Clone, Copy)]
pub enum Tone {
    Muted,
    Ok,
    Warn,
    Error,
}

impl Tone {
    fn color(self, dark: bool) -> Hsla {
        let hex = match (self, dark) {
            (Tone::Muted, false) => 0x606060,
            (Tone::Muted, true) => 0xa8a8a8,
            (Tone::Ok, false) => 0x1b7a2f,
            (Tone::Ok, true) => 0x6fd08c,
            (Tone::Warn, false) => 0xa85f00,
            (Tone::Warn, true) => 0xf0a840,
            (Tone::Error, false) => 0xc62828,
            (Tone::Error, true) => 0xff7b72,
        };
        rgb(hex).into()
    }
}

struct AppState {
    is_admin: bool,
    status: Status,
    message: SharedString,
    message_tone: Tone,
    vrchat: VRChatLink,
    autostart: AutostartState,
    update: UpdateState,
}

pub struct AppView {
    state: AppState,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    event_tx: mpsc::UnboundedSender<AppEvent>,
    tray: Option<TrayHandle>,
    settings: Settings,
    autostart: Arc<Autostart>,
    launch: Arc<Launch>,
    auto_block: watch::Sender<bool>,
    log: Arc<LogManager>,
    rt: Handle,
    font: SharedString,
    initialize_failures: u32,
    /// 初期化の自動再試行の待機。破棄すると取り消される。
    retry: Option<Task<()>>,
    /// VRChat に合わせた操作の再試行の待機。破棄すると取り消される。
    vrchat_retry: Option<Task<()>>,
    /// Windows の通知を出せた版。
    notified: Option<Version>,
}

pub fn open_window(
    cx: &mut gpui::App,
    rt: Handle,
    autostart: Autostart,
    launch: Launch,
) -> Task<gpui::Result<WindowHandle<AppView>>> {
    let bounds = Bounds::centered(None, size(px(400.0), px(500.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(WINDOW_TITLE.into()),
                ..Default::default()
            }),
            is_resizable: false,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| AppView::new(window, cx, rt, autostart, launch)),
    )
}

impl AppView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        rt: Handle,
        autostart: Autostart,
        launch: Launch,
    ) -> Self {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<AppCommand>();
        let (event_tx, mut event_rx) = mpsc::unbounded_channel::<AppEvent>();
        let (tray_tx, mut tray_rx) = mpsc::unbounded_channel::<TrayAction>();

        let log = Arc::new(LogManager::new(&launch.data_dir));

        // バックグラウンドワーカー
        let log_worker = Arc::clone(&log);
        let event_tx_worker = event_tx.clone();
        rt.spawn(async move {
            let mut ipv6_cache: Vec<Ipv6Cidr> = Vec::new();

            while let Some(cmd) = cmd_rx.recv().await {
                let result = match cmd {
                    AppCommand::Initialize => worker_initialize(&log_worker, &mut ipv6_cache).await,
                    AppCommand::Run(Operation::Enable) => {
                        worker_enable(&log_worker, &mut ipv6_cache).await
                    }
                    AppCommand::Run(Operation::Disable) => worker_disable(&log_worker).await,
                    AppCommand::Run(Operation::Test) => worker_test(&log_worker).await,
                };
                event_tx_worker.send(result).ok();
            }
        });

        // 設定読み込み
        let settings = Settings::load(&launch.data_dir);
        let (auto_block, mut auto_block_rx) = watch::channel(settings.auto_block_with_vrchat);

        // VRChat 監視タスク
        let event_tx_monitor = event_tx.clone();
        rt.spawn(async move {
            let mut prev_running = false;
            loop {
                tokio::select! {
                    () = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                    // 設定を切り替えたら、オンに戻したときに改めて知らせられるよう最初から見直す
                    changed = auto_block_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        prev_running = false;
                    }
                }
                if !*auto_block_rx.borrow() {
                    continue;
                }
                let running = spawn_blocking(|| process_monitor::is_process_running("VRChat.exe"))
                    .await
                    .unwrap_or(false);
                if running != prev_running {
                    prev_running = running;
                    event_tx_monitor
                        .send(AppEvent::VRChatStateChanged { running })
                        .ok();
                }
            }
        });

        // 開発用ビルドは版の比較ができないため、自動では確認しない
        if update_check::current().is_some() {
            let log_update = Arc::clone(&log);
            let event_tx_update = event_tx.clone();
            rt.spawn(async move {
                loop {
                    let event = check_update(&log_update, Trigger::Automatic).await;
                    event_tx_update.send(event).ok();
                    tokio::time::sleep(UPDATE_CHECK_INTERVAL).await;
                }
            });
        }

        // 登録済みの自動起動を、現在の exe とフォルダーに合わせる
        let autostart = Arc::new(autostart);
        let launch = Arc::new(launch);
        rt.spawn({
            let (autostart, launch) = (Arc::clone(&autostart), Arc::clone(&launch));
            let (log, event_tx) = (Arc::clone(&log), event_tx.clone());
            async move {
                let result = autostart.refresh(&launch).await.map(|previous| {
                    (previous == Registration::LegacyRunKey)
                        .then_some("自動起動の登録を新しい方式に移行しました。")
                });
                event_tx
                    .send(autostart_updated(&autostart, &log, result).await)
                    .ok();
            }
        });

        // ワーカーからの通知を画面へ反映
        cx.spawn(async move |this, cx| {
            while let Some(event) = event_rx.recv().await {
                let updated = this.update(cx, |this, cx| {
                    this.handle_event(event, cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        // トレイ操作の処理
        cx.spawn_in(window, async move |_, cx| {
            while let Some(action) = tray_rx.recv().await {
                let handled = cx.update(|window, cx| match action {
                    TrayAction::Show => restore_from_tray(window),
                    TrayAction::Quit => cx.quit(),
                });
                if handled.is_err() {
                    break;
                }
            }
        })
        .detach();

        let tray = TrayHandle::new(tray_tx)
            .inspect_err(|e| log.log(&format!("トレイアイコン作成エラー: {e}")))
            .ok();

        // 最小化 → 非表示（トレイへ）。トレイがないと復帰できないため、その場合は通常の最小化に留める
        if tray.is_some() {
            cx.observe_window_visibility(window, |_, _, window, _| hide_if_minimized(window))
                .detach();
        }
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();

        let installed = cx.text_system().all_font_names();
        let font = FONT_CANDIDATES
            .into_iter()
            .find(|name| installed.iter().any(|f| f == name))
            .unwrap_or("Segoe UI")
            .into();

        cmd_tx.send(AppCommand::Initialize).ok();

        Self {
            state: AppState {
                is_admin: crate::is_administrator(),
                status: Status::Initializing,
                message: "初期化中...".into(),
                message_tone: Tone::Muted,
                vrchat: VRChatLink::default(),
                autostart: AutostartState::Busy,
                update: UpdateState::NotChecked,
            },
            cmd_tx,
            event_tx,
            tray,
            settings,
            autostart,
            launch,
            auto_block,
            log,
            rt,
            font,
            initialize_failures: 0,
            retry: None,
            vrchat_retry: None,
            notified: None,
        }
    }

    fn set_message(&mut self, message: impl Into<SharedString>, tone: Tone) {
        self.state.message = message.into();
        self.state.message_tone = tone;
    }

    fn set_idle(&mut self, blocking: Blocking) {
        self.state.status = Status::Idle(blocking);
        if let Some(tray) = &self.tray {
            tray.update_tooltip(blocking);
        }
    }

    fn start(&mut self, operation: Operation, message: &'static str) {
        self.state.status = self.state.status.start();
        self.set_message(message, Tone::Muted);
        self.cmd_tx.send(AppCommand::Run(operation)).ok();
    }

    fn initialize(&mut self) {
        self.state.status = Status::Initializing;
        self.set_message("初期化中...", Tone::Muted);
        self.cmd_tx.send(AppCommand::Initialize).ok();
    }

    fn schedule_retry(&mut self, cx: &mut Context<Self>) {
        let delay = retry_delay(self.initialize_failures);
        self.initialize_failures = self.initialize_failures.saturating_add(1);
        self.retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                this.initialize();
                cx.notify();
            })
            .ok();
        }));
    }

    fn retry_now(&mut self, cx: &mut Context<Self>) {
        // 再描画前の連打で二重に始めないよう、押下時にも判定する
        if self.state.status == Status::InitializeFailed {
            self.retry = None;
            self.initialize();
            cx.notify();
        }
    }

    fn follow_vrchat(&mut self, operation: Option<Operation>) {
        let Some(operation) = operation else {
            return;
        };
        let message = if self.state.vrchat.is_running() {
            "VRChat検出: IPv6ブロックを有効化中..."
        } else {
            "VRChat終了: IPv6ブロックを無効化中..."
        };
        self.start(operation, message);
    }

    fn handle_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::InitializeDone { blocking, ranges } => {
                self.initialize_failures = 0;
                self.set_idle(blocking);
                match ranges {
                    Ok(count) => {
                        self.set_message(format!("初期化完了 (IPv6範囲: {count}件)"), Tone::Muted);
                    }
                    // 範囲がなくても解除はできるため、操作は止めない
                    Err(e) => self.set_message(
                        format!(
                            "IPv6範囲を取得できませんでした。有効化するときに取得し直します。\n{e}"
                        ),
                        Tone::Warn,
                    ),
                }
            }
            AppEvent::InitializeFailed(msg) => {
                self.state.status = Status::InitializeFailed;
                self.set_message(format!("エラー: {msg}\n自動で再試行します。"), Tone::Error);
                self.schedule_retry(cx);
            }
            AppEvent::BlockingEnabled => {
                self.state.vrchat.succeeded();
                self.set_idle(Blocking::On);
                self.set_message("IPv6ブロックを有効化しました。", Tone::Muted);
            }
            AppEvent::BlockingDisabled => {
                self.state.vrchat.succeeded();
                self.set_idle(Blocking::Off);
                self.set_message("IPv6ブロックを無効化しました。", Tone::Muted);
            }
            AppEvent::TestResult(outcome) => {
                self.state.status = self.state.status.finish();
                let (message, tone) = match outcome {
                    TestOutcome::Blocked => ("✓ IPv6ブロックが正常に機能しています。", Tone::Ok),
                    TestOutcome::NotBlocked => {
                        ("⚠ IPv6ブロックが機能していません。", Tone::Error)
                    }
                    TestOutcome::NoIpv6 => (
                        "この回線ではIPv6を使えないため、確認できません。ブロックの設定は有効です。",
                        Tone::Warn,
                    ),
                };
                self.set_message(message, tone);
            }
            AppEvent::OperationFailed(msg) => {
                self.state.status = self.state.status.finish();
                let retry = self.state.vrchat.failed();
                let suffix = if retry.is_some() {
                    "\n自動で再試行します。"
                } else {
                    ""
                };
                self.set_message(format!("エラー: {msg}{suffix}"), Tone::Error);
                if let Some(delay) = retry {
                    self.vrchat_retry = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(delay).await;
                        this.update(cx, |this, cx| {
                            let operation = this.state.vrchat.retry(this.state.status);
                            this.follow_vrchat(operation);
                            cx.notify();
                        })
                        .ok();
                    }));
                }
            }
            AppEvent::VRChatStateChanged { running } => {
                // 設定をオフにする直前に検出したものは捨てる
                if self.settings.auto_block_with_vrchat {
                    self.vrchat_retry = None;
                    let operation = self.state.vrchat.changed(running, self.state.status);
                    self.follow_vrchat(operation);
                }
            }
            // 進行中のブロック操作とは無関係のため、状態は変えない
            AppEvent::AutostartUpdated {
                registration,
                message,
            } => {
                self.state.autostart = match registration {
                    Registration::Task => AutostartState::On,
                    Registration::None | Registration::LegacyRunKey => AutostartState::Off,
                };
                if let Some((message, tone)) = message {
                    self.set_message(message, tone);
                }
            }
            AppEvent::UpdateChecked { latest, trigger } => self.apply_update_check(latest, trigger),
        }

        // 初期化中や処理中に VRChat の状態が変わっていれば、手が空いた時点で反映する
        let operation = self.state.vrchat.settled(self.state.status);
        self.follow_vrchat(operation);
    }

    fn apply_update_check(&mut self, latest: Option<Version>, trigger: Trigger) {
        self.state.update = self
            .state
            .update
            .after_check(update_check::current(), latest, trigger);
        let UpdateState::Available(version) = self.state.update else {
            return;
        };
        // 同じ版を毎日通知しない。通知に失敗したときは、次の確認で改めて知らせる
        if self.notified == Some(version) {
            return;
        }
        let shown = match (trigger, &self.tray) {
            (Trigger::Manual, _) => true, // 画面を見ている
            (Trigger::Automatic, None) => false,
            (Trigger::Automatic, Some(tray)) => tray
                .notify(
                    &format!("{version} が公開されています"),
                    "画面を開くと、ダウンロードページへ進めます。",
                )
                .inspect_err(|e| self.log.log(&format!("通知エラー: {e}")))
                .is_ok(),
        };
        if shown {
            self.notified = Some(version);
        }
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        if self.state.update == UpdateState::Checking {
            return;
        }
        self.state.update = UpdateState::Checking;
        let log = Arc::clone(&self.log);
        let event_tx = self.event_tx.clone();
        self.rt.spawn(async move {
            event_tx
                .send(check_update(&log, Trigger::Manual).await)
                .ok();
        });
        cx.notify();
    }

    fn open_download_page(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = update_check::open_download_page() {
            self.log.log(&format!("ダウンロードページ表示エラー: {e}"));
            self.set_message(format!("エラー: {e}"), Tone::Error);
            cx.notify();
        }
    }

    fn toggle_operation(&self) -> Option<Operation> {
        self.state
            .status
            .toggle_operation()
            .filter(|_| self.state.is_admin)
    }

    fn toggle_blocking(&mut self, cx: &mut Context<Self>) {
        // 再描画前の連打で二重に送らないよう、押下時にも判定する
        if let Some(operation) = self.toggle_operation() {
            // 利用者の操作を優先し、VRChat に合わせた再試行で上書きしない
            self.vrchat_retry = None;
            self.start(operation, "処理中...");
            cx.notify();
        }
    }

    fn test_connection(&mut self, cx: &mut Context<Self>) {
        if let Some(operation) = self.state.status.test_operation() {
            self.start(operation, "接続テスト中...");
            cx.notify();
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.launch.data_dir) {
            self.log.log(&format!("設定保存エラー: {e}"));
            self.set_message(format!("設定を保存できませんでした: {e}"), Tone::Error);
        }
    }

    fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let Some(enable) = self.state.autostart.toggle() else {
            return;
        };
        self.state.autostart = AutostartState::Busy;
        let (autostart, launch) = (Arc::clone(&self.autostart), Arc::clone(&self.launch));
        let (log, event_tx) = (Arc::clone(&self.log), self.event_tx.clone());
        self.rt.spawn(async move {
            let (result, done) = if enable {
                (
                    autostart.enable(&launch).await,
                    "自動起動を有効にしました。",
                )
            } else {
                (autostart.disable().await, "自動起動を無効にしました。")
            };
            let result = result.map(|()| Some(done));
            event_tx
                .send(autostart_updated(&autostart, &log, result).await)
                .ok();
        });
        cx.notify();
    }

    fn toggle_auto_block(&mut self, cx: &mut Context<Self>) {
        let enabled = !self.settings.auto_block_with_vrchat;
        self.settings.auto_block_with_vrchat = enabled;
        self.save_settings();
        self.state.vrchat = VRChatLink::default();
        self.vrchat_retry = None;
        self.auto_block.send(enabled).ok();
        self.log.log(&format!(
            "VRChat自動ブロック設定変更: {}",
            if enabled { "有効化" } else { "無効化" }
        ));
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let (bg, fg, line) = if dark {
            (rgb(0x1f1f1f), rgb(0xf0f0f0), rgb(0x505050))
        } else {
            (rgb(0xf8f8f8), rgb(0x202020), rgb(0xc8c8c8))
        };

        // 権限ラベル
        let (priv_text, priv_tone) = if self.state.is_admin {
            ("✓ 管理者権限で実行中", Tone::Ok)
        } else {
            ("⚠ 制限モード（管理者権限なし）", Tone::Warn)
        };

        // ステータスラベル
        let (status_text, status_tone) = match self.state.status {
            Status::Initializing => ("初期化中...", Tone::Muted),
            Status::InitializeFailed => ("初期化失敗", Tone::Error),
            Status::Idle(Blocking::On) | Status::Working(Blocking::On) => {
                ("IPv6ブロック: 有効", Tone::Ok)
            }
            Status::Idle(Blocking::Off) | Status::Working(Blocking::Off) => {
                ("IPv6ブロック: 無効", Tone::Error)
            }
        };

        let can_retry = self.state.status == Status::InitializeFailed;
        let (toggle_text, toggle_color) = if can_retry {
            ("再試行", 0x1976d2)
        } else if self.state.is_admin {
            match self.state.status.blocking() {
                Some(Blocking::On) => ("無効化", 0xd32f2f),
                Some(Blocking::Off) | None => ("有効化", 0x2e7d32),
            }
        } else {
            ("権限不足", 0x757575)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .p_3()
            .bg(bg)
            .text_color(fg)
            .font_family(self.font.clone())
            .text_size(px(13.0))
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            })
            .child(div().text_color(priv_tone.color(dark)).child(priv_text))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_3()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(status_tone.color(dark))
                            .child(status_text),
                    )
                    .child(
                        button(
                            "toggle",
                            toggle_text,
                            toggle_color,
                            can_retry || self.toggle_operation().is_some(),
                        )
                        .w(px(140.0))
                        .h(px(40.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if can_retry {
                                this.retry_now(cx);
                            } else {
                                this.toggle_blocking(cx);
                            }
                        })),
                    )
                    .child(
                        button(
                            "test",
                            "IPv6ブロック確認",
                            0x1976d2,
                            self.state.status.test_operation().is_some(),
                        )
                        .w(px(140.0))
                        .h(px(36.0))
                        .on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))),
                    ),
            )
            .child(
                // エラー文が長くても設定欄を押し出さないよう、この領域内でスクロールさせる
                div()
                    .id("message")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_center()
                    .text_color(self.state.message_tone.color(dark))
                    .child(self.state.message.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(line)
                    .child(div().font_weight(FontWeight::BOLD).child("設定"))
                    .child(
                        checkbox(
                            "autostart",
                            "OS起動時に自動起動",
                            self.state.autostart == AutostartState::On,
                            line.into(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_autostart(cx))),
                    )
                    .child(
                        div()
                            .pl_6()
                            .text_size(px(11.0))
                            .text_color(Tone::Muted.color(dark))
                            .child(match self.state.autostart {
                                AutostartState::Busy => "確認中...",
                                AutostartState::On => "オフにすると、登録とコピーした exe を削除します",
                                AutostartState::Off => {
                                    "タスクスケジューラに登録し、Program Files に exe をコピーします"
                                }
                            }),
                    )
                    .child(
                        checkbox(
                            "auto-block",
                            "VRChat起動時に自動ブロック",
                            self.settings.auto_block_with_vrchat,
                            line.into(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_auto_block(cx))),
                    )
                    .when(self.settings.auto_block_with_vrchat, |el| {
                        // VRChat 検出状態インジケーター
                        let (text, tone) = if self.state.vrchat.is_running() {
                            ("VRChat: 実行中", Tone::Ok)
                        } else {
                            ("VRChat: 未検出", Tone::Muted)
                        };
                        el.child(div().pl_6().text_color(tone.color(dark)).child(text))
                    }),
            )
            .child(self.render_update(dark, line.into(), cx))
    }
}

impl AppView {
    fn render_update(&self, dark: bool, line: Hsla, cx: &mut Context<Self>) -> Div {
        let current = update_check::current()
            .map_or_else(|| "開発用ビルド".to_owned(), |version| version.to_string());
        let (text, tone) = match self.state.update {
            UpdateState::NotChecked => (current, Tone::Muted),
            UpdateState::Checking => (format!("{current}(確認中...)"), Tone::Muted),
            UpdateState::UpToDate => (format!("{current}(最新です)"), Tone::Muted),
            UpdateState::Failed => (format!("{current}(確認できませんでした)"), Tone::Warn),
            UpdateState::Available(latest) => (format!("{latest} が公開されています"), Tone::Warn),
        };
        let action = if matches!(self.state.update, UpdateState::Available(_)) {
            button("open-download", "ダウンロードページを開く", 0x1976d2, true)
                .on_click(cx.listener(|this, _, _, cx| this.open_download_page(cx)))
        } else {
            button(
                "check-update",
                "更新を確認",
                0x616161,
                self.state.update != UpdateState::Checking,
            )
            .on_click(cx.listener(|this, _, _, cx| this.check_update(cx)))
        };

        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .mt_3()
            .pt_3()
            .border_t_1()
            .border_color(line)
            .child(div().text_color(tone.color(dark)).child(text))
            .child(action.px_2().h(px(28.0)))
    }
}

// ─── UI 部品 ──────────────────────────────────────────────

const FOCUS_COLOR: u32 = 0x4f9cf9;

fn button(id: &'static str, label: &'static str, color: u32, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_2()
        .border_color(rgb(color))
        .bg(rgb(color))
        .text_color(rgb(0xffffff))
        .child(label)
        .map(|el| {
            if enabled {
                el.tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .active(|s| s.opacity(0.75))
                    .focus_visible(|s| s.border_color(rgb(FOCUS_COLOR)))
            } else {
                el.opacity(0.4)
            }
        })
}

fn checkbox(id: &'static str, label: &'static str, checked: bool, line: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .rounded_sm()
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|s| s.border_color(rgb(FOCUS_COLOR)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_4()
                .rounded_sm()
                .border_1()
                .border_color(line)
                .text_size(px(11.0))
                .when(checked, |el| {
                    el.bg(rgb(0x1976d2)).text_color(rgb(0xffffff)).child("✓")
                }),
        )
        .child(label)
}

// ─── トレイ格納・復帰 ─────────────────────────────────────
// gpui は Windows でのウィンドウ非表示に対応していないため、Win32 API を直接使う。
// 描画中の再入を避けるため、非同期版の ShowWindowAsync を使う。

fn hwnd(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?.as_raw();
    if let RawWindowHandle::Win32(handle) = handle {
        Some(HWND(handle.hwnd.get() as *mut _))
    } else {
        None
    }
}

fn hide_if_minimized(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_HIDE);
            }
        }
    }
}

fn restore_from_tray(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
    }
    window.activate_window();
}

// ─── ワーカー関数 ──────────────────────────────────────────

/// 操作の成否によらず、画面には実際の登録を表示する。
async fn autostart_updated(
    autostart: &Autostart,
    log: &LogManager,
    result: Result<Option<&'static str>, AutostartError>,
) -> AppEvent {
    let current = autostart.registration().await;
    let message = match (&result, &current) {
        (Ok(done), Ok(_)) => done.map(|done| (done.to_owned(), Tone::Muted)),
        (Err(e), _) | (Ok(_), Err(e)) => Some((format!("自動起動設定エラー: {e}"), Tone::Error)),
    };
    if let Some((message, _)) = &message {
        log.log(message);
    }
    AppEvent::AutostartUpdated {
        registration: current.unwrap_or(Registration::None),
        message,
    }
}

async fn check_update(log: &LogManager, trigger: Trigger) -> AppEvent {
    let latest = match update_check::fetch_latest().await {
        Ok(version) => {
            log.log(&format!("更新確認: 最新版は {version}"));
            Some(version)
        }
        Err(e) => {
            log.log(&format!("更新確認に失敗: {e}"));
            None
        }
    };
    AppEvent::UpdateChecked { latest, trigger }
}

async fn worker_initialize(log: &LogManager, cache: &mut Vec<Ipv6Cidr>) -> AppEvent {
    log.log("アプリケーション初期化開始");
    let blocking = match firewall::current_blocking().await {
        Ok(blocking) => blocking,
        Err(e) => {
            log.log_error("ファイアウォール確認エラー", &e);
            return AppEvent::InitializeFailed(e.to_string());
        }
    };
    let ranges = load_ranges(log, cache).await;
    if blocking == Blocking::On && ranges.is_ok() {
        // 規則は前回の範囲のままなので、Google の変更に追従させる
        match firewall::update_ranges(cache).await {
            Ok(()) => log.log("IPv6ブロックの範囲を更新しました"),
            Err(e) => log.log_error("IPv6ブロックの範囲の更新エラー", &e),
        }
    }
    AppEvent::InitializeDone { blocking, ranges }
}

async fn load_ranges(log: &LogManager, cache: &mut Vec<Ipv6Cidr>) -> Result<usize, String> {
    match google_ip::load_ipv6_ranges().await {
        Ok(ranges) => {
            log.log(&format!("IPv6範囲取得完了: {}件", ranges.len()));
            *cache = ranges;
            Ok(cache.len())
        }
        Err(e) => {
            log.log_error("IPv6範囲取得エラー", &e);
            Err(e.to_string())
        }
    }
}

async fn worker_enable(log: &LogManager, cache: &mut Vec<Ipv6Cidr>) -> AppEvent {
    log.log("IPv6ブロック有効化開始");
    if cache.is_empty() {
        if let Err(e) = load_ranges(log, cache).await {
            return AppEvent::OperationFailed(e);
        }
    }
    match firewall::enable_blocking(cache).await {
        Ok(()) => {
            log.log("IPv6ブロック有効化完了");
            AppEvent::BlockingEnabled
        }
        Err(e) => {
            log.log_error("IPv6ブロック有効化エラー", &e);
            AppEvent::OperationFailed(e.to_string())
        }
    }
}

async fn worker_disable(log: &LogManager) -> AppEvent {
    log.log("IPv6ブロック無効化開始");
    match firewall::disable_blocking().await {
        Ok(()) => {
            log.log("IPv6ブロック無効化完了");
            AppEvent::BlockingDisabled
        }
        Err(e) => {
            log.log_error("IPv6ブロック無効化エラー", &e);
            AppEvent::OperationFailed(e.to_string())
        }
    }
}

async fn worker_test(log: &LogManager) -> AppEvent {
    log.log("IPv6ブロック確認テスト開始");
    match connection_test::test_ipv6_block().await {
        Ok(outcome) => {
            let text = match outcome {
                TestOutcome::Blocked => "ブロック済み",
                TestOutcome::NotBlocked => "未ブロック",
                TestOutcome::NoIpv6 => "IPv6を使えない回線",
            };
            log.log(&format!("テスト結果: {text}"));
            AppEvent::TestResult(outcome)
        }
        Err(e) => {
            log.log_error("接続テストエラー", &e);
            AppEvent::OperationFailed(e.to_string())
        }
    }
}
