use std::mem;
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    },
};

pub fn is_process_running(target: &str) -> bool {
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };

        let mut entry: PROCESSENTRY32W = mem::zeroed();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "構造体の大きさは u32 に収まる"
        )]
        let size = mem::size_of::<PROCESSENTRY32W>() as u32;
        entry.dwSize = size;

        let mut found = false;
        if Process32FirstW(snapshot, &raw mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(260);
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case(target) {
                    found = true;
                    break;
                }
                if Process32NextW(snapshot, &raw mut entry).is_err() {
                    break;
                }
            }
        }

        CloseHandle(snapshot).ok();
        found
    }
}
