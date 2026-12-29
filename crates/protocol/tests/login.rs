use minerust_protocol::{
    handshake::{self, Intent},
    login,
};
use std::{io::ErrorKind, time::Duration};
use tokio::io::{AsyncWriteExt, duplex};
use tokio::time::timeout;

const HELLO: &[u8] = b"\x10\x00\xff\x05\x09localhost\x63\xdd\x02";
const START: &[u8] =
    b"\x18\x00\x06Test_1\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f";

#[tokio::test]
async fn fragmented_handshake_and_start_consume_exactly_two_packets() {
    let (mut client, mut server) = duplex(1);
    timeout(Duration::from_secs(3), async {
        tokio::join!(
            async {
                client.write_all(HELLO).await.unwrap();
                client.write_all(START).await.unwrap();
            },
            async {
                let hello = handshake::read(&mut server).await.unwrap();
                assert_eq!(hello.intent, Intent::Login);
                assert_eq!(hello.protocol_version, 767);
                let profile = login::read_start(&mut server).await.unwrap();
                assert_eq!(profile.username, "Test_1");
                assert_eq!(profile.uuid, 0x00010203_0405_0607_0809_0a0b0c0d0e0f);
            }
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rejects_malformed_handshakes() {
    for data in [
        &b"\x07\x01\x01\x01a\x63\xdd\x02"[..], // Wrong packet ID.
        b"\x07\x00\x01\x01a\x63\xdd\x04",      // Unknown intent.
        b"\x08\x00\x01\x01a\x63\xdd\x01\x00",  // Trailing byte.
        b"\x07\x00\x01\x01\xff\x63\xdd\x01",   // Invalid UTF-8.
        b"\x05\x00\x01\x01a\x63",              // Partial port.
        b"\x81\x08",                           // Oversize frame, no body.
    ] {
        assert!(handshake::read(&mut &data[..]).await.is_err(), "{data:?}");
    }
    // A complete 256-character host fits inside the frame cap but exceeds the string cap.
    let mut overlong = vec![0x88, 0x02, 0, 0xff, 5, 0x80, 2];
    overlong.extend([b'a'; 256]);
    overlong.extend([0x63, 0xdd, 1]);
    assert!(handshake::read(&mut overlong.as_slice()).await.is_err());
}

fn start_packet(name: &[u8], uuid_len: usize) -> Vec<u8> {
    let mut packet = vec![(2 + name.len() + uuid_len) as u8, 0, name.len() as u8];
    packet.extend_from_slice(name);
    packet.resize(packet.len() + uuid_len, 0);
    packet
}

#[tokio::test]
async fn login_start_requires_a_valid_name_and_exactly_one_uuid() {
    let valid = start_packet(b"0123456789abcdef", 16);
    let mut bytes = valid.as_slice();
    assert_eq!(
        login::read_start(&mut bytes).await.unwrap().username,
        "0123456789abcdef"
    );
    let mut wrong_id = START.to_vec();
    wrong_id[1] = 1;
    for packet in [
        start_packet(b"", 16),
        start_packet(b"0123456789abcdefg", 16),
        start_packet(b"A B", 16),
        start_packet(b"x\n", 16),
        start_packet(b"\xff", 16),
        start_packet(b"Player", 0),
        start_packet(b"Player", 15),
        start_packet(b"Player", 17),
        wrong_id,
    ] {
        assert!(login::read_start(&mut packet.as_slice()).await.is_err());
    }
    let error = login::read_start(&mut &[127][..]).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

#[tokio::test]
async fn disconnect_encodes_json_with_utf8_byte_lengths() {
    let mut packet = vec![];
    login::disconnect(&mut packet, "Тест \"1\"\n")
        .await
        .unwrap();
    let component = r#"{"text":"Тест \"1\"\n"}"#.as_bytes();
    assert_eq!(packet[0] as usize, packet.len() - 1);
    assert_eq!(packet[1], 0);
    assert_eq!(packet[2] as usize, component.len());
    assert_eq!(&packet[3..], component);
}
