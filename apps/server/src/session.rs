//! A single player in the fixed spawn window. Only Play acknowledgements can
//! advance the corresponding timer, never unrelated traffic.
use crate::{
    auth::Profile,
    registry::Registries,
    world::{ChunkPos, DIAMETER, SPAWN_Y},
};
use minerust_protocol::play::{self, Input};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
    time::{Instant, MissedTickBehavior, interval, timeout},
};

const TICK: Duration = Duration::from_millis(50);
const WRITE_LIMIT: Duration = Duration::from_secs(5);
const TELEPORT_LIMIT: Duration = Duration::from_secs(10);
const BATCH_LIMIT: Duration = Duration::from_secs(20);
const SPAWN_LIMIT: Duration = Duration::from_secs(30);
const PING_INTERVAL: Duration = Duration::from_secs(10);
const PING_LIMIT: Duration = Duration::from_secs(20);

struct Presence<'a>(&'a AtomicBool);

impl Drop for Presence<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub async fn run<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    profile: &Profile,
    registries: &Registries,
    view: u8,
    present: &AtomicBool,
) -> io::Result<()> {
    let _presence = Presence(present);
    let spawn = play::Spawn {
        uuid: profile.id.as_u128(),
        name: &profile.name,
        properties: &profile.properties,
        dimension_type: registries.flat().dimension.0,
        view,
        border: DIAMETER,
        y: SPAWN_Y,
    };
    timeout(WRITE_LIMIT, spawn.join(stream, 1)).await??;
    // Keep a single continuous reader. Cancelling read_exact on every tick
    // would lose partially received encrypted frames.
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (tx, rx) = mpsc::channel(128);
    let receive = async {
        loop {
            let input = play::read(&mut reader).await?;
            tx.try_send(input)
                .map_err(|_| invalid("play input queue full"))?;
        }
    };
    tokio::select! {
        result = receive => result,
        result = serve(&mut writer, rx, registries, view, present) => result,
    }
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

struct State {
    start: Instant,
    teleport_id: i32,
    teleport_sent: Option<Instant>,
    batch_sent: Option<Instant>,
    received: usize,
    batch_size: usize,
    ping: Option<(i64, Instant)>,
    next_ping: Instant,
    ping_id: i64,
    ready: bool,
}

impl State {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            teleport_id: 1,
            teleport_sent: Some(now),
            batch_sent: None,
            received: 0,
            batch_size: 4,
            ping: None,
            next_ping: now + PING_INTERVAL,
            ping_id: 0,
            ready: false,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        (!self.ready && now >= self.start + SPAWN_LIMIT)
            || self
                .teleport_sent
                .is_some_and(|t| now >= t + TELEPORT_LIMIT)
            || self.batch_sent.is_some_and(|t| now >= t + BATCH_LIMIT)
            || self.ping.is_some_and(|(_, t)| now >= t + PING_LIMIT)
    }

    fn apply(&mut self, input: Input, view: u8) -> io::Result<bool> {
        match input {
            Input::Teleport(id) => {
                if self.teleport_sent.is_none() || id != self.teleport_id {
                    return Err(invalid("unexpected teleport acknowledgement"));
                }
                self.teleport_sent = None;
            }
            Input::Batch(rate) => {
                if self.batch_sent.take().is_none() {
                    return Err(invalid("unexpected batch acknowledgement"));
                }
                self.received += 1;
                self.batch_size = rate.ceil().clamp(1.0, 4.0) as usize;
            }
            Input::KeepAlive(id) => {
                if self.ping.map(|p| p.0) != Some(id) {
                    return Err(invalid("unexpected keep alive id"));
                }
                self.ping = None;
                if self.ping_id == 1 {
                    println!("Play · Получен ответ Keep Alive");
                }
            }
            Input::Position { x, y, z } if self.ready && self.teleport_sent.is_none() => {
                // Until moving chunk windows arrive, never walk into missing terrain.
                let limit = f64::from(view) * 16.0 - 1.0;
                let floor = f64::from(SPAWN_Y);
                return Ok(x.abs() > limit
                    || z.abs() > limit
                    || !(floor..=floor + 2.0).contains(&y));
            }
            Input::Position { .. } | Input::Other => {}
        }
        Ok(false)
    }
}

async fn serve<W: AsyncWrite + Unpin>(
    dst: &mut W,
    mut rx: mpsc::Receiver<Input>,
    registries: &Registries,
    view: u8,
    present: &AtomicBool,
) -> io::Result<()> {
    let mut positions = ChunkPos::spawn_window(view).peekable();
    let mut state = State::new(Instant::now());
    let mut clock = interval(TICK);
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        clock.tick().await;
        let now = Instant::now();
        if state.expired(now) {
            return timeout(
                WRITE_LIMIT,
                play::disconnect(dst, "MineRust · Истекло время ожидания ответа клиента"),
            )
            .await?;
        }
        for _ in 0..32 {
            let Ok(input) = rx.try_recv() else { break };
            if state.apply(input, view)? {
                state.teleport_id += 1;
                timeout(WRITE_LIMIT, play::to_spawn(dst, SPAWN_Y, state.teleport_id)).await??;
                state.teleport_sent = Some(Instant::now());
            }
        }
        if !state.ready && state.teleport_sent.is_none() && state.received > 0 {
            state.ready = true;
            present.store(true, Ordering::Relaxed);
            println!("Play · Клиент подтвердил позицию и первую порцию чанков");
        }
        if state.ping.is_none() && now >= state.next_ping {
            state.ping_id += 1;
            timeout(WRITE_LIMIT, play::keep_alive(dst, state.ping_id)).await??;
            state.ping = Some((state.ping_id, Instant::now()));
            state.next_ping = now + PING_INTERVAL;
        }
        if state.batch_sent.is_none() && positions.peek().is_some() {
            let chunks = positions
                .by_ref()
                .take(state.batch_size)
                .map(|p| p.packet(registries))
                .collect::<io::Result<Vec<_>>>()?;
            timeout(WRITE_LIMIT, play::batch(dst, &chunks)).await??;
            state.batch_sent = Some(Instant::now());
        }
    }
}
