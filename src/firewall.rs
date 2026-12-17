use crate::{
    google_ip::Ipv6Cidr,
    state::Blocking,
    system::{run_powershell, PowerShellError},
};
use thiserror::Error;

pub const RULE_NAME: &str = "Google IPv6 Block For VRChat";

#[derive(Debug, Error)]
pub enum FirewallError {
    #[error(transparent)]
    PowerShell(#[from] PowerShellError),
    #[error("有効なIPv6範囲がありません")]
    NoValidRanges,
    #[error("PowerShellの出力が想定と異なります: {0}")]
    UnexpectedOutput(String),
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

    let addresses = address_list(ipv6_ranges);
    run_checked(&format!(
        "New-NetFirewallRule -Name '{RULE_NAME}' -DisplayName '{RULE_NAME}' `
        -Direction Outbound -Protocol Any -RemoteAddress {addresses} `
        -Action Block -Enabled True | Out-Null"
    ))
    .await
}

/// 有効な規則の対象を、最新の範囲に置き換える。規則は消さないため、途中でブロックは途切れない。
pub async fn update_ranges(ipv6_ranges: &[Ipv6Cidr]) -> Result<(), FirewallError> {
    if ipv6_ranges.is_empty() {
        return Err(FirewallError::NoValidRanges);
    }
    let addresses = address_list(ipv6_ranges);
    run_checked(&format!(
        "Set-NetFirewallRule -DisplayName '{RULE_NAME}' -RemoteAddress {addresses}"
    ))
    .await
}

pub async fn disable_blocking() -> Result<(), FirewallError> {
    // Remove-NetFirewallRule は規則がないと失敗するため、存在を確認してから削除する
    run_checked(&format!(
        "$rule = @{{ DisplayName = '{RULE_NAME}'; ErrorAction = 'SilentlyContinue' }}
    if (Get-NetFirewallRule @rule) {{ Remove-NetFirewallRule -DisplayName '{RULE_NAME}' }}
    if (Get-NetFirewallRule @rule) {{ throw '規則を削除できませんでした' }}"
    ))
    .await
}

fn address_list(ipv6_ranges: &[Ipv6Cidr]) -> String {
    let addresses = ipv6_ranges
        .iter()
        .map(Ipv6Cidr::to_string)
        .collect::<Vec<_>>()
        .join("', '");
    format!("@('{addresses}')")
}

/// 途中のエラーを必ず失敗として返す。
async fn run_checked(body: &str) -> Result<(), FirewallError> {
    run_powershell(&format!(
        "$ErrorActionPreference = 'Stop'
try {{
    {body}
    exit 0
}} catch {{
    Write-Output \"CATCH: $($_.Exception.Message)\"
    exit 1
}}"
    ))
    .await?;
    Ok(())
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

        let updated = ["2404:6800::/32".parse().unwrap()];
        update_ranges(&updated).await.unwrap();
        let script = format!(
            "(Get-NetFirewallRule -DisplayName '{RULE_NAME}' | Get-NetFirewallAddressFilter).RemoteAddress"
        );
        let remote = run_powershell(&script).await.unwrap();
        assert!(remote.trim().starts_with("2404:6800::"), "{remote}");

        disable_blocking().await.unwrap();
        assert_eq!(current_blocking().await.unwrap(), Blocking::Off);
        // 規則がないときの無効化は成功し、更新は失敗として報告される
        disable_blocking().await.unwrap();
        assert!(update_ranges(&updated).await.is_err());
    }
}
