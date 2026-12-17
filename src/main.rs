#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod connection_test;
mod firewall;
mod google_ip;
mod launch;
mod log_manager;
mod process_monitor;
mod settings;
mod state;
mod system;
mod tray;
mod update_check;

use autostart::{Autostart, Source};
use launch::{ExeImage, Launch, LaunchError};
use std::rc::Rc;
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
                MB_YESNO, SW_SHOWNORMAL,
            },
        },
    },
};

fn main() {
    // 多重起動防止（mutex をスコープ末まで保持することで Mutex をロック継続）
    let mutex = create_app_mutex();
    if mutex.is_none() {
        show_already_running();
        return;
    }

    // 管理者権限チェック → 不足なら runas 再起動
    // (manifest.xml の requireAdministrator によって通常は自動昇格済み)
    if !is_administrator() {
        restart_as_administrator();
        return;
    }

    let exe = std::env::current_exe().unwrap_or_default();
    // 起動後に差し替えられたものを Program Files へコピーしないよう、終了まで開いておく
    let image = ExeImage::open(&exe);
    let installed_exe = match autostart::installed_exe() {
        Ok(path) => path,
        Err(e) => {
            show_error(&format!(
                "Program Files の場所を確認できませんでした。\n{e}"
            ));
            return;
        }
    };
    let launch = match Launch::resolve(&exe, &installed_exe, std::env::args_os()) {
        Ok(launch) => launch,
        Err(LaunchError::UnknownLocation) => {
            show_error("exe のあるフォルダーを確認できませんでした。");
            return;
        }
        Err(LaunchError::InstalledCopyWithoutDataDir) => {
            show_error(
                "これは自動起動用のコピーです。\n元のフォルダーにある exe を起動してください。",
            );
            return;
        }
    };

    let source = if launch.is_installed_copy {
        // 自動起動をオフにしたとき名前を変えられるよう、コピーは開いたままにしない。
        // Program Files にあるため、通常の権限では差し替えられない
        drop(image);
        Source::InstalledCopy
    } else {
        Source::Portable(image)
    };
    let autostart = Autostart::new(installed_exe, source, launch.data_dir.clone());

    // tokio ランタイムを手動作成（メインスレッドは gpui に渡すため）
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio ランタイムの作成に失敗しました");

    // 元のフォルダーが消えていれば、勝手に作り直さず、自動起動をやめるかを尋ねる
    if launch.is_installed_copy && !launch.data_dir.is_dir() {
        if confirm_disabling_autostart(&launch) {
            if let Err(e) = rt.block_on(autostart.disable()) {
                show_error(&format!("自動起動を解除できませんでした。\n{e}"));
            }
        }
        return;
    }

    let rt_handle = rt.handle().clone();

    let platform = match gpui_platform_windows::WindowsPlatform::new(false) {
        Ok(platform) => Rc::new(platform),
        Err(e) => {
            show_error(&format!("画面の初期化に失敗しました。\n{e:#}"));
            return;
        }
    };

    gpui::Application::with_platform(platform)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx| {
            let opened = app::open_window(cx, rt_handle, autostart, launch);
            cx.spawn(async move |cx| {
                if let Err(e) = opened.await {
                    show_error(&format!("ウィンドウの作成に失敗しました。\n{e:#}"));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });

    rt.shutdown_timeout(std::time::Duration::from_secs(5));
}

fn create_app_mutex() -> Option<windows::Win32::Foundation::HANDLE> {
    unsafe {
        let handle = CreateMutexW(None, true, w!("GoogleIPv6BlockForVRChat_Mutex")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle).ok();
            return None;
        }
        Some(handle)
    }
}

pub fn is_administrator() -> bool {
    unsafe {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token).is_err() {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION::default();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "構造体の大きさは u32 に収まる"
        )]
        let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size,
            &raw mut size,
        )
        .is_ok();

        CloseHandle(token).ok();
        ok && elevation.TokenIsElevated != 0
    }
}

fn restart_as_administrator() {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_wide: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            windows::core::PCWSTR(exe_wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn show_already_running() {
    unsafe {
        MessageBoxW(
            None,
            w!("アプリケーションは既に実行中です。"),
            w!("Google IPv6 Block Tool"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn confirm_disabling_autostart(launch: &Launch) -> bool {
    let message = format!(
        "元のフォルダーが見つかりません。\n{}\n\n\
         移動した場合は「いいえ」を選び、移動先の exe を起動してください。\n\
         自動起動を解除しますか?",
        launch.data_dir.display()
    );
    let answer = unsafe {
        MessageBoxW(
            None,
            &windows::core::HSTRING::from(message),
            w!("Google IPv6 Block Tool"),
            MB_YESNO | MB_ICONWARNING,
        )
    };
    answer == IDYES
}

fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &windows::core::HSTRING::from(message),
            w!("Google IPv6 Block Tool"),
            MB_OK | MB_ICONERROR,
        );
    }
}
