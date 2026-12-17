//! Windows の既知のフォルダーと PowerShell の実行。
//!
//! アプリは管理者権限で動き、自動起動では UAC の確認もない。通常の権限で書き換えられるもの
//! (利用者の環境変数、exe と同じフォルダー、利用者の PowerShell モジュール)を信用すると
//! 権限昇格に使われるため、システムのフォルダーにあるものだけを、決まった環境で起動する。

use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use thiserror::Error;
use tokio::{io::AsyncReadExt, process::Command};
use windows::{
    core::{GUID, PWSTR},
    Win32::{
        System::{
            Com::CoTaskMemFree,
            RemoteDesktop::{
                WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SESSION,
            },
            WindowsProgramming::GetUserNameW,
        },
        UI::Shell::{
            FOLDERID_ProgramFiles, FOLDERID_System, FOLDERID_Windows, SHGetKnownFolderPath,
            KF_FLAG_DEFAULT,
        },
    },
};

#[derive(Debug, Error)]
pub enum PowerShellError {
    #[error("PowerShell実行エラー: 終了コード {code}\nstderr: {stderr}")]
    Failed { code: i32, stderr: String },
    #[error("PowerShellタイムアウト（30秒）")]
    Timeout,
    #[error("IOエラー: {0}")]
    Io(#[from] std::io::Error),
}

pub fn program_files() -> std::io::Result<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

pub fn explorer() -> std::io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_Windows)?.join("explorer.exe"))
}

fn known_folder(id: &GUID) -> std::io::Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let result = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        result
            .map(PathBuf::from)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

/// このプロセスを動かしている利用者。
pub fn process_user() -> std::io::Result<String> {
    let mut buffer = [0u16; 257]; // UNLEN + 1
    let mut len = 257;
    unsafe { GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &raw mut len) }?;
    Ok(until_nul(&buffer))
}

/// Windows にログオンして画面を使っている利用者。確認できなければ `None`。
/// 標準ユーザーが別の管理者アカウントで UAC を承認すると、`process_user` と異なる。
pub fn session_user() -> Option<String> {
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    unsafe {
        WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSUserName,
            &raw mut buffer,
            &raw mut bytes,
        )
        .ok()?;
        let name = buffer.to_string().ok();
        WTSFreeMemory(buffer.0.cast());
        name.filter(|name| !name.is_empty())
    }
}

fn until_nul(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

pub async fn run_powershell(script: &str) -> Result<String, PowerShellError> {
    let windows = known_folder(&FOLDERID_Windows)?;
    let system = known_folder(&FOLDERID_System)?;
    let mut command = powershell_command(&windows, &system, script);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let finished = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::try_join!(
            async {
                match &mut out {
                    Some(out) => out.read_to_end(&mut stdout).await,
                    None => Ok(0),
                }
            },
            async {
                match &mut err {
                    Some(err) => err.read_to_end(&mut stderr).await,
                    None => Ok(0),
                }
            },
            child.wait(),
        )
    })
    .await;
    let Ok(result) = finished else {
        // 打ち切った後に裏で処理が終わると、画面の表示と食い違う
        child.kill().await.ok();
        return Err(PowerShellError::Timeout);
    };
    let (_, _, status) = result?;

    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr).trim().to_owned();

    if !status.success() {
        // Write-Error は PowerShell 内部ストリームへ書くため stderr は空になりやすい。
        // stdout に CATCH: プレフィックスで出力したエラーメッセージをフォールバックとして使用する。
        let detail = if stderr.is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr
        };
        return Err(PowerShellError::Failed {
            code: status.code().unwrap_or(-1),
            stderr: detail,
        });
    }

    Ok(stdout)
}

fn powershell_command(windows: &Path, system: &Path, script: &str) -> Command {
    let home = system.join(r"WindowsPowerShell\v1.0");
    let modules = home.join("Modules");
    // PowerShell は起動時に利用者のモジュールの場所を加えるため、スクリプトの先頭でも固定する
    let script = format!(
        "$env:PSModulePath = {}\n{script}",
        powershell_literal(&modules.to_string_lossy())
    );
    let mut command = Command::new(home.join("powershell.exe"));
    command
        .args([
            "-ExecutionPolicy",
            "Bypass",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script,
        ])
        // COR_PROFILER などを使うと、利用者の環境変数から任意の DLL を読み込ませられる
        .env_clear()
        .env("SystemRoot", windows)
        .env("windir", windows)
        .env("Path", system)
        .env("PSModulePath", modules)
        .env("TEMP", windows.join("Temp"))
        .env("TMP", windows.join("Temp"))
        .creation_flags(0x08000000); // CREATE_NO_WINDOW
    command
}

/// PowerShell の文字列リテラルにする。全角の引用符も引用符として扱われるため、同じく重ねる。
pub fn powershell_literal(text: &str) -> String {
    let mut literal = String::from("'");
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            literal.push(c);
        }
        literal.push(c);
    }
    literal.push('\'');
    literal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_every_kind_of_single_quote() {
        assert_eq!(powershell_literal("a b"), "'a b'");
        assert_eq!(powershell_literal("a'b"), "'a''b'");
        assert_eq!(powershell_literal("a’; exit"), "'a’’; exit'");
    }

    #[test]
    fn finds_system_programs() {
        assert!(explorer().unwrap().is_file());
        assert!(program_files().unwrap().is_dir());
    }

    #[test]
    fn identifies_the_current_user() {
        assert_ne!(process_user().unwrap(), "");
    }

    /// 利用者が書き換えられる環境変数とモジュールが、PowerShell に届かないことを保証する。
    #[tokio::test]
    async fn isolates_powershell_from_the_user_environment() {
        let script = "(Get-ChildItem env:).Name -join ','; $env:PSModulePath; \
                      (Get-Command Get-NetFirewallRule, Get-ScheduledTask).Module.ModuleBase";
        let output = run_powershell(script).await.unwrap();
        let lines: Vec<&str> = output.lines().map(str::trim).collect();
        let [names, modules, firewall, tasks] = lines[..] else {
            panic!("{output}");
        };
        for name in names.split(',') {
            assert!(
                [
                    "Path",
                    "PATHEXT",
                    "PSExecutionPolicyPreference",
                    "PSModulePath",
                    "SystemRoot",
                    "TEMP",
                    "TMP",
                    "windir"
                ]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name)),
                "{name}"
            );
        }
        let system = known_folder(&FOLDERID_System).unwrap();
        for path in [modules, firewall, tasks] {
            let path = path.to_lowercase();
            assert!(
                path.starts_with(&system.to_string_lossy().to_lowercase()),
                "{path}"
            );
            assert!(!path.contains(';'), "{path}");
        }
    }

    #[tokio::test]
    async fn passes_literals_through_powershell_unchanged() {
        let text = r#"C:\it's "a" test ’$(1)\"#;
        let script = format!(
            "$text = {}; [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($text)) -eq \
             [Convert]::ToBase64String([byte[]]({}))",
            powershell_literal(text),
            text.bytes()
                .map(|b| b.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        assert_eq!(run_powershell(&script).await.unwrap().trim(), "True");
    }
}
