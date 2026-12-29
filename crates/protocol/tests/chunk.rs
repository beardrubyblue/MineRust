#![cfg(feature = "server")]
use minerust_protocol::chunk::{FlatColumn, LAYER};

fn column(surface: &[u16; LAYER]) -> FlatColumn<'_> {
    FlatColumn {
        sections: 24,
        solid_sections: 8,
        air: 0,
        foundation: 1,
        biome: 39,
        surface,
    }
}

fn take<'a>(src: &mut &'a [u8], n: usize) -> &'a [u8] {
    src.split_off(..n).expect("truncated chunk")
}

fn long(src: &mut &[u8]) -> u64 {
    u64::from_be_bytes(take(src, 8).try_into().unwrap())
}

#[test]
fn overworld_column_matches_protocol_767_from_coordinates_to_last_light_array() {
    // Separate palette entries at opposite ends of two different Z rows.
    let mut surface = [200; LAYER];
    surface[15] = 3;
    surface[16] = 3;
    let packet = column(&surface).encode(-1, 7).unwrap();
    let mut src = packet.as_slice();
    assert_eq!(take(&mut src, 9), [0x27, 255, 255, 255, 255, 0, 0, 0, 7]);
    assert_eq!(take(&mut src, 1), [10]);
    for name in ["WORLD_SURFACE", "MOTION_BLOCKING"] {
        assert_eq!(take(&mut src, 3), [12, 0, name.len() as u8]);
        assert_eq!(take(&mut src, name.len()), name.as_bytes());
        assert_eq!(take(&mut src, 4), [0, 0, 0, 37]);
        // Seven 9-bit heights per word, only four in the last one.
        for index in 0..37 {
            let mut word = long(&mut src);
            for _ in 0..if index == 36 { 4 } else { 7 } {
                assert_eq!(word & 511, 128);
                word >>= 9;
            }
            assert_eq!(word, 0);
        }
    }
    assert_eq!(take(&mut src, 1), [0]); // TAG_End
    let size = take(&mut src, 2);
    assert_eq!(size[0] & 128, 128);
    let mut data = take(
        &mut src,
        usize::from(size[0] & 127) + 128 * usize::from(size[1]),
    );
    for section in 0..24 {
        match section {
            0..=6 => assert_eq!(take(&mut data, 5), [16, 0, 0, 1, 0]),
            7 => {
                assert_eq!(take(&mut data, 10), [16, 0, 4, 3, 1, 200, 1, 3, 128, 2]);
                assert_eq!(take(&mut data, 1920), [0; 1920]);
                assert_eq!(long(&mut data), 0x2111_1111_1111_1111);
                assert_eq!(long(&mut data), 0x1111_1111_1111_1112);
                for _ in 2..16 {
                    assert_eq!(long(&mut data), 0x1111_1111_1111_1111);
                }
            }
            _ => assert_eq!(take(&mut data, 5), [0; 5]),
        }
        assert_eq!(take(&mut data, 3), [0, 39, 0]);
    }
    assert!(data.is_empty());
    assert_eq!(take(&mut src, 2), [0, 1]); // no block entities, one sky mask word
    assert_eq!(long(&mut src), 0x03ff_fe00);
    assert_eq!(take(&mut src, 2), [0, 1]); // no block light, one empty sky word
    assert_eq!(long(&mut src), 0x01ff);
    assert_eq!(take(&mut src, 1), [1]);
    assert_eq!(long(&mut src), 0x03ff_ffff);
    assert_eq!(take(&mut src, 1), [17]);
    for _ in 0..17 {
        assert_eq!(take(&mut src, 2), [128, 16]);
        assert_eq!(take(&mut src, 2048), [0xff; 2048]);
    }
    assert_eq!(src, [0]);
}

#[test]
fn rejects_impossible_floor_or_phantom_light_and_limits_the_local_palette() {
    let base = column(&[1; LAYER]);
    assert!(base.encode(0, 0).is_ok());
    for (sections, solid_sections) in [(0, 0), (24, 0), (24, 24), (62, 1)] {
        let c = FlatColumn {
            sections,
            solid_sections,
            ..base
        };
        assert!(c.encode(0, 0).is_err());
    }
    assert!(column(&[0; LAYER]).encode(0, 0).is_err());
    let mut states = std::array::from_fn(|i| (i % 16 + 1) as u16);
    assert!(column(&states).encode(0, 0).is_ok());
    states[0] = 17;
    assert!(column(&states).encode(0, 0).is_err());
}
