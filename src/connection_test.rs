use std::{
    net::{Ipv6Addr, SocketAddrV6},
    time::Duration,
};
use thiserror::Error;
use tokio::{net::TcpStream, time::timeout};

#[derive(Debug, Error)]
pub enum TestError {
    #[error("GoogleのIPv6アドレスが見つかりませんでした")]
    NoIPv6Address,
    #[error("DNS解決エラー: {0}")]
    Dns(#[from] std::io::Error),
}

pub async fn test_ipv6_block() -> Result<bool, TestError> {
    match resolve_google_ipv6().await {
        Ok(addr) => Ok(is_connection_blocked(addr, 80).await),
        Err(TestError::NoIPv6Address) => Ok(true), // IPv6 未解決 = 到達不能と同等
        Err(e) => Err(e),
    }
}

async fn resolve_google_ipv6() -> Result<Ipv6Addr, TestError> {
    let mut addrs = tokio::net::lookup_host("google.com:80").await?;
    addrs
        .find_map(|sa| match sa {
            std::net::SocketAddr::V6(v6) => Some(*v6.ip()),
            std::net::SocketAddr::V4(_) => None,
        })
        .ok_or(TestError::NoIPv6Address)
}

async fn is_connection_blocked(addr: Ipv6Addr, port: u16) -> bool {
    let sock = SocketAddrV6::new(addr, port, 0, 0);
    match timeout(Duration::from_secs(3), TcpStream::connect(sock)).await {
        Err(_timeout) => true,
        Ok(Err(_refused)) => true,
        Ok(Ok(_stream)) => false,
    }
}
