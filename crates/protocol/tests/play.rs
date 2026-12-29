#![cfg(feature = "server")]
use minerust_protocol::play::{Input, batch, read};

#[tokio::test]
async fn split_frames_by_length_and_reject_bad_control_fields() {
    let mut src = &[
        3, 0x00, 0x81, 1, 5, 0x08, 0x3f, 0, 0, 0, 2, 0x1d, 1, 9, 0x18, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff,
    ][..];
    for expected in [
        Input::Teleport(129),
        Input::Batch(0.5),
        Input::Other,
        Input::KeepAlive(-1),
    ] {
        assert_eq!(read(&mut src).await.unwrap(), expected);
    }
    assert!(src.is_empty());
    for bytes in [
        &[1, 0x3a][..],
        &[3, 0x00, 1, 2],
        &[1, 0x18],
        &[2, 0x1d, 2],
        &[0x81, 0x90, 2],
    ] {
        assert!(read(&mut &bytes[..]).await.is_err());
    }
    for rate in [f32::NAN, f32::INFINITY, 0.0, -0.5] {
        let mut frame = vec![5, 0x08];
        frame.extend_from_slice(&rate.to_be_bytes());
        assert!(read(&mut &frame[..]).await.is_err());
    }
}

#[tokio::test]
async fn position_and_rotation_must_be_finite_even_in_combined_updates() {
    let mut frame = vec![34, 0x1b];
    for value in [-0.5f64, 64.0, 16.0] {
        frame.extend_from_slice(&value.to_be_bytes());
    }
    frame.extend_from_slice(&[0; 9]);
    assert_eq!(
        read(&mut &frame[..]).await.unwrap(),
        Input::Position {
            x: -0.5,
            y: 64.0,
            z: 16.0
        }
    );
    for i in [2, 10, 18, 26, 30] {
        let mut bad = frame.clone();
        bad[i..i + 2].copy_from_slice(&[0x7f, 0xff]);
        assert!(read(&mut &bad[..]).await.is_err());
    }
}

#[tokio::test]
async fn batches_have_their_actual_length_and_reject_bad_packets_before_writing() {
    let mut bytes = vec![];
    for chunks in [vec![], vec![vec![0x27]; 5], vec![vec![0x27], vec![0x28]]] {
        assert!(batch(&mut bytes, &chunks).await.is_err());
        assert!(bytes.is_empty());
    }
    batch(&mut bytes, &[vec![0x27, 0], vec![0x27, 1]])
        .await
        .unwrap();
    assert_eq!(bytes, [1, 0x0d, 2, 0x27, 0, 2, 0x27, 1, 2, 0x0c, 2]);
}
