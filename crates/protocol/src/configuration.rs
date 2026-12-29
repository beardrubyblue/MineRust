//! Configuration begins only after Login Acknowledged in protocol 767.
use crate::wire::{invalid, send};
use std::io;
use tokio::io::AsyncWrite;

/// Configuration uses an anonymous NBT text component instead of Login's JSON.
pub async fn disconnect<W: AsyncWrite + Unpin>(dst: &mut W, reason: &str) -> io::Result<()> {
    let text = simd_cesu8::mutf8::encode(reason);
    let len = u16::try_from(text.len()).map_err(|_| invalid("NBT text too long"))?;
    let mut packet = vec![2, 10, 8, 0, 4]; // Disconnect, unnamed compound, TAG_String.
    packet.extend_from_slice(b"text");
    packet.extend_from_slice(&len.to_be_bytes());
    packet.extend_from_slice(&text);
    packet.push(0); // TAG_End
    send(dst, &packet).await
}
