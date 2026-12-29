//! Login packets for protocol 767, before compression is enabled.

use crate::wire::{frame, invalid, put_string, put_varint, send, string, varint};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};

const NAME_LIMIT: usize = 16;
// Packet ID and string length (two VarInts), UTF-8 bytes and the mandatory UUID.
const START_LIMIT: usize = 5 + 5 + 3 * NAME_LIMIT + 16;
const MAX_RSA_BYTES: usize = 512;
const MAX_PROPERTY_UNITS: usize = 32_767;

pub const TOKEN_LEN: usize = 4;

/// Both fields are unverified claims until the session server confirms the profile.
pub struct LoginStart {
    pub username: String,
    pub uuid: u128,
}

pub async fn read_start<R: AsyncRead + Unpin>(src: &mut R) -> io::Result<LoginStart> {
    let packet = frame(src, START_LIMIT).await?;
    let mut fields = packet.as_slice();
    if varint(&mut fields).await? != 0 {
        return Err(invalid("expected login start"));
    }
    let username = string(&mut fields, NAME_LIMIT).await?;
    if username.is_empty() || !username.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(invalid("invalid player name"));
    }
    let uuid = fields.read_u128().await?;
    if !fields.is_empty() {
        return Err(invalid("unexpected trailing login start data"));
    }
    Ok(LoginStart {
        username: username.to_owned(),
        uuid,
    })
}

pub async fn request_encryption<W: AsyncWrite + Unpin>(
    dst: &mut W,
    public_key_der: &[u8],
    token: &[u8; TOKEN_LEN],
) -> io::Result<()> {
    if public_key_der.is_empty() || public_key_der.len() > 1024 {
        return Err(invalid("invalid public key length"));
    }
    let mut packet = vec![1, 0]; // Encryption Request, empty server ID.
    put_varint(&mut packet, public_key_der.len() as i32);
    packet.extend_from_slice(public_key_der);
    put_varint(&mut packet, TOKEN_LEN as i32);
    packet.extend_from_slice(token);
    packet.push(1); // The client must join the session with Mojang.
    send(dst, &packet).await
}

pub struct EncryptionResponse {
    pub secret: Vec<u8>,
    pub token: Vec<u8>,
}

async fn encrypted_field(src: &mut &[u8], size: usize) -> io::Result<Vec<u8>> {
    if varint(src).await? != size as i32 || src.len() < size {
        return Err(invalid("invalid encrypted field length"));
    }
    let (field, rest) = src.split_at(size);
    *src = rest;
    Ok(field.to_vec())
}

pub async fn read_encryption_response<R: AsyncRead + Unpin>(
    src: &mut R,
    rsa_bytes: usize,
) -> io::Result<EncryptionResponse> {
    if !(1..=MAX_RSA_BYTES).contains(&rsa_bytes) {
        return Err(invalid("unsupported RSA key size"));
    }
    // Read exactly one plaintext frame. The very next byte may already be encrypted.
    let packet = frame(src, 15 + 2 * rsa_bytes).await?;
    let mut fields = packet.as_slice();
    if varint(&mut fields).await? != 1 {
        return Err(invalid("expected encryption response"));
    }
    let secret = encrypted_field(&mut fields, rsa_bytes).await?;
    let token = encrypted_field(&mut fields, rsa_bytes).await?;
    if !fields.is_empty() {
        return Err(invalid("trailing encryption response data"));
    }
    Ok(EncryptionResponse { secret, token })
}

#[derive(serde::Deserialize)]
pub struct Property {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

pub async fn success<W: AsyncWrite + Unpin>(
    dst: &mut W,
    uuid: u128,
    username: &str,
    properties: &[Property],
) -> io::Result<()> {
    let mut packet = vec![2];
    put_profile(&mut packet, uuid, username, properties)?;
    packet.push(1); // strict error handling in 767
    send(dst, &packet).await
}

pub(crate) fn put_profile(
    packet: &mut Vec<u8>,
    uuid: u128,
    username: &str,
    properties: &[Property],
) -> io::Result<()> {
    if properties.len() > 16 {
        return Err(invalid("too many profile properties"));
    }
    packet.extend_from_slice(&uuid.to_be_bytes());
    put_string(packet, username, NAME_LIMIT)?;
    put_varint(packet, properties.len() as i32);
    for property in properties {
        put_string(packet, &property.name, MAX_PROPERTY_UNITS)?;
        put_string(packet, &property.value, MAX_PROPERTY_UNITS)?;
        packet.push(u8::from(property.signature.is_some()));
        if let Some(signature) = &property.signature {
            put_string(packet, signature, MAX_PROPERTY_UNITS)?;
        }
    }
    Ok(())
}

pub async fn read_acknowledged<R: AsyncRead + Unpin>(src: &mut R) -> io::Result<()> {
    let packet = frame(src, 5).await?;
    let mut fields = packet.as_slice();
    if varint(&mut fields).await? != 3 || !fields.is_empty() {
        return Err(invalid("expected login acknowledged"));
    }
    Ok(())
}

/// The Login disconnect reason is a JSON string, even when Play uses network NBT.
pub async fn disconnect<W: AsyncWrite + Unpin>(dst: &mut W, reason: &str) -> io::Result<()> {
    let mut packet = vec![0];
    let component = serde_json::json!({ "text": reason });
    put_string(&mut packet, &component.to_string(), 32_767)?;
    send(dst, &packet).await
}
