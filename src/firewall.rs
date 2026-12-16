use crate::{google_ip::Ipv6Cidr, state::Blocking};
use std::process::Stdio;
use thiserror::Error;
use tokio::process::Command;

pub const RULE_NAME: &str = "Google IPv6 Block For VRChat";

#[derive(Debug, Error)]
pub enum FirewallError {
    #[error("PowerShell実行エラー: 終了コード {code}\nstderr: {stderr}")]
    ProcessFailed { code: i32, stderr: String },
    #[error("PowerShellタイムアウト（30秒）")]
    Timeout,
    #[error("有効なIPv6範囲がありません")]
    NoValidRanges,
    #[error("PowerShellの出力が想定と異なります: {0}")]
    UnexpectedOutput(String),
    #[error("IOエラー: {0}")]
    Io(#[from] std::io::Error),
}

pub async fn current_blocking() -> Result<Blocking, FirewallError> {
    let script = format!(
        "if (Get-NetFirewallRule -DisplayName '{RULE_NAME}' -ErrorAction SilentlyContinue) \
         {{ Write-Output 'EXISTS' }} else {{ Write-Output 'NOT_EXISTS' }}"
    );
    let output = run_powershell(&script).await?;
    match output.trim() {
        "EXISTS" => Ok(Blocking::On),
        "NOT_EXISTS" => Ok(Blocking::Off),
        other => Err(FirewallError::UnexpectedOutput(other.to_owned())),
    }
}

pub async fn enable_blocking(ipv6_ranges: &[Ipv6Cidr]) -> Result<(), FirewallError> {
    if ipv6_ranges.is_empty() {
        return Err(FirewallError::NoValidRanges);
    }

    // 既存ルール削除（存在しない場合も安全）
    disable_blocking().await?;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    let addresses = ipv6_ranges
        .iter()
        .map(Ipv6Cidr::to_string)
        .collect::<Vec<_>>()
        .join("', '");
    let script = format!(
        r#"
try {{
    $addresses = @('{addresses}')
    New-NetFirewallRule -Name '{RULE_NAME}' -DisplayName '{RULE_NAME}' `
        -Direction Outbound -Protocol Any -RemoteAddress $addresses `
        -Action Block -Enabled True -ErrorAction Stop
    Write-Output 'SUCCESS'
}} catch {{
    Write-Output "CATCH: $($_.Exception.Message)"
    exit 1
}}"#
    );

    run_powershell(&script).await?;
    Ok(())
}

pub async fn disable_blocking() -> Result<(), FirewallError> {
    // ルールが存在する場合のみ削除する。
    // Remove-NetFirewallRule はルール不在でも -ErrorAction に関わらず exit 1 を返す環境があるため
    // Get-NetFirewallRule で存在確認してから削除し、最後に exit 0 で成功を保証する。
    let script = format!(
        "if (Get-NetFirewallRule -DisplayName '{RULE_NAME}' -ErrorAction SilentlyContinue) \
         {{ Remove-NetFirewallRule -DisplayName '{RULE_NAME}' }}; exit 0"
    );
    run_powershell(&script).await?;
    Ok(())
}

async fn run_powershell(script: &str) -> Result<String, FirewallError> {
    let child = Command::new("powershell.exe")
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
        .map_err(|_| FirewallError::Timeout)??;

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
        return Err(FirewallError::ProcessFailed {
            code: output.status.code().unwrap_or(-1),
            stderr: detail,
        });
    }

    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_empty_ranges() {
        assert!(matches!(
            enable_blocking(&[]).await,
            Err(FirewallError::NoValidRanges)
        ));
    }

    /// 実際のファイアウォールを変更するため、使い捨ての CI 環境でのみ実行する。
    #[tokio::test]
    #[ignore = "ファイアウォールを変更する"]
    async fn creates_and_removes_the_rule() {
        let ranges = ["2001:4860::/32".parse().unwrap()];
        enable_blocking(&ranges).await.unwrap();
        assert_eq!(current_blocking().await.unwrap(), Blocking::On);
        disable_blocking().await.unwrap();
        assert_eq!(current_blocking().await.unwrap(), Blocking::Off);
    }
}
