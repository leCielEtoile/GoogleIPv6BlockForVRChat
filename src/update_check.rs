//! GitHub Releases で新しい版を確認する。ダウンロードと置き換えは行わない。

use serde::Deserialize;
use std::{fmt, process::Command, str::FromStr};
use thiserror::Error;

const LATEST_API_URL: &str =
    "https://api.github.com/repos/leCielEtoile/GoogleIPv6BlockForVRChat/releases/latest";
const DOWNLOAD_PAGE_URL: &str =
    "https://github.com/leCielEtoile/GoogleIPv6BlockForVRChat/releases/latest";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("バージョンの形式が正しくありません")]
pub struct InvalidVersion;

impl FromStr for Version {
    type Err = InvalidVersion;

    /// `X.Y.Z` または `vX.Y.Z` を受け付ける。
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<u32> = s
            .strip_prefix('v')
            .unwrap_or(s)
            .split('.')
            .map(|part| part.parse().map_err(|_| InvalidVersion))
            .collect::<Result<_, _>>()?;
        match parts[..] {
            [major, minor, patch] => Ok(Self {
                major,
                minor,
                patch,
            }),
            _ => Err(InvalidVersion),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 実行中の版。開発用ビルド(0.0.0)では `None`。
pub fn current() -> Option<Version> {
    released(env!("APP_VERSION"))
}

fn released(version: &str) -> Option<Version> {
    version.parse().ok().filter(|v| {
        *v != Version {
            major: 0,
            minor: 0,
            patch: 0,
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 起動時と定期の確認。失敗しても画面には出さない。
    Automatic,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    NotChecked,
    Checking,
    UpToDate,
    Failed,
    Available(Version),
}

impl UpdateState {
    /// 確認が終わった後の状態。`latest` が `None` なら確認に失敗している。
    pub fn after_check(
        self,
        current: Option<Version>,
        latest: Option<Version>,
        trigger: Trigger,
    ) -> Self {
        match (latest, trigger) {
            (Some(latest), _) if current.is_none_or(|current| current < latest) => {
                Self::Available(latest)
            }
            (Some(_), _) => Self::UpToDate,
            (None, Trigger::Manual) => Self::Failed,
            (None, Trigger::Automatic) => self,
        }
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("ネットワークエラー: {0}")]
    Network(#[from] reqwest::Error),
    #[error("JSON解析エラー: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Version(#[from] InvalidVersion),
}

pub async fn fetch_latest() -> Result<Version, UpdateError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        // GitHub API は User-Agent のない要求を拒否する
        .user_agent(concat!("GoogleIPv6BlockForVRChat/", env!("APP_VERSION")))
        .build()?;
    let json = client
        .get(LATEST_API_URL)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    parse_latest(&json)
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

fn parse_latest(json: &str) -> Result<Version, UpdateError> {
    let release: Release = serde_json::from_str(json)?;
    Ok(release.tag_name.parse()?)
}

/// 既定のブラウザーで開く。管理者権限を引き継がないよう、エクスプローラーに任せる。
pub fn open_download_page() -> std::io::Result<()> {
    Command::new(crate::system::explorer()?)
        .arg(DOWNLOAD_PAGE_URL)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    #[test]
    fn compares_numerically() {
        assert!(v("v2.1.10") > v("v2.1.9"));
        assert!(v("v2.10.0") > v("v2.9.9"));
        assert!(v("v3.0.0") > v("v2.99.99"));
        assert_eq!(v("2.1.0"), v("v2.1.0"));
        assert_eq!(v("2.1.0").to_string(), "v2.1.0");
    }

    #[test]
    fn rejects_other_formats() {
        for s in ["", "v1.0", "v1.2.3.4", "v1.2.3-rc.1", "latest"] {
            assert_eq!(s.parse::<Version>(), Err(InvalidVersion), "{s}");
        }
    }

    #[test]
    fn treats_zero_as_a_development_build() {
        assert_eq!(released("0.0.0"), None);
        assert_eq!(released("2.1.0"), Some(v("2.1.0")));
    }

    #[test]
    fn reads_the_tag_from_the_api_response() {
        let json = r#"{"tag_name":"v2.1.0","draft":false,"assets":[]}"#;
        assert_eq!(parse_latest(json).unwrap(), v("2.1.0"));
        assert!(parse_latest(r#"{"message":"Not Found"}"#).is_err());
    }

    #[test]
    fn reports_only_newer_versions() {
        let check = |latest| {
            UpdateState::NotChecked.after_check(Some(v("2.1.0")), Some(v(latest)), Trigger::Manual)
        };
        assert_eq!(check("2.1.1"), UpdateState::Available(v("2.1.1")));
        assert_eq!(check("2.1.0"), UpdateState::UpToDate);
        assert_eq!(check("2.0.9"), UpdateState::UpToDate);
    }

    #[test]
    fn hides_only_automatic_failures() {
        let known = UpdateState::Available(v("2.2.0"));
        assert_eq!(
            known.after_check(Some(v("2.1.0")), None, Trigger::Automatic),
            known
        );
        assert_eq!(
            UpdateState::Checking.after_check(Some(v("2.1.0")), None, Trigger::Manual),
            UpdateState::Failed
        );
    }
}
