//! Real TCP against the same accept loop as the binary, on a fresh loopback port per test.
mod online;

use minerust_protocol::status;
use std::{io::ErrorKind, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

// Independent wire examples. Do not use the server's own encoder to check its replies.
const LOGIN: &[u8] = b"\x10\x00\xff\x05\x09localhost\x63\xdd\x02";
const START: &[u8] =
    b"\x18\x00\x06Test_1\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f";
const PING: &[u8] = b"\x09\x01abcdefgh";

async fn start_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = super::Server::new(None, crate::registry::Registries::load().unwrap()).unwrap();
    tokio::spawn(super::serve(listener, server));
    addr
}

async fn exchange(addr: SocketAddr, request: &[u8]) -> Vec<u8> {
    timeout(Duration::from_secs(3), async {
        let mut client = TcpStream::connect(addr).await.unwrap();
        client.write_all(request).await.unwrap();
        // Keep the write side open. A complete packet must not require client EOF.
        let mut reply = vec![];
        client.read_to_end(&mut reply).await.unwrap();
        reply
    })
    .await
    .expect("server did not close the connection")
}

async fn check_status(addr: SocketAddr) {
    check_count(addr, 0).await;
}

async fn check_count(addr: SocketAddr, expected: u32) {
    timeout(Duration::from_secs(3), async {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let (reply, _) = status::query(&mut stream, "localhost", addr.port())
            .await
            .unwrap();
        assert_eq!(reply.version.protocol, 767);
        assert_eq!(reply.version.name, "1.21.1");
        let players = reply.players.unwrap();
        assert_eq!((players.online, players.max), (expected, 1));
    })
    .await
    .expect("status stopped responding");
}

// All three messages fit in one-byte length prefixes.
fn assert_disconnect(reply: &[u8], reason: &str) {
    let json = format!(r#"{{"text":"{reason}"}}"#);
    assert!(json.len() + 2 < 128);
    assert_eq!(
        reply,
        [
            &[(json.len() + 2) as u8, 0, json.len() as u8][..],
            json.as_bytes()
        ]
        .concat()
    );
}

#[tokio::test]
async fn login_version_and_transfer_have_distinct_reasons_then_status_still_works() {
    let addr = start_server().await;
    let mut incompatible = LOGIN.to_vec();
    incompatible[2] = 0xfe; // 766
    let mut transfer = LOGIN.to_vec();
    *transfer.last_mut().unwrap() = 3;
    for (request, reason) in [
        ([LOGIN, START].concat(), "MineRust · Вход пока закрыт"),
        (incompatible.clone(), "Нужен Minecraft Java 1.21.1"),
        (
            [incompatible.as_slice(), START].concat(),
            "Нужен Minecraft Java 1.21.1",
        ),
        (
            transfer,
            "MineRust · Переход с другого сервера не поддерживается",
        ),
    ] {
        assert_disconnect(&exchange(addr, &request).await, reason);
        check_status(addr).await;
    }
}

#[tokio::test]
async fn status_accepts_version_discovery_and_direct_ping() {
    let addr = start_server().await;
    let discover = b"\x13\x00\xff\xff\xff\xff\x0f\x09localhost\x63\xdd\x01";
    let request = [&discover[..], PING].concat();
    assert_eq!(exchange(addr, &request).await, PING);
    let request = [&discover[..], &[1, 0], PING].concat();
    let reply = exchange(addr, &request).await;
    assert!(reply.ends_with(PING));
    assert!(String::from_utf8_lossy(&reply).contains(r#""protocol":767"#));
}

#[tokio::test]
async fn malformed_frames_only_close_the_offending_socket() {
    let addr = start_server().await;
    for bytes in [
        b"\x07\x00\x01\x01a\x63\xdd\x04".to_vec(),
        b"\x08\x00\x01\x01a\x63\xdd\x02\x00".to_vec(),
        [LOGIN, &[1, 0]].concat(),
        [LOGIN, &[127]].concat(),
    ] {
        assert!(exchange(addr, &bytes).await.is_empty());
        check_status(addr).await;
    }
}

#[tokio::test]
async fn stalled_handshake_and_login_time_out_without_blocking_status() {
    let addr = start_server().await;
    let mut silent = TcpStream::connect(addr).await.unwrap();
    let mut partial = TcpStream::connect(addr).await.unwrap();
    partial.write_all(LOGIN).await.unwrap();
    partial.write_all(&START[..4]).await.unwrap();
    check_status(addr).await;
    // Neither client should be rejected just because the next bytes are delayed.
    for socket in [&silent, &partial] {
        assert_eq!(
            socket.try_read(&mut [0]).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    }
    timeout(Duration::from_secs(8), async {
        assert_eq!(silent.read(&mut [0]).await.unwrap(), 0);
        assert_eq!(partial.read(&mut [0]).await.unwrap(), 0);
    })
    .await
    .expect("stalled connections did not time out");
    check_status(addr).await;
}
