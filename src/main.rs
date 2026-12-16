#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod connection_test;
mod firewall;
mod google_ip;
mod log_manager;
mod process_monitor;
mod settings;
mod state;
mod tray;
mod update_check;

use std::{path::PathBuf, rc::Rc};
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, SW_SHOWNORMAL,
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

    let Some(data_dir) = data_dir() else {
        show_error("exe のあるフォルダーを確認できませんでした。");
        return;
    };

    // tokio ランタイムを手動作成（メインスレッドは gpui に渡すため）
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio ランタイムの作成に失敗しました");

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
            let opened = app::open_window(cx, rt_handle, data_dir);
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

/// 設定とログを置くフォルダー。持ち運べるよう、起動方法によらず exe と同じ場所にする。
fn data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.to_path_buf())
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
