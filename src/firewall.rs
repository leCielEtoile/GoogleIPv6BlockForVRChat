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
    #[error("IOエラー: {0}")]
    Io(#[from] std::io::Error),
}

pub async fn is_rule_exists() -> Result<bool, FirewallError> {
    let script = format!(
        "if (Get-NetFirewallRule -DisplayName '{RULE_NAME}' -ErrorAction SilentlyContinue) \
         {{ Write-Output 'EXISTS' }} else {{ Write-Output 'NOT_EXISTS' }}"
    );
    let output = run_powershell(&script).await?;
    Ok(output.trim().eq_ignore_ascii_case("EXISTS"))
}

pub async fn enable_blocking(ipv6_ranges: &[String]) -> Result<(), FirewallError> {
    let valid: Vec<&str> = ipv6_ranges
        .iter()
        .filter(|r| crate::google_ip::is_valid_ipv6_cidr(r))
        .map(String::as_str)
        .collect();

    if valid.is_empty() {
        return Err(FirewallError::NoValidRanges);
    }

    // 既存ルール削除（存在しない場合も安全）
    disable_blocking().await?;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    let addresses = valid.join("', '");
    let script = format!(
        r#"
try {{
    $addresses = @('{addresses}')
    New-NetFirewallRule -Name '{RULE_NAME}' -DisplayName '{RULE_NAME}' `
        -Direction Outbound -Protocol Any -RemoteAddress $addresses `
        -Action Block -Enabled True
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
        let detail = if !stderr.is_empty() {
            stderr
        } else {
            stdout.trim().to_owned()
        };
        return Err(FirewallError::ProcessFailed {
            code: output.status.code().unwrap_or(-1),
            stderr: detail,
        });
    }

    Ok(stdout)
}
