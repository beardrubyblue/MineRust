use minerust_protocol::handshake::{self, Intent};
use minerust_protocol::status::{self, Players, Status};
use std::{io::ErrorKind, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
use tokio::time::timeout;

// Protocol 767, localhost:25565, next state Status. Deliberately independent of the codec.
const HANDSHAKE: &[u8] = b"\x10\x00\xff\x05\x09localhost\x63\xdd\x01";

fn server_info() -> Status {
    Status::new("Проверка связи", Players { online: 0, max: 1 })
}

#[tokio::test]
async fn full_exchange_with_fragmented_packets() {
    // The buffer is smaller than the handshake, response and ping.
    let (mut client, mut server) = duplex(3);
    let info = server_info();
    timeout(Duration::from_secs(3), async {
        let (reply, result) = tokio::join!(status::query(&mut client, "localhost", 25565), async {
            let hello = handshake::read(&mut server).await?;
            assert_eq!(hello.intent, Intent::Status);
            assert_eq!(hello.protocol_version, 767);
            status::respond(&mut server, &info).await
        });
        result.unwrap();
        let (received, _) = reply.unwrap();
        assert_eq!(received.version.name, "1.21.1");
        assert_eq!(received.version.protocol, 767);
        assert_eq!(received.description["text"], "Проверка связи");
        assert_eq!(received.players.unwrap().online, 0);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn echoes_a_direct_ping_byte_for_byte() {
    let (mut client, mut server) = duplex(128);
    let ping = [9, 1, 255, 0, 0, 2, 4, 6, 8, 10];
    client.write_all(&ping).await.unwrap();
    client.shutdown().await.unwrap();
    status::respond(&mut server, &server_info()).await.unwrap();
    drop(server);
    let mut reply = vec![];
    client.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, ping);
}

#[tokio::test]
async fn client_sends_one_status_handshake_and_request() {
    let (mut client, mut server) = duplex(128);
    server.shutdown().await.unwrap();
    assert!(
        status::query(&mut client, "localhost", 25565)
            .await
            .is_err()
    );
    drop(client);
    let mut sent = vec![];
    server.read_to_end(&mut sent).await.unwrap();
    assert_eq!(sent, [HANDSHAKE, &[1, 0]].concat());
}

#[tokio::test]
async fn client_rejects_an_unrelated_pong() {
    let (mut client, mut server) = duplex(512);
    let json = br#"{"version":{"name":"1.21.1","protocol":767},"description":"Test"}"#;
    let len = json.len() as u8;
    server.write_all(&[len + 2, 0, len]).await.unwrap();
    server.write_all(json).await.unwrap();
    server
        .write_all(&[9, 1, 0, 0, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    server.shutdown().await.unwrap();
    let error = status::query(&mut client, "localhost", 25565)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}
