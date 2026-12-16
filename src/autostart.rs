use std::os::windows::process::CommandExt;
use std::process::Command;

const REG_PATH: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "GoogleIPv6BlockForVRChat";

#[allow(dead_code)]
pub fn is_enabled() -> bool {
    let script = format!(
        "$null -ne (Get-ItemProperty -Path '{REG_PATH}' -Name '{VALUE_NAME}' -ErrorAction SilentlyContinue)"
    );
    let Ok(output) = Command::new("powershell.exe")
        .args([
            "-ExecutionPolicy",
            "Bypass",
            "-NoProfile",
            "-Command",
            &script,
        ])
        .creation_flags(0x08000000)
        .output()
    else {
        return false;
    };
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .eq_ignore_ascii_case("true")
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    let script = if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_str = exe.to_string_lossy();
        format!("Set-ItemProperty -Path '{REG_PATH}' -Name '{VALUE_NAME}' -Value '\"{exe_str}\"'")
    } else {
        format!(
            "Remove-ItemProperty -Path '{REG_PATH}' -Name '{VALUE_NAME}' -ErrorAction SilentlyContinue"
        )
    };

    let output = Command::new("powershell.exe")
        .args([
            "-ExecutionPolicy",
            "Bypass",
            "-NoProfile",
            "-Command",
            &script,
        ])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;

    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}
