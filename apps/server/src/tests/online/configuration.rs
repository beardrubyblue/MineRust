//! Independent protocol 767 reader on the encrypted test connection.
use super::*;
use crate::{configuration::Configuration, registry::Registries};

const CORE: &[u8] = b"\x18\x07\x01\x09minecraft\x04core\x061.21.1";
const SETTINGS: &[u8] = b"\x0e\x00\x05en_us\x0c\x00\x01\x7f\x01\x00\x01";
const BRAND: &[u8] = b"\x19\x02\x0fminecraft:brand\x07vanilla";
const FINISH: &[u8] = &[1, 3];

async fn start(addr: SocketAddr) -> Encrypted<TcpStream> {
    let mut stream = admitted(addr).await;
    // Login ACK and two configuration frames arrive in the same encrypted write.
    stream
        .write_all(&[&[1, 3][..], BRAND, SETTINGS].concat())
        .await
        .unwrap();
    stream.flush().await.unwrap();
    assert_eq!(frame(&mut stream).await, b"\x0c\x01\x11minecraft:vanilla");
    assert_eq!(
        frame(&mut stream).await,
        b"\x0e\x01\x09minecraft\x04core\x061.21.1"
    );
    stream
}

async fn expect_key(src: &mut &[u8], expected: &str) {
    let len = read_length(src).await;
    let (key, tail) = src.split_at(len);
    assert_eq!(key, expected.as_bytes());
    *src = tail;
}

async fn verify_registries(stream: &mut Encrypted<TcpStream>) {
    // Split the pack response inside a string as well as across frame boundaries.
    for part in CORE.chunks(4) {
        stream.write_all(part).await.unwrap();
        stream.flush().await.unwrap();
    }
    let expected = Registries::load().unwrap();
    let mut total = 0;
    for registry in expected.synchronized() {
        let packet = frame(stream).await;
        let mut src = packet.as_slice();
        assert_eq!(src.read_u8().await.unwrap(), 0x07);
        expect_key(&mut src, &registry.key).await;
        assert_eq!(read_length(&mut src).await, registry.entries.len());
        for entry in &registry.entries {
            expect_key(&mut src, entry).await;
            assert_eq!(src.read_u8().await.unwrap(), 0); // Client has core data.
            total += 1;
        }
        assert!(src.is_empty());
    }
    assert_eq!(total, 313);
    let packet = frame(stream).await;
    let mut src = packet.as_slice();
    assert_eq!(src.read_u8().await.unwrap(), 0x0d);
    assert_eq!(read_length(&mut src).await, 13);
    let (mut tags, mut references) = (0, 0);
    for group in expected.tag_groups() {
        expect_key(&mut src, &group.registry).await;
        assert_eq!(read_length(&mut src).await, group.tags.len());
        for tag in &group.tags {
            expect_key(&mut src, &tag.key).await;
            assert_eq!(read_length(&mut src).await, tag.ids.len());
            tags += 1;
            for id in &tag.ids {
                assert_eq!(read_length(&mut src).await, usize::from(*id));
                references += 1;
            }
        }
    }
    assert_eq!((tags, references), (514, 6362));
    assert!(src.is_empty());
    assert_eq!(frame(stream).await, [3]);
}

