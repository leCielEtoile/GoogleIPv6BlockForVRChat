use serde::Deserialize;
use thiserror::Error;

const GOOG_JSON_URL: &str = "https://www.gstatic.com/ipranges/goog.json";

#[derive(Debug, Error)]
pub enum GoogleIpError {
    #[error("ネットワークエラー: {0}")]
    Network(#[from] reqwest::Error),
    #[error("JSON解析エラー: {0}")]
    Json(#[from] serde_json::Error),
    #[error("有効なIPv6範囲が見つかりませんでした")]
    Empty,
}

#[derive(Deserialize)]
struct GoogJson {
    prefixes: Vec<Prefix>,
}

#[derive(Deserialize)]
struct Prefix {
    #[serde(rename = "ipv6Prefix")]
    ipv6_prefix: Option<String>,
}

pub async fn load_ipv6_ranges() -> Result<Vec<String>, GoogleIpError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let json = client.get(GOOG_JSON_URL).send().await?.text().await?;
    let ranges = parse_ipv6_ranges(&json)?;

    if ranges.is_empty() {
        return Err(GoogleIpError::Empty);
    }

    Ok(ranges)
}

fn parse_ipv6_ranges(json: &str) -> Result<Vec<String>, serde_json::Error> {
    let data: GoogJson = serde_json::from_str(json)?;
    Ok(data
        .prefixes
        .into_iter()
        .filter_map(|p| p.ipv6_prefix)
        .filter(|cidr| is_valid_ipv6_cidr(cidr))
        .collect())
}

pub fn is_valid_ipv6_cidr(cidr: &str) -> bool {
    let Some((addr, prefix)) = cidr.split_once('/') else {
        return false;
    };
    addr.parse::<std::net::Ipv6Addr>().is_ok() && prefix.parse::<u8>().map_or(false, |p| p <= 128)
}
