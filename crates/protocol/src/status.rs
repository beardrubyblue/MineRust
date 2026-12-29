//! Modern Server List Ping. Login and Play are separate protocol states.

use crate::handshake::{self, Intent};
use crate::wire::{frame, invalid, put_string, send, string, varint};
use crate::{GAME_VERSION, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};
use std::io;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};

const JSON_LIMIT: usize = 32_767;

#[derive(Debug, Deserialize, Serialize)]
pub struct Version {
    pub name: String,
    pub protocol: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Players {
    pub max: u32,
    pub online: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Status {
    pub version: Version,
    pub players: Option<Players>,
    pub description: serde_json::Value,
}

impl Status {
    pub fn new(motd: &str, players: Players) -> Self {
        Self {
            version: Version {
                name: GAME_VERSION.into(),
                protocol: PROTOCOL_VERSION,
            },
            players: Some(players),
            description: serde_json::json!({ "text": motd }),
        }
    }
}

/// Respond in Status state, after the caller has consumed the handshake.
pub async fn respond<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    status: &Status,
) -> io::Result<()> {
    let request = frame(stream, 9).await?;
    if request == [0] {
        let mut response = vec![0];
        put_string(&mut response, &serde_json::to_string(status)?, JSON_LIMIT)?;
        send(stream, &response).await?;
        // A client interested only in the JSON can close without sending a ping.
        match frame(stream, 9).await {
            Ok(ping) => pong(stream, &ping).await,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
            Err(e) => Err(e),
        }
    } else {
        pong(stream, &request).await
    }
}

async fn pong<S: AsyncWrite + Unpin>(stream: &mut S, ping: &[u8]) -> io::Result<()> {
    if ping.len() != 9 || ping[0] != 1 {
        return Err(invalid("expected ping"));
    }
    send(stream, ping).await
}

pub async fn query<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    host: &str,
    port: u16,
) -> io::Result<(Status, Duration)> {
    handshake::write(stream, host, port, Intent::Status).await?;
    send(stream, &[0]).await?;

    let packet = frame(stream, 1 + 3 + JSON_LIMIT * 3).await?;
    let mut fields = packet.as_slice();
    if varint(&mut fields).await? != 0 {
        return Err(invalid("expected status response"));
    }
    let json = string(&mut fields, JSON_LIMIT).await?;
    if !fields.is_empty() {
        return Err(invalid("unexpected trailing data"));
    }
    let status = serde_json::from_str(json)?;

    // Only one ping is outstanding per connection.
    let ping = [1, b'M', b'i', b'n', b'e', b'R', b'u', b's', b't'];
    let start = Instant::now();
    send(stream, &ping).await?;
    if frame(stream, 9).await? != ping {
        return Err(invalid("pong payload mismatch"));
    }
    Ok((status, start.elapsed()))
}
