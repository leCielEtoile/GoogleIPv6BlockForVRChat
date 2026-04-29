use egui::Color32;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::{runtime::Handle, sync::mpsc, task::spawn_blocking};

use crate::{
    autostart, connection_test, firewall, google_ip,
    log_manager::LogManager,
    process_monitor,
    settings::Settings,
    tray::{TrayAction, TrayHandle},
};

fn setup_japanese_font(ctx: &egui::Context) {
    // Windows 標準の日本語フォントを優先順位で試す
    let candidates = [
        r"C:\Windows\Fonts\BIZ-UDGothicR.ttc",
        r"C:\Windows\Fonts\YuGothL.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
    ];

    for path in &candidates {
        if let Ok(data) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "jp_font".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(data)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "jp_font".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "jp_font".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}

// GUI → バックグラウンドへの指示
pub enum AppCommand {
    Initialize,
    EnableBlocking,
    DisableBlocking,
    TestConnection,
}

// バックグラウンド → GUI への通知
pub enum AppEvent {
    InitializeDone { is_blocking: bool, ip_count: usize },
    BlockingEnabled,
    BlockingDisabled,
    TestResult { is_blocked: bool },
    VRChatStateChanged { running: bool },
    Error(String),
}

pub struct AppState {
    pub is_admin: bool,
    pub is_initialized: bool,
    pub is_blocking: bool,
    pub is_busy: bool,
    pub message: String,
    pub message_color: Color32,
    pub vrchat_running: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            is_admin: false,
            is_initialized: false,
            is_blocking: false,
            is_busy: true,
            message: "初期化中...".into(),
            message_color: Color32::GRAY,
            vrchat_running: false,
        }
    }
}