async fn expect_close(stream: &mut Encrypted<TcpStream>) {
    let result = timeout(Duration::from_secs(3), stream.read_u8())
        .await
        .unwrap();
    assert_eq!(
        result.unwrap_err().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
}

#[tokio::test]
async fn only_finish_ack_enters_play_and_both_spawn_acks_are_required() {
    let addr = fixture(200, VALID, ID).await;
    const TP: &[u8] = &[2, 0, 1];
    const BATCH: &[u8] = &[5, 8, 0x40, 0x80, 0, 0];
    for (first, second) in [(TP, BATCH), (BATCH, TP)] {
        let mut stream = start(addr).await;
        verify_registries(&mut stream).await;
        // The player slot remains reserved until after the final ACK.
        expect_denied(addr, "занято").await;
        stream
            .write_all(&[SETTINGS, BRAND, FINISH].concat())
            .await
            .unwrap();
        stream.flush().await.unwrap();
        for id in [
            0x2b, 0x3e, 0x38, 0x5d, 0x64, 0x25, 0x56, 0x55, 0x54, 0x22, 0x40,
        ] {
            let packet = frame(&mut stream).await;
            assert_eq!(packet[0], id);
            if id == 0x22 {
                assert_eq!(packet[1], 13);
            }
            if id == 0x40 {
                assert_eq!(packet.last(), Some(&1));
                let mut coords = &packet[1..];
                for value in [0.5, 64.0, 0.5] {
                    assert_eq!(coords.read_f64().await.unwrap(), value);
                }
            }
        }
        assert_eq!(frame(&mut stream).await, [0x0d]);
        for i in 0..4 {
            let packet = frame(&mut stream).await;
            assert_eq!(packet[0], 0x27);
            if i == 0 {
                assert_eq!(packet[1..9], [0; 8]);
            }
        }
        assert_eq!(frame(&mut stream).await, [0x0c, 4]);
        stream.write_all(first).await.unwrap();
        stream.flush().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        check_status(addr).await;
        stream.write_all(second).await.unwrap();
        stream.flush().await.unwrap();
        // The second batch can already be in flight if the batch ACK came first.
        assert_eq!(frame(&mut stream).await, [0x0d]);
        for _ in 0..4 {
            assert_eq!(frame(&mut stream).await[0], 0x27);
        }
        assert_eq!(frame(&mut stream).await, [0x0c, 4]);
        tokio::time::sleep(Duration::from_millis(110)).await;
        crate::tests::check_count(addr, 1).await;
        stream.shutdown().await.unwrap();
        expect_close(&mut stream).await;
        check_status(addr).await;
    }
}

#[tokio::test]
async fn missing_or_incompatible_core_gets_a_configuration_disconnect_before_registries() {
    let addr = fixture(200, VALID, ID).await;
    for reply in [
        &b"\x02\x07\x00"[..],
        b"\x16\x07\x01\x09minecraft\x04core\x041.21",
    ] {
        let mut stream = start(addr).await;
        stream.write_all(reply).await.unwrap();
        stream.flush().await.unwrap();
        let packet = frame(&mut stream).await;
        assert_eq!(&packet[..9], b"\x02\x0a\x08\x00\x04text");
        assert!(String::from_utf8_lossy(&packet).contains("minecraft:core 1.21.1"));
        expect_close(&mut stream).await;
    }
    check_status(addr).await;
}

#[tokio::test]
async fn out_of_order_frames_or_aborted_configuration_do_not_reach_play() {
    let addr = fixture(200, VALID, ID).await;
    let mut early = start(addr).await;
    early.write_all(FINISH).await.unwrap();
    early.flush().await.unwrap();
    expect_close(&mut early).await;
    for reply in [CORE, &[2, 3, 0], &[]] {
        let mut stream = start(addr).await;
        verify_registries(&mut stream).await;
        stream.write_all(reply).await.unwrap();
        stream.shutdown().await.unwrap();
        expect_close(&mut stream).await;
    }
    let mut excessive = start(addr).await;
    excessive.write_all(&BRAND.repeat(31)).await.unwrap();
    excessive.flush().await.unwrap();
    expect_close(&mut excessive).await;
    drop(admitted(addr).await);
    check_status(addr).await;
}

#[tokio::test(start_paused = true)]
async fn configuration_has_one_deadline_for_both_phases_and_stalled_writes() {
    let config = Configuration::new(&Registries::load().unwrap()).unwrap();
    for capacity in [64, 65536] {
        let (mut server, mut client) = tokio::io::duplex(capacity);
        let begin = tokio::time::Instant::now();
        let (result, ()) = tokio::join!(config.run(&mut server), async {
            tokio::time::sleep(Duration::from_secs(29)).await;
            client.write_all(CORE).await.unwrap();
        });
        assert_eq!(result.err().unwrap().kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(begin.elapsed(), Duration::from_secs(30));
    }
}

#[tokio::test]
async fn settings_updates_during_configuration_are_bounded_by_the_world_radius() {
    let config = Configuration::new(&Registries::load().unwrap()).unwrap();
    for (distance, expected) in [(1, 2), (3, 3), (16, 4)] {
        let (mut server, mut client) = tokio::io::duplex(65536);
        let mut updated = SETTINGS.to_vec();
        updated[8] = distance;
        client
            .write_all(&[SETTINGS, CORE, &updated, FINISH].concat())
            .await
            .unwrap();
        let settings = timeout(Duration::from_secs(2), config.run(&mut server))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(settings.view_distance, expected);
    }
}
