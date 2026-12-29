use std::io::{self, ErrorKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}

pub fn put_varint(out: &mut Vec<u8>, value: i32) {
    let mut bits = value as u32;
    while bits >= 128 {
        out.push(bits as u8 | 0x80);
        bits >>= 7;
    }
    out.push(bits as u8);
}

// Packet lengths are limited to three bytes. Other VarInts use up to five.
async fn read_varint<R: AsyncRead + Unpin>(src: &mut R, bytes: u32) -> io::Result<i32> {
    let mut value = 0u32;
    for i in 0..bytes {
        let byte = src.read_u8().await?;
        if i == 4 && byte > 0x0f {
            return Err(invalid("VarInt overflow"));
        }
        value |= u32::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    Err(invalid("overlong VarInt"))
}

pub async fn varint(src: &mut &[u8]) -> io::Result<i32> {
    read_varint(src, 5).await
}

pub async fn frame<R: AsyncRead + Unpin>(src: &mut R, limit: usize) -> io::Result<Vec<u8>> {
    let len = read_varint(src, 3).await? as usize;
    if len == 0 || len > limit {
        return Err(invalid("invalid packet size"));
    }
    let mut data = vec![0; len];
    src.read_exact(&mut data).await?;
    Ok(data)
}

pub fn append_frame(out: &mut Vec<u8>, packet: &[u8]) -> io::Result<()> {
    if packet.is_empty() || packet.len() > 0x1f_ffff {
        return Err(invalid("invalid packet size"));
    }
    out.reserve(packet.len() + 3);
    put_varint(out, packet.len() as i32);
    out.extend_from_slice(packet);
    Ok(())
}

pub async fn send<W: AsyncWrite + Unpin>(dst: &mut W, packet: &[u8]) -> io::Result<()> {
    let mut out = Vec::new();
    append_frame(&mut out, packet)?;
    dst.write_all(&out).await?;
    dst.flush().await
}

/// Configuration and Play carry the same anonymous NBT text component.
#[cfg(feature = "server")]
pub async fn disconnect_nbt<W: AsyncWrite + Unpin>(
    dst: &mut W,
    packet_id: u8,
    reason: &str,
) -> io::Result<()> {
    let text = simd_cesu8::mutf8::encode(reason);
    let len = u16::try_from(text.len()).map_err(|_| invalid("NBT text too long"))?;
    let mut packet = vec![packet_id, 10, 8, 0, 4]; // unnamed compound, TAG_String
    packet.extend_from_slice(b"text");
    packet.extend_from_slice(&len.to_be_bytes());
    packet.extend_from_slice(&text);
    packet.push(0); // TAG_End
    send(dst, &packet).await
}

pub fn put_string(out: &mut Vec<u8>, text: &str, max_units: usize) -> io::Result<()> {
    if text.encode_utf16().count() > max_units {
        return Err(invalid("string too long"));
    }
    put_varint(out, text.len() as i32);
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

pub async fn string<'a>(src: &mut &'a [u8], max_units: usize) -> io::Result<&'a str> {
    let len = varint(src).await? as usize;
    if len > 3 * max_units || len > src.len() {
        return Err(invalid("invalid string size"));
    }
    let (data, rest) = src.split_at(len);
    let text = std::str::from_utf8(data).map_err(|_| invalid("invalid UTF-8"))?;
    if text.encode_utf16().count() > max_units {
        return Err(invalid("string too long"));
    }
    *src = rest;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn signed_varints_match_wire_examples() {
        let cases: &[(i32, &[u8])] = &[
            (0, &[0]),
            (127, &[127]),
            (128, &[128, 1]),
            (767, &[255, 5]),
            (-1, &[255, 255, 255, 255, 15]),
            (i32::MIN, &[128, 128, 128, 128, 8]),
        ];
        for &(value, mut expected) in cases {
            let mut out = vec![];
            put_varint(&mut out, value);
            assert_eq!(out, expected);
            assert_eq!(varint(&mut expected).await.unwrap(), value);
            assert!(expected.is_empty());
        }
        assert!(varint(&mut &[255, 255, 255, 255, 16][..]).await.is_err());
    }

    #[tokio::test]
    async fn rejects_invalid_lengths_before_reading_the_body() {
        for mut bytes in [&[0][..], &[10], &[128, 128, 128, 0]] {
            assert_eq!(
                frame(&mut bytes, 9).await.unwrap_err().kind(),
                ErrorKind::InvalidData
            );
        }
        assert_eq!(
            frame(&mut &[2, 0][..], 9).await.unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }

    #[tokio::test]
    async fn string_limits_count_utf16_units_not_bytes() {
        let mut bytes = vec![];
        put_string(&mut bytes, "🦀", 2).unwrap();
        assert_eq!(string(&mut &bytes[..], 2).await.unwrap(), "🦀");
        assert!(put_string(&mut vec![], "🦀", 1).is_err());
        assert!(string(&mut &[1, 0xff][..], 1).await.is_err());
        assert!(string(&mut &[2, b'x', b'y'][..], 1).await.is_err());
    }
}