pub struct App {
    state: AppState,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    event_rx: mpsc::UnboundedReceiver<AppEvent>,
    event_tx: mpsc::UnboundedSender<AppEvent>,
    tray: Option<TrayHandle>,
    tray_blocking: Option<bool>,
    tray_hidden: bool,
    settings: Settings,
    auto_block_flag: Arc<AtomicBool>,
    log: Arc<LogManager>,
    rt: Handle,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, rt: Handle) -> Self {
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<AppCommand>();
        let (event_tx, event_rx) = mpsc::unbounded_channel::<AppEvent>();

        setup_japanese_font(&cc.egui_ctx);

        let log = Arc::new(LogManager::new());
        let ctx = cc.egui_ctx.clone();

        // バックグラウンドワーカー
        let log_worker = Arc::clone(&log);
        let event_tx_worker = event_tx.clone();
        rt.spawn(async move {
            let mut ipv6_cache: Vec<String> = Vec::new();

            while let Some(cmd) = cmd_rx.recv().await {
                let result = match cmd {
                    AppCommand::Initialize => {
                        worker_initialize(&log_worker, &mut ipv6_cache).await
                    }
                    AppCommand::EnableBlocking => {
                        worker_enable(&log_worker, &ipv6_cache).await
                    }
                    AppCommand::DisableBlocking => {
                        worker_disable(&log_worker).await
                    }
                    AppCommand::TestConnection => {
                        worker_test(&log_worker).await
                    }
                };
                event_tx_worker.send(result).ok();
                ctx.request_repaint();
            }
        });

        // 設定読み込み
        let settings = Settings::load();
        let auto_block_flag = Arc::new(AtomicBool::new(settings.auto_block_with_vrchat));

        // VRChat 監視タスク
        let flag = Arc::clone(&auto_block_flag);
        let event_tx_monitor = event_tx.clone();
        let ctx_monitor = cc.egui_ctx.clone();
        rt.spawn(async move {
            let mut prev_running = false;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if !flag.load(Ordering::Relaxed) {
                    prev_running = false;
                    continue;
                }
                let running = spawn_blocking(|| process_monitor::is_process_running("VRChat.exe"))
                    .await
                    .unwrap_or(false);
                if running != prev_running {
                    prev_running = running;
                    event_tx_monitor.send(AppEvent::VRChatStateChanged { running }).ok();
                    ctx_monitor.request_repaint();
                }
            }
        });

        // 起動時にレジストリキーを設定と同期（true なら確保）
        if settings.autostart_with_windows {
            rt.spawn(spawn_blocking(|| { autostart::set_enabled(true).ok(); }));
        }

        let tray = TrayHandle::new().ok();

        let mut app = Self {
            state: AppState::default(),
            cmd_tx,
            event_rx,
            event_tx,
            tray,
            tray_blocking: None,
            tray_hidden: false,
            settings,
            auto_block_flag,
            log,
            rt,
        };

        app.state.is_admin = crate::is_administrator();
        app.cmd_tx.send(AppCommand::Initialize).ok();

        app
    }

    fn poll_events(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                AppEvent::InitializeDone { is_blocking, ip_count } => {
                    self.state.is_initialized = true;
                    self.state.is_blocking = is_blocking;
                    self.state.is_busy = false;
                    self.state.message = format!("初期化完了 (IPv6範囲: {}件)", ip_count);
                    self.state.message_color = Color32::DARK_GRAY;
                }
                AppEvent::BlockingEnabled => {
                    self.state.is_blocking = true;
                    self.state.is_busy = false;
                    self.state.message = "IPv6ブロックを有効化しました。".into();
                    self.state.message_color = Color32::DARK_GRAY;
                }
                AppEvent::BlockingDisabled => {
                    self.state.is_blocking = false;
                    self.state.is_busy = false;
                    self.state.message = "IPv6ブロックを無効化しました。".into();
                    self.state.message_color = Color32::DARK_GRAY;
                }
                AppEvent::TestResult { is_blocked } => {
                    self.state.is_busy = false;
                    if is_blocked {
                        self.state.message = "✓ IPv6ブロックが正常に機能しています。".into();
                        self.state.message_color = Color32::DARK_GREEN;
                    } else {
                        self.state.message = "⚠ IPv6ブロックが機能していません。".into();
                        self.state.message_color = Color32::RED;
                    }
                }
                AppEvent::VRChatStateChanged { running } => {
                    self.state.vrchat_running = running;
                    if self.settings.auto_block_with_vrchat
                        && self.state.is_initialized
                        && !self.state.is_busy
                    {
                        if running && !self.state.is_blocking {
                            self.state.is_busy = true;
                            self.state.message = "VRChat検出: IPv6ブロックを有効化中...".into();
                            self.state.message_color = Color32::GRAY;
                            self.cmd_tx.send(AppCommand::EnableBlocking).ok();
                        } else if !running && self.state.is_blocking {
                            self.state.is_busy = true;
                            self.state.message = "VRChat終了: IPv6ブロックを無効化中...".into();
                            self.state.message_color = Color32::GRAY;
                            self.cmd_tx.send(AppCommand::DisableBlocking).ok();
                        }
                    }
                }
                AppEvent::Error(msg) => {
                    self.state.is_busy = false;
                    self.state.message = format!("エラー: {}", msg);
                    self.state.message_color = Color32::RED;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();

        // トレイアクションの処理
        if let Some(tray) = &self.tray {
            match tray.poll() {
                Some(TrayAction::Show) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.tray_hidden = false;
                }
                Some(TrayAction::Quit) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                None => {}
            }
            // ブロック状態が変化したときのみツールチップを更新
            if self.tray_blocking != Some(self.state.is_blocking) {
                tray.update_tooltip(self.state.is_blocking);
                self.tray_blocking = Some(self.state.is_blocking);
            }
        }

        // 最小化 → 非表示（トレイへ）、一度だけ送信
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) && !self.tray_hidden {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.tray_hidden = true;
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.0);

            // 権限ラベル
            let (priv_text, priv_color) = if self.state.is_admin {
                ("✓ 管理者権限で実行中", Color32::DARK_GREEN)
            } else {
                ("⚠ 制限モード（管理者権限なし）", Color32::from_rgb(200, 120, 0))
            };
            ui.colored_label(priv_color, priv_text);

            ui.add_space(6.0);

            // ステータスラベル
            let (status_text, status_color) = if !self.state.is_initialized {
                ("初期化中...", Color32::GRAY)
            } else if self.state.is_blocking {
                ("IPv6ブロック: 有効", Color32::DARK_GREEN)
            } else {
                ("IPv6ブロック: 無効", Color32::RED)
            };
            ui.vertical_centered(|ui| {
                ui.colored_label(status_color, egui::RichText::new(status_text).size(16.0).strong());
            });

            ui.add_space(10.0);

            // トグルボタン
            let toggle_enabled = self.state.is_initialized && self.state.is_admin && !self.state.is_busy;
            let (toggle_text, toggle_color) = if !self.state.is_admin {
                ("権限不足", Color32::GRAY)
            } else if self.state.is_blocking {
                ("無効化", Color32::from_rgb(244, 67, 54))
            } else {
                ("有効化", Color32::from_rgb(76, 175, 80))
            };

            ui.vertical_centered(|ui| {
                ui.add_enabled_ui(toggle_enabled, |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(toggle_text).color(Color32::WHITE).size(14.0),
                            )
                            .fill(toggle_color)
                            .min_size(egui::vec2(120.0, 40.0)),
                        )
                        .clicked()
                    {
                        let cmd = if self.state.is_blocking {
                            AppCommand::DisableBlocking
                        } else {
                            AppCommand::EnableBlocking
                        };
                        self.state.is_busy = true;
                        self.state.message = "処理中...".into();
                        self.state.message_color = Color32::GRAY;
                        self.cmd_tx.send(cmd).ok();
                    }
                });
            });

            ui.add_space(8.0);

            // 接続テストボタン
            let test_enabled = self.state.is_blocking && !self.state.is_busy;
            ui.vertical_centered(|ui| {
                ui.add_enabled_ui(test_enabled, |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("IPv6ブロック確認")
                                    .color(Color32::WHITE)
                                    .size(13.0),
                            )
                            .fill(Color32::from_rgb(33, 150, 243))
                            .min_size(egui::vec2(140.0, 35.0)),
                        )
                        .clicked()
                    {
                        self.state.is_busy = true;
                        self.state.message = "接続テスト中...".into();
                        self.state.message_color = Color32::GRAY;
                        self.cmd_tx.send(AppCommand::TestConnection).ok();
                    }
                });
            });

            ui.add_space(12.0);

            // メッセージラベル
            ui.vertical_centered(|ui| {
                ui.colored_label(self.state.message_color, &self.state.message);
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // ─── 設定セクション ───────────────────────────────────

            ui.label(egui::RichText::new("設定").strong());
            ui.add_space(4.0);

            // OS起動時に自動起動
            let mut autostart_val = self.settings.autostart_with_windows;
            if ui.checkbox(&mut autostart_val, "OS起動時に自動起動").changed() {
                self.settings.autostart_with_windows = autostart_val;
                self.settings.save();
                let log = Arc::clone(&self.log);
                let event_tx = self.event_tx.clone();
                self.rt.spawn(spawn_blocking(move || {
                    log.log(&format!(
                        "自動起動設定変更: {}",
                        if autostart_val { "有効化" } else { "無効化" }
                    ));
                    if let Err(e) = autostart::set_enabled(autostart_val) {
                        log.log(&format!("自動起動設定エラー: {}", e));
                        event_tx.send(AppEvent::Error(format!("自動起動設定エラー: {}", e))).ok();
                    }
                }));
            }

            ui.add_space(4.0);

            // VRChat起動時に自動ブロック
            let mut auto_block_val = self.settings.auto_block_with_vrchat;
            if ui.checkbox(&mut auto_block_val, "VRChat起動時に自動ブロック").changed() {
                self.settings.auto_block_with_vrchat = auto_block_val;
                self.settings.save();
                self.auto_block_flag.store(auto_block_val, Ordering::Relaxed);
                self.log.log(&format!(
                    "VRChat自動ブロック設定変更: {}",
                    if auto_block_val { "有効化" } else { "無効化" }
                ));
            }

            // VRChat 検出状態インジケーター
            if self.settings.auto_block_with_vrchat {
                ui.add_space(2.0);
                let (text, color) = if self.state.vrchat_running {
                    ("  VRChat: 実行中", Color32::DARK_GREEN)
                } else {
                    ("  VRChat: 未検出", Color32::GRAY)
                };
                ui.colored_label(color, text);
            }
        });
    }
}

