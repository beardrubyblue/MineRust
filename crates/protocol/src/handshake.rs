//! The first packet selects a protocol state. Only the server decides whether to admit it.

use crate::PROTOCOL_VERSION;
use crate::wire::{frame, invalid, put_string, put_varint, send, string, varint};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

const HOST_LIMIT: usize = 255;

#[derive(Debug, PartialEq, Eq)]
pub enum Intent {
    Status = 1,
    Login = 2,
    Transfer = 3,
}

pub struct Handshake {
    pub protocol_version: i32,
    pub intent: Intent,
}

pub async fn read<R: AsyncRead + Unpin>(src: &mut R) -> io::Result<Handshake> {
    let packet = frame(src, 1024).await?;
    let mut fields = packet.as_slice();
    if varint(&mut fields).await? != 0 {
        return Err(invalid("expected handshake"));
    }
    let protocol_version = varint(&mut fields).await?;
    // Validate the client's destination, but never use it for an outgoing connection.
    let _host = string(&mut fields, HOST_LIMIT).await?;
    let _port = fields.read_u16().await?;
    let intent = match varint(&mut fields).await? {
        1 => Intent::Status,
        2 => Intent::Login,
        3 => Intent::Transfer,
        _ => return Err(invalid("unknown handshake intent")),
    };
    if !fields.is_empty() {
        return Err(invalid("unexpected trailing handshake data"));
    }
    Ok(Handshake {
        protocol_version,
        intent,
    })
}

pub(crate) async fn write<W: AsyncWrite + Unpin>(
    dst: &mut W,
    host: &str,
    port: u16,
    intent: Intent,
) -> io::Result<()> {
    let mut packet = vec![0];
    put_varint(&mut packet, PROTOCOL_VERSION);
    put_string(&mut packet, host, HOST_LIMIT)?;
    packet.extend_from_slice(&port.to_be_bytes());
    put_varint(&mut packet, intent as i32);
    send(dst, &packet).await
}
