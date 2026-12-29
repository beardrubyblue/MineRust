//! Exercise the real TCP state machine with a local, test-only session endpoint.
use super::{LOGIN, START, check_status};
use crate::{Server, auth::Sessions, crypto::Encrypted, serve};
use openssl::{encrypt::Encrypter, pkey::PKey, rsa::Padding};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use uuid::Uuid;

const ID: Uuid = Uuid::from_u128(0x00010203_0405_0607_0809_0a0b0c0d0e0f);
const VALID: &str = r#"{"id":"000102030405060708090a0b0c0d0e0f","name":"Test_1","properties":[]}"#;

async fn fixture(status: u16, body: &str, allowed: Uuid) -> SocketAddr {
    let mock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sessions = Sessions::fixture(vec![allowed], mock.local_addr().unwrap());
    let response = format!(
        "HTTP/1.1 {status} test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::spawn(async move {
        loop {
            let (socket, _) = mock.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let hash = line
                .strip_prefix("GET /session/minecraft/hasJoined?username=Test_1&serverId=")
                .unwrap()
                .strip_suffix(" HTTP/1.1\r\n")
                .unwrap()
                .trim_start_matches('-');
            assert!((1..=40).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit()));
            while line != "\r\n" {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            }
            reader
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    });
    let server = Server::new(Some(sessions), crate::registry::Registries::load().unwrap()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, server));
    addr
}

async fn read_length<R: AsyncRead + Unpin>(src: &mut R) -> usize {
    let mut value = 0;
    for shift in [0, 7, 14] {
        let byte = src.read_u8().await.unwrap();
        value |= usize::from(byte & 0x7f) << shift;
        if byte < 128 {
            return value;
        }
    }
    panic!("bad test frame");
}

async fn frame<R: AsyncRead + Unpin>(src: &mut R) -> Vec<u8> {
    timeout(Duration::from_secs(3), async {
        let mut bytes = vec![0; read_length(src).await];
        src.read_exact(&mut bytes).await.unwrap();
        bytes
    })
    .await
    .expect("server response timed out")
}

async fn attempt(addr: SocketAddr, valid_token: bool) -> Encrypted<TcpStream> {
    let mut socket = TcpStream::connect(addr).await.unwrap();
    socket.write_all(&[LOGIN, START].concat()).await.unwrap();
    let request = frame(&mut socket).await;
    assert_eq!(&request[..2], &[1, 0]);
    let mut rest = &request[2..];
    let len = read_length(&mut rest).await;
    let (der, tail) = rest.split_at(len);
    assert_eq!(tail.len(), 6);
    assert_eq!((tail[0], tail[5]), (4, 1));
    let mut token = tail[1..5].to_vec();
    if !valid_token {
        token[0] ^= 1;
    }

    let public = PKey::public_key_from_der(der).unwrap();
    assert_eq!(public.size(), 256);
    let mut cipher = Encrypter::new(&public).unwrap();
    cipher.set_rsa_padding(Padding::PKCS1).unwrap();
    let key = [0x92; 16];
    let mut response = vec![0x85, 0x04, 1]; // 517 bytes, Encryption Response.
    for field in [key.as_slice(), token.as_slice()] {
        let mut data = [0; 256];
        assert_eq!(cipher.encrypt(field, &mut data).unwrap(), data.len());
        response.extend_from_slice(&[0x80, 2]);
        response.extend_from_slice(&data);
    }
    for part in response.chunks(37) {
        socket.write_all(part).await.unwrap();
    }
    Encrypted::new(socket, &key).unwrap()
}

async fn admitted(addr: SocketAddr) -> Encrypted<TcpStream> {
    let mut stream = attempt(addr, true).await;
    let packet = frame(&mut stream).await;
    let mut expected = vec![2];
    expected.extend_from_slice(&ID.as_u128().to_be_bytes());
    expected.extend_from_slice(b"\x06Test_1\x00\x01");
    assert_eq!(packet, expected);
    stream
}

async fn expect_denied(addr: SocketAddr, reason: &str) {
    let mut stream = attempt(addr, true).await;
    let packet = frame(&mut stream).await;
    assert_eq!(packet[0], 0);
    let mut fields = &packet[1..];
    assert_eq!(read_length(&mut fields).await, fields.len());
    let text: serde_json::Value = serde_json::from_slice(fields).unwrap();
    assert!(text["text"].as_str().unwrap().contains(reason));
    check_status(addr).await;
}

#[tokio::test]
async fn online_mode_reserves_one_place_until_ack_and_releases_it_on_disconnect() {
    let addr = fixture(200, VALID, ID).await;
    let mut first = admitted(addr).await;
    expect_denied(addr, "занято").await;
    first.write_all(&[1, 3]).await.unwrap();
    first.flush().await.unwrap();
    let packet = frame(&mut first).await;
    assert_eq!(&packet[..9], b"\x02\x0a\x08\x00\x04text");
    assert!(String::from_utf8_lossy(&packet).contains("Вход подтверждён"));
    drop(first);
    let mut second = admitted(addr).await;
    second.write_all(&[1, 0]).await.unwrap(); // This is not a Login Acknowledged.
    second.flush().await.unwrap();
    assert_eq!(second.read(&mut [0]).await.unwrap(), 0);
    let mut third = admitted(addr).await;
    third.shutdown().await.unwrap();
    assert_eq!(third.read(&mut [0]).await.unwrap(), 0);
    drop(admitted(addr).await);
    check_status(addr).await;
}

#[tokio::test]
async fn rejects_an_invalid_challenge_before_profile_admission() {
    let addr = fixture(200, VALID, ID).await;
    let mut stream = attempt(addr, false).await;
    assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
    drop(admitted(addr).await);
}

#[tokio::test]
async fn profile_checks_fail_closed_even_when_the_claimed_id_is_on_the_list() {
    for (status, body, expected) in [
        (204, String::new(), "не подтверждена"),
        (503, String::new(), "недоступен"),
        (200, "null".into(), "не подтверждена"),
        (200, VALID.replace("Test_1", "Test_2"), "не подтверждена"),
        (
            200,
            VALID.replace("00010203", "00010204"),
            "не подтверждена",
        ),
        (200, "x".repeat(65537), "не подтверждена"),
    ] {
        expect_denied(fixture(status, &body, ID).await, expected).await;
    }
    expect_denied(
        fixture(200, VALID, Uuid::from_u128(1)).await,
        "списке доступа",
    )
    .await;
}

#[tokio::test]
async fn busy_login_workers_do_not_block_status_and_return_permits_on_eof() {
    let addr = fixture(200, VALID, ID).await;
    let mut pending = Vec::new();
    for _ in 0..4 {
        let mut client = TcpStream::connect(addr).await.unwrap();
        client.write_all(&[LOGIN, START].concat()).await.unwrap();
        assert_eq!(frame(&mut client).await[0], 1); // Awaiting Encryption Response.
        pending.push(client);
    }
    check_status(addr).await;
    let busy = super::exchange(addr, &[LOGIN, START].concat()).await;
    super::assert_disconnect(&busy, "MineRust · Слишком много попыток входа");
    let mut released = pending.pop().unwrap();
    released.shutdown().await.unwrap();
    let closed = timeout(Duration::from_secs(3), released.read_u8())
        .await
        .unwrap();
    assert_eq!(
        closed.unwrap_err().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
    drop(admitted(addr).await);
}
