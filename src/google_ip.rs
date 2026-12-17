use serde::Deserialize;
use std::{fmt, net::Ipv6Addr, str::FromStr};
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

pub async fn load_ipv6_ranges() -> Result<Vec<Ipv6Cidr>, GoogleIpError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let json = client
        .get(GOOG_JSON_URL)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let ranges = parse_ipv6_ranges(&json)?;

    if ranges.is_empty() {
        return Err(GoogleIpError::Empty);
    }

    Ok(ranges)
}

fn parse_ipv6_ranges(json: &str) -> Result<Vec<Ipv6Cidr>, serde_json::Error> {
    let data: GoogJson = serde_json::from_str(json)?;
    Ok(data
        .prefixes
        .into_iter()
        .filter_map(|p| p.ipv6_prefix?.parse().ok())
        .collect())
}

/// 検証済みの IPv6 範囲。PowerShell へ渡す値はこの型に限り、任意の文字列が混ざらないようにする。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv6Cidr {
    addr: Ipv6Addr,
    prefix: u8,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("IPv6範囲の形式が正しくありません")]
pub struct InvalidCidr;

impl FromStr for Ipv6Cidr {
    type Err = InvalidCidr;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (addr, prefix) = s.split_once('/').ok_or(InvalidCidr)?;
        let addr = addr.parse().map_err(|_| InvalidCidr)?;
        let prefix = prefix.parse().map_err(|_| InvalidCidr)?;
        if prefix > 128 {
            return Err(InvalidCidr);
        }
        Ok(Self { addr, prefix })
    }
}

impl fmt::Display for Ipv6Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_cidrs() {
        for s in ["2001:4860::/32", "::/0", "2404:6800:4004::1/128"] {
            assert_eq!(s.parse::<Ipv6Cidr>().unwrap().to_string(), s);
        }
    }

    #[test]
    fn rejects_invalid_cidrs() {
        for s in [
            "",
            "2001:4860::",
            "2001:4860::/129",
            "2001:4860::/-1",
            "8.8.8.0/24",
            "2001:4860::/32'; Remove-Item C:\\",
        ] {
            assert_eq!(s.parse::<Ipv6Cidr>(), Err(InvalidCidr), "{s}");
        }
    }

    #[test]
    fn extracts_only_ipv6_prefixes() {
        let json = r#"{"syncToken":"1","prefixes":[
            {"ipv4Prefix":"8.8.8.0/24"},
            {"ipv6Prefix":"2001:4860::/32"},
            {"ipv6Prefix":"invalid"}
        ]}"#;
        let ranges = parse_ipv6_ranges(json).unwrap();
        assert_eq!(ranges, ["2001:4860::/32".parse().unwrap()]);
    }

    #[test]
    fn rejects_unexpected_json() {
        assert!(parse_ipv6_ranges("{}").is_err());
        assert!(parse_ipv6_ranges("<html>").is_err());
    }
}