// ─── ワーカー関数 ──────────────────────────────────────────

async fn worker_initialize(log: &LogManager, cache: &mut Vec<String>) -> AppEvent {
    log.log("アプリケーション初期化開始");
    match firewall::is_rule_exists().await {
        Ok(is_blocking) => {
            match google_ip::load_ipv6_ranges().await {
                Ok(ranges) => {
                    let count = ranges.len();
                    log.log(&format!("IPv6範囲取得完了: {}件", count));
                    *cache = ranges;
                    AppEvent::InitializeDone { is_blocking, ip_count: count }
                }
                Err(e) => {
                    log.log_error("IPv6範囲取得エラー", &e);
                    AppEvent::Error(e.to_string())
                }
            }
        }
        Err(e) => {
            log.log_error("ファイアウォール確認エラー", &e);
            AppEvent::Error(e.to_string())
        }
    }
}

async fn worker_enable(log: &LogManager, cache: &[String]) -> AppEvent {
    log.log("IPv6ブロック有効化開始");
    match firewall::enable_blocking(cache).await {
        Ok(()) => { log.log("IPv6ブロック有効化完了"); AppEvent::BlockingEnabled }
        Err(e) => {
            log.log_error("IPv6ブロック有効化エラー", &e);
            AppEvent::Error(e.to_string())
        }
    }
}

async fn worker_disable(log: &LogManager) -> AppEvent {
    log.log("IPv6ブロック無効化開始");
    match firewall::disable_blocking().await {
        Ok(()) => { log.log("IPv6ブロック無効化完了"); AppEvent::BlockingDisabled }
        Err(e) => {
            log.log_error("IPv6ブロック無効化エラー", &e);
            AppEvent::Error(e.to_string())
        }
    }
}

async fn worker_test(log: &LogManager) -> AppEvent {
    log.log("IPv6ブロック確認テスト開始");
    match connection_test::test_ipv6_block().await {
        Ok(is_blocked) => {
            log.log(&format!("テスト結果: {}", if is_blocked { "ブロック済み" } else { "未ブロック" }));
            AppEvent::TestResult { is_blocked }
        }
        Err(e) => {
            log.log_error("接続テストエラー", &e);
            AppEvent::Error(e.to_string())
        }
    }
}
