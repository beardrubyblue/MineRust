//! Run the real Play loop against a bounded transport with a virtual clock.
use super::{ID, frame};
use crate::{auth::Profile, registry::Registries, session};
use std::{
    collections::HashSet,
    io::{ErrorKind, Result},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    time::{Instant, sleep, timeout},
};

const TELEPORT: &[u8] = &[2, 0, 1];
const BATCH: &[u8] = &[5, 8, 0x40, 0x80, 0, 0]; // 4 chunks/tick

async fn simulate(test: impl AsyncFnOnce(&mut DuplexStream, &AtomicBool)) -> Result<()> {
    let (mut server, mut client) = duplex(4096);
    let registries = Registries::load().unwrap();
    let present = AtomicBool::new(false);
    let profile = Profile {
        id: ID,
        name: "Test_1".into(),
        properties: vec![],
    };
    let (result, ()) = tokio::join!(
        session::run(&mut server, &profile, &registries, 2, &present),
        async {
            while frame(&mut client).await[0] != 0x40 {}
            test(&mut client, &present).await;
            drop(client);
        }
    );
    assert!(!present.load(Ordering::Relaxed));
    result
}

async fn chunks(client: &mut DuplexStream, count: u8, seen: &mut HashSet<(i32, i32)>) {
    assert_eq!(frame(client).await, [0x0d]);
    for _ in 0..count {
        let packet = frame(client).await;
        assert_eq!(packet[0], 0x27);
        let x = i32::from_be_bytes(packet[1..5].try_into().unwrap());
        let z = i32::from_be_bytes(packet[5..9].try_into().unwrap());
        assert!(x.abs() <= 2 && z.abs() <= 2 && seen.insert((x, z)));
    }
    assert_eq!(frame(client).await, [0x0c, count]);
}

#[tokio::test(start_paused = true)]
async fn completes_one_window_then_keeps_the_session_alive_with_no_more_chunks() {
    let result = simulate(async |client, present| {
        let mut seen = HashSet::new();
        client.write_all(TELEPORT).await.unwrap();
        // Lower the rate for one batch, then raise it above the server cap.
        for (i, count) in [4, 2, 4, 4, 4, 4, 3].into_iter().enumerate() {
            chunks(client, count, &mut seen).await;
            let rate = if i == 0 { 1.5f32 } else { 64.0 };
            client.write_all(&[5, 8]).await.unwrap();
            sleep(Duration::from_millis(75)).await;
            client.write_all(&rate.to_be_bytes()).await.unwrap();
        }
        assert_eq!(seen.len(), 25);
        sleep(Duration::from_secs(8)).await;
        for id in 1i64..=4 {
            let mut ping = frame(client).await;
            assert_eq!(ping[0], 0x26);
            assert_eq!(&ping[1..], &id.to_be_bytes());
            assert!(present.load(Ordering::Relaxed));
            ping[0] = 0x18;
            client.write_all(&[9]).await.unwrap();
            client.write_all(&ping).await.unwrap();
            sleep(Duration::from_secs(9)).await;
        }
    })
    .await;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::UnexpectedEof);
}

#[tokio::test(start_paused = true)]
async fn missing_batch_ack_expires_despite_a_valid_keep_alive() {
    simulate(async |client, present| {
        let mut seen = HashSet::new();
        chunks(client, 4, &mut seen).await;
        client.write_all(TELEPORT).await.unwrap();
        client.write_all(BATCH).await.unwrap();
        chunks(client, 4, &mut seen).await;
        assert!(present.load(Ordering::Relaxed));
        sleep(Duration::from_secs(9)).await;
        assert_eq!(frame(client).await[0], 0x26);
        client
            .write_all(&[9, 0x18, 0, 0, 0, 0, 0, 0, 0, 1])
            .await
            .unwrap();
        sleep(Duration::from_secs(9)).await;
        let mut packet = frame(client).await;
        if packet[0] == 0x26 {
            packet = frame(client).await;
        }
        assert_eq!(packet[0], 0x1d);
        assert!(String::from_utf8_lossy(&packet).contains("Истекло время"));
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn mismatched_teleport_or_unsolicited_keep_alive_closes_the_session() {
    for bad in [&[2, 0, 2][..], &[9, 0x18, 0, 0, 0, 0, 0, 0, 0, 1]] {
        let result = simulate(async |client, _| {
            chunks(client, 4, &mut HashSet::new()).await;
            client.write_all(bad).await.unwrap();
            sleep(Duration::from_millis(100)).await;
        })
        .await;
        assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidData);
    }
}

#[tokio::test(start_paused = true)]
async fn leaving_the_fixed_window_triggers_one_correction_and_an_ack_deadline() {
    simulate(async |client, present| {
        let mut seen = HashSet::new();
        chunks(client, 4, &mut seen).await;
        client.write_all(TELEPORT).await.unwrap();
        client.write_all(BATCH).await.unwrap();
        chunks(client, 4, &mut seen).await;
        assert!(present.load(Ordering::Relaxed));
        for x in [31.0f64, -31.0, -31.1, -32.0] {
            let mut frame = vec![26, 0x1a];
            for value in [x, 64.0, 0.5] {
                frame.extend_from_slice(&value.to_be_bytes());
            }
            frame.push(1);
            client.write_all(&frame).await.unwrap();
            if x.abs() == 31.0 {
                assert!(
                    timeout(Duration::from_millis(100), client.read_u8())
                        .await
                        .is_err()
                );
            }
        }
        let correction = frame(client).await;
        assert_eq!(correction[0], 0x40);
        assert_eq!(correction.last(), Some(&2));
        sleep(Duration::from_secs(9)).await;
        assert_eq!(frame(client).await[0], 0x26);
        assert_eq!(frame(client).await[0], 0x1d);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn unresponsive_reader_cannot_hold_the_slot_indefinitely() {
    let start = Instant::now();
    let result = simulate(async |_, present| {
        sleep(Duration::from_secs(6)).await;
        assert!(!present.load(Ordering::Relaxed));
    })
    .await;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::TimedOut);
    assert_eq!(start.elapsed(), Duration::from_secs(6));
}
