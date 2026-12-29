//! Play packets for Java 1.21.1, after Acknowledge Finish Configuration.
use crate::{
    login::{Property, put_profile},
    wire::{append_frame, disconnect_nbt, frame, invalid, put_string, put_varint, send, varint},
};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const ADVENTURE: u8 = 2;
const OVERWORLD: &str = "minecraft:overworld";

pub struct Spawn<'a> {
    pub uuid: u128,
    pub name: &'a str,
    pub properties: &'a [Property],
    pub dimension_type: u16,
    pub view: u8,
    pub border: u16,
    pub y: i32,
}

impl Spawn<'_> {
    /// Ordered, uncompressed protocol 767 frames up to the initial teleport.
    pub async fn join<W: AsyncWrite + Unpin>(
        &self,
        dst: &mut W,
        teleport_id: i32,
    ) -> io::Result<()> {
        if !(2..=4).contains(&self.view) || !(0..=319).contains(&self.y) {
            return Err(invalid("invalid spawn settings"));
        }
        let mut frames = Vec::new();
        let mut login = vec![0x2b];
        login.extend_from_slice(&1i32.to_be_bytes()); // entity ID
        login.extend_from_slice(&[0, 1]); // normal difficulty rules, one world
        put_string(&mut login, OVERWORLD, 128)?;
        login.extend_from_slice(&[1, self.view, self.view, 0, 1, 0]);
        put_varint(&mut login, i32::from(self.dimension_type));
        put_string(&mut login, OVERWORLD, 128)?;
        login.extend_from_slice(&0i64.to_be_bytes()); // hashed seed
        // mode, previous mode, debug, flat, last death, portal cooldown, secure chat
        login.extend_from_slice(&[ADVENTURE, 0xff, 0, 1, 0, 0, 0]);
        append_frame(&mut frames, &login)?;

        // Add this player, set game mode, list them and set latency.
        let mut player = vec![0x3e, 0x1d, 1];
        put_profile(&mut player, self.uuid, self.name, self.properties)?;
        player.extend_from_slice(&[ADVENTURE, 1, 0]);
        append_frame(&mut frames, &player)?;
        let mut abilities = vec![0x38, 0];
        abilities.extend_from_slice(&0.05f32.to_be_bytes());
        abilities.extend_from_slice(&0.1f32.to_be_bytes());
        append_frame(&mut frames, &abilities)?;
        let mut health = vec![0x5d];
        health.extend_from_slice(&20f32.to_be_bytes());
        health.push(20);
        health.extend_from_slice(&5f32.to_be_bytes());
        append_frame(&mut frames, &health)?;
        let mut time = vec![0x64];
        time.extend_from_slice(&0i64.to_be_bytes());
        time.extend_from_slice(&(-6000i64).to_be_bytes()); // fixed noon
        append_frame(&mut frames, &time)?;

        let mut border = vec![0x25];
        let diameter = f64::from(self.border);
        for value in [0.0, 0.0, diameter, diameter] {
            border.extend_from_slice(&value.to_be_bytes());
        }
        border.push(0); // transition duration (VarLong)
        put_varint(&mut border, 29_999_984);
        border.extend_from_slice(&[5, 15]);
        append_frame(&mut frames, &border)?;
        let mut spawn = vec![0x56];
        spawn.extend_from_slice(&i64::from(self.y).to_be_bytes()); // packed (0, y, 0)
        spawn.extend_from_slice(&0f32.to_be_bytes());
        append_frame(&mut frames, &spawn)?;
        append_frame(&mut frames, &[0x55, self.view])?;
        append_frame(&mut frames, &[0x54, 0, 0])?; // chunk cache center
        append_frame(&mut frames, &[0x22, 13, 0, 0, 0, 0])?; // level chunks load start
        dst.write_all(&frames).await?;
        to_spawn(dst, self.y, teleport_id).await
    }
}

pub async fn to_spawn<W: AsyncWrite + Unpin>(dst: &mut W, y: i32, id: i32) -> io::Result<()> {
    let mut packet = vec![0x40];
    for coord in [0.5, f64::from(y), 0.5] {
        packet.extend_from_slice(&coord.to_be_bytes());
    }
    packet.extend_from_slice(&0f32.to_be_bytes());
    packet.extend_from_slice(&14f32.to_be_bytes());
    packet.push(0); // absolute position and rotation
    put_varint(&mut packet, id);
    send(dst, &packet).await
}

pub async fn batch<W: AsyncWrite + Unpin>(dst: &mut W, chunks: &[Vec<u8>]) -> io::Result<()> {
    if !(1..=4).contains(&chunks.len()) || chunks.iter().any(|c| c.first() != Some(&0x27)) {
        return Err(invalid("invalid chunk batch"));
    }
    send(dst, &[0x0d]).await?;
    for chunk in chunks {
        send(dst, chunk).await?;
    }
    send(dst, &[0x0c, chunks.len() as u8]).await
}

pub async fn keep_alive<W: AsyncWrite + Unpin>(dst: &mut W, id: i64) -> io::Result<()> {
    let mut packet = vec![0x26];
    packet.extend_from_slice(&id.to_be_bytes());
    send(dst, &packet).await
}

#[derive(Debug, PartialEq)]
pub enum Input {
    Teleport(i32),
    Batch(f32),
    KeepAlive(i64),
    Position { x: f64, y: f64, z: f64 },
    Other,
}

pub async fn read<R: AsyncRead + Unpin>(src: &mut R) -> io::Result<Input> {
    let packet = frame(src, 34 * 1024).await?;
    let mut fields = packet.as_slice();
    let kind = varint(&mut fields).await?;
    if !(0..=0x39).contains(&kind) {
        return Err(invalid("unknown play packet"));
    }
    let input = match kind {
        0x00 => Input::Teleport(varint(&mut fields).await?),
        0x08 => {
            let rate = fields.read_f32().await?;
            if !rate.is_finite() || rate <= 0.0 {
                return Err(invalid("invalid batch rate"));
            }
            Input::Batch(rate)
        }
        0x18 => Input::KeepAlive(fields.read_i64().await?),
        0x1a..=0x1d => {
            let position = if kind == 0x1a || kind == 0x1b {
                let x = fields.read_f64().await?;
                let y = fields.read_f64().await?;
                let z = fields.read_f64().await?;
                if ![x, y, z].into_iter().all(f64::is_finite) {
                    return Err(invalid("invalid coordinates"));
                }
                Input::Position { x, y, z }
            } else {
                Input::Other
            };
            if kind == 0x1b || kind == 0x1c {
                let yaw = fields.read_f32().await?;
                let pitch = fields.read_f32().await?;
                if !yaw.is_finite() || !pitch.is_finite() {
                    return Err(invalid("invalid rotation"));
                }
            }
            if fields.read_u8().await? > 1 {
                return Err(invalid("invalid ground flag"));
            }
            position
        }
        // Chat session data, preferences, swing, slot changes, etc. have no
        // effect on this read-only platform. The frame limit still applies.
        _ => return Ok(Input::Other),
    };
    if !fields.is_empty() {
        return Err(invalid("trailing play data"));
    }
    Ok(input)
}

pub async fn disconnect<W: AsyncWrite + Unpin>(dst: &mut W, reason: &str) -> io::Result<()> {
    disconnect_nbt(dst, 0x1d, reason).await
}
