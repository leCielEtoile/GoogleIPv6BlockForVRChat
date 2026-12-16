//! Windows の既知のフォルダーと PowerShell の実行。
//! 管理者権限で動くため、書き換え得る環境変数や exe と同じフォルダーから探さず、
//! 必ずシステムのフォルダーにあるものを起動する。

use std::{path::PathBuf, process::Stdio};
use thiserror::Error;
use tokio::process::Command;
use windows::{
    core::GUID,
    Win32::{
        System::Com::CoTaskMemFree,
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

pub async fn run_powershell(script: &str) -> Result<String, PowerShellError> {
    let powershell = known_folder(&FOLDERID_System)?.join(r"WindowsPowerShell\v1.0\powershell.exe");
    let child = Command::new(powershell)
        .args([
            "-ExecutionPolicy",
            "Bypass",
            "-NoProfile",
            "-Command",
            script,
        ])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let output = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output())
        .await
        .map_err(|_| PowerShellError::Timeout)??;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();

    if !output.status.success() {
        // Write-Error は PowerShell 内部ストリームへ書くため stderr は空になりやすい。
        // stdout に CATCH: プレフィックスで出力したエラーメッセージをフォールバックとして使用する。
        let detail = if stderr.is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr
        };
        return Err(PowerShellError::Failed {
            code: output.status.code().unwrap_or(-1),
            stderr: detail,
        });
    }

    Ok(stdout)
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
