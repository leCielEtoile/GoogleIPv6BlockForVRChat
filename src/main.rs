#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod connection_test;
mod firewall;
mod google_ip;
mod log_manager;
mod process_monitor;
mod settings;
mod tray;

use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK, SW_SHOWNORMAL},
        },
    },
};

fn main() {
    // 多重起動防止（_mutex をスコープ末まで保持することで Mutex をロック継続）
    let _mutex = create_app_mutex();
    if _mutex.is_none() {
        show_already_running();
        return;
    }

    // 管理者権限チェック → 不足なら runas 再起動
    // (manifest.xml の requireAdministrator によって通常は自動昇格済み)
    if !is_administrator() {
        restart_as_administrator();
        return;
    }

    // tokio ランタイムを手動作成（メインスレッドは eframe に渡すため）
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio ランタイムの作成に失敗しました");

    let rt_handle = rt.handle().clone();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 430.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_title("Google IPv6 Block Tool for VRChat"),
        ..Default::default()
    };

    eframe::run_native(
        "Google IPv6 Block Tool for VRChat",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, rt_handle)))),
    )
    .unwrap();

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
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            size,
            &mut size,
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
