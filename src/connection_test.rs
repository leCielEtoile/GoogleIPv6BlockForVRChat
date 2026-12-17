use std::{
    io::ErrorKind,
    net::{Ipv6Addr, SocketAddrV6},
    time::Duration,
};
use thiserror::Error;
use tokio::{net::TcpStream, time::timeout};

#[derive(Debug, Error)]
#[error("DNS解決エラー: {0}")]
pub struct TestError(#[from] std::io::Error);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestOutcome {
    Blocked,
    NotBlocked,
    /// 回線で IPv6 を使えず、ブロックが効いているかを確かめられない。
    NoIpv6,
}

pub async fn test_ipv6_block() -> Result<TestOutcome, TestError> {
    let Some(addr) = resolve_google_ipv6().await? else {
        return Ok(TestOutcome::NoIpv6);
    };
    let sock = SocketAddrV6::new(addr, 80, 0, 0);
    let result = timeout(Duration::from_secs(3), TcpStream::connect(sock)).await;
    Ok(match result {
        Ok(Ok(_stream)) => TestOutcome::NotBlocked,
        Ok(Err(e)) => classify(e.kind()),
        Err(_timeout) => TestOutcome::Blocked,
    })
}

async fn resolve_google_ipv6() -> Result<Option<Ipv6Addr>, TestError> {
    let mut addrs = tokio::net::lookup_host("google.com:80").await?;
    Ok(addrs.find_map(|sa| match sa {
        std::net::SocketAddr::V6(v6) => Some(*v6.ip()),
        std::net::SocketAddr::V4(_) => None,
    }))
}

/// 経路がないときは、ファイアウォールによる拒否とは別のエラーになる。
fn classify(error: ErrorKind) -> TestOutcome {
    if matches!(
        error,
        ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable | ErrorKind::AddrNotAvailable
    ) {
        TestOutcome::NoIpv6
    } else {
        TestOutcome::Blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_not_mistake_a_missing_route_for_blocking() {
        assert_eq!(classify(ErrorKind::NetworkUnreachable), TestOutcome::NoIpv6);
        assert_eq!(classify(ErrorKind::PermissionDenied), TestOutcome::Blocked);
    }
}
