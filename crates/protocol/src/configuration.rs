//! Configuration packets for vanilla protocol 767.
use crate::{
    GAME_VERSION,
    wire::{
        append_frame, disconnect_nbt, frame, invalid, put_string, put_varint, send, string, varint,
    },
};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const CHANNEL_LIMIT: usize = 128;
const MAX_PAYLOAD: usize = 32_767;
const MAX_FRAME: usize = 10 + 3 * CHANNEL_LIMIT + MAX_PAYLOAD;
const CORE: [&str; 3] = ["minecraft", "core", GAME_VERSION];

#[derive(Debug, PartialEq, Eq)]
pub enum ClientPacket {
    Information { view_distance: u8 },
    PluginMessage,
    KnownPacks { core: bool },
    Finish,
}

async fn boolean(src: &mut &[u8]) -> io::Result<()> {
    match src.read_u8().await? {
        0 | 1 => Ok(()),
        _ => Err(invalid("invalid boolean")),
    }
}

async fn information(src: &mut &[u8]) -> io::Result<ClientPacket> {
    string(src, 16).await?; // locale
    let distance = src.read_i8().await?;
    if distance <= 0 || !(0..=2).contains(&varint(src).await?) {
        return Err(invalid("invalid client settings"));
    }
    boolean(src).await?; // chat colors
    src.read_u8().await?; // visible skin parts
    if !(0..=1).contains(&varint(src).await?) {
        return Err(invalid("invalid main hand"));
    }
    boolean(src).await?; // text filtering
    boolean(src).await?; // server listing
    Ok(ClientPacket::Information {
        view_distance: distance as u8,
    })
}

pub async fn read<R: AsyncRead + Unpin>(src: &mut R) -> io::Result<ClientPacket> {
    let packet = frame(src, MAX_FRAME).await?;
    let mut fields = packet.as_slice();
    let event = match varint(&mut fields).await? {
        0x00 => information(&mut fields).await?,
        0x02 => {
            let channel = string(&mut fields, CHANNEL_LIMIT).await?;
            if channel.is_empty() || fields.len() > MAX_PAYLOAD {
                return Err(invalid("invalid plugin message"));
            }
            if channel == "minecraft:brand" {
                string(&mut fields, 256).await?;
            } else {
                // Opaque payloads do not affect negotiation. Do not retain or log them.
                return Ok(ClientPacket::PluginMessage);
            }
            ClientPacket::PluginMessage
        }
        0x03 => ClientPacket::Finish,
        0x07 => {
            // We offer a single pack, so only an empty or one-element subset is possible.
            let core = match varint(&mut fields).await? {
                0 => false,
                1 => {
                    let mut matches = true;
                    for part in CORE {
                        matches &= string(&mut fields, 128).await? == part;
                    }
                    matches
                }
                _ => return Err(invalid("unexpected known pack count")),
            };
            ClientPacket::KnownPacks { core }
        }
        _ => return Err(invalid("unexpected configuration packet")),
    };
    if !fields.is_empty() {
        return Err(invalid("trailing configuration data"));
    }
    Ok(event)
}

pub async fn offer<W: AsyncWrite + Unpin>(dst: &mut W) -> io::Result<()> {
    let mut flags = vec![0x0c, 1];
    put_string(&mut flags, "minecraft:vanilla", 128)?;
    send(dst, &flags).await?;
    let mut known = vec![0x0e, 1];
    for part in CORE {
        put_string(&mut known, part, 128)?;
    }
    send(dst, &known).await
}

fn count(out: &mut Vec<u8>, len: usize) -> io::Result<()> {
    put_varint(out, len.try_into().map_err(|_| invalid("array too large"))?);
    Ok(())
}

/// Preframed plaintext shared by clients that confirmed the exact core pack.
/// Each connection encrypts it with its own continuous stream.
pub struct RegistryPackets(Vec<u8>);

impl RegistryPackets {
    pub fn encode<'a, Tags>(
        registries: impl Iterator<Item = (&'a str, &'a [String])>,
        groups: impl ExactSizeIterator<Item = (&'a str, Tags)>,
    ) -> io::Result<Self>
    where
        Tags: ExactSizeIterator<Item = (&'a str, &'a [u16])>,
    {
        let mut frames = Vec::new();
        let mut packet = Vec::new();
        for (registry, entries) in registries {
            packet.clear();
            packet.push(0x07);
            put_string(&mut packet, registry, 32767)?;
            count(&mut packet, entries.len())?;
            for key in entries {
                put_string(&mut packet, key, 32767)?;
                packet.push(0); // no inline NBT for entries from the confirmed core pack
            }
            append_frame(&mut frames, &packet)?;
        }
        packet.clear();
        packet.push(0x0d);
        count(&mut packet, groups.len())?;
        for (registry, tags) in groups {
            put_string(&mut packet, registry, 32767)?;
            count(&mut packet, tags.len())?;
            for (name, ids) in tags {
                put_string(&mut packet, name, 32767)?;
                count(&mut packet, ids.len())?;
                for id in ids {
                    put_varint(&mut packet, i32::from(*id));
                }
            }
        }
        append_frame(&mut frames, &packet)?;
        append_frame(&mut frames, &[0x03])?;
        Ok(Self(frames))
    }

    pub async fn send_and_finish<W: AsyncWrite + Unpin>(&self, dst: &mut W) -> io::Result<()> {
        dst.write_all(&self.0).await?;
        dst.flush().await
    }
}

pub async fn disconnect<W: AsyncWrite + Unpin>(dst: &mut W, reason: &str) -> io::Result<()> {
    disconnect_nbt(dst, 0x02, reason).await
}
