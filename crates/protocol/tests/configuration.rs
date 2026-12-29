#![cfg(feature = "server")]

use minerust_protocol::{
    configuration::{self, ClientPacket, RegistryPackets},
    play,
};
use std::io::ErrorKind;

const CORE: &[u8] = b"\x18\x07\x01\x09minecraft\x04core\x061.21.1";
const SETTINGS: &[u8] = b"\x0e\x00\x05en_us\x0c\x00\x01\x7f\x01\x00\x01";

#[tokio::test]
async fn offers_only_vanilla_and_the_matching_core_pack() {
    let mut bytes = vec![];
    configuration::offer(&mut bytes).await.unwrap();
    assert_eq!(
        bytes,
        b"\x14\x0c\x01\x11minecraft:vanilla\x18\x0e\x01\x09minecraft\x04core\x061.21.1"
    );
    assert_eq!(
        configuration::read(&mut &CORE[..]).await.unwrap(),
        ClientPacket::KnownPacks { core: true }
    );
    for mut packet in [
        &b"\x02\x07\x00"[..],
        b"\x18\x07\x01\x09minecraft\x04core\x061.21.0",
        b"\x18\x07\x01\x09minecraft\x04test\x061.21.1",
        b"\x18\x07\x01\x09something\x04core\x061.21.1",
    ] {
        assert_eq!(
            configuration::read(&mut packet).await.unwrap(),
            ClientPacket::KnownPacks { core: false }
        );
    }
}

#[tokio::test]
async fn settings_brand_and_finish_leave_the_next_frame_intact() {
    let bytes = [
        SETTINGS,
        b"\x19\x02\x0fminecraft:brand\x07vanilla",
        b"\x05\x02\x01x\xff\x00",
        b"\x01\x03\x01\x04",
    ]
    .concat();
    let mut src = bytes.as_slice();
    for expected in [
        ClientPacket::Information { view_distance: 12 },
        ClientPacket::PluginMessage,
        ClientPacket::PluginMessage,
        ClientPacket::Finish,
    ] {
        assert_eq!(configuration::read(&mut src).await.unwrap(), expected);
    }
    assert_eq!(src, [1, 4]);
}

#[tokio::test]
async fn rejects_unexpected_counts_fields_trailing_bytes_and_large_frames() {
    for mut bad in [
        &b"\x02\x07\x02"[..],
        b"\x06\x07\xff\xff\xff\xff\x0f",
        b"\x03\x07\x00\x01",
        b"\x02\x03\x00",
        b"\x01\x04",
        b"\x02\x02\x00",
        b"\x13\x02\x0fminecraft:brand\x00\x00",
        b"\x80\x80\x04", // oversized length without body
    ] {
        assert_eq!(
            configuration::read(&mut bad).await.unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }
    for (i, bad) in [(8, 0xff), (9, 3), (10, 2), (12, 2), (13, 2), (14, 2)] {
        let mut bytes = SETTINGS.to_vec();
        bytes[i] = bad;
        assert!(configuration::read(&mut &bytes[..]).await.is_err());
    }
}

#[tokio::test]
async fn registry_keys_and_tag_ids_are_framed_in_order_and_reusable() {
    let entries = ["z".to_owned(), "a".to_owned()];
    let ids = [127, 128, 26683];
    let tags = [("t", ids.as_slice()), ("u", &[][..])];
    let packets = RegistryPackets::encode(
        [("r", entries.as_slice())].into_iter(),
        [("b", tags.into_iter())].into_iter(),
    )
    .unwrap();
    let mut bytes = vec![];
    packets.send_and_finish(&mut bytes).await.unwrap();
    assert_eq!(bytes,b"\x0a\x07\x01r\x02\x01z\x00\x01a\x00\x11\x0d\x01\x01b\x02\x01t\x03\x7f\x80\x01\xbb\xd0\x01\x01u\x00\x01\x03");
    let mut second = vec![];
    packets.send_and_finish(&mut second).await.unwrap();
    assert_eq!(second, bytes);
}

#[tokio::test]
async fn play_disconnect_has_its_own_packet_id() {
    let mut bytes = vec![];
    play::disconnect(&mut bytes, "OK").await.unwrap();
    assert_eq!(bytes, b"\x0e\x1d\x0a\x08\x00\x04text\x00\x02OK\x00");
}
