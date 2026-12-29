//! Java Edition online-mode. OpenSSL owns the key, RSA operations and both stream ciphers.
use minerust_protocol::login::{self, EncryptionResponse};
use num_bigint::BigInt;
use openssl::{
    encrypt::Decrypter,
    hash::{Hasher, MessageDigest},
    memcmp,
    pkey::{PKey, Private},
    rand::rand_bytes,
    rsa::{Padding, Rsa},
    symm::{Cipher, Crypter, Mode},
};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use zeroize::Zeroizing;

const SECRET_LEN: usize = 16;

pub struct Keys {
    private: PKey<Private>,
    public_der: Vec<u8>,
}

impl Keys {
    pub fn generate() -> io::Result<Self> {
        let private = PKey::from_rsa(Rsa::generate(2048)?)?;
        let public_der = private.public_key_to_der()?;
        Ok(Self {
            private,
            public_der,
        })
    }

    pub async fn negotiate<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        socket: S,
    ) -> io::Result<(Encrypted<S>, String)> {
        let mut socket = socket;
        let mut token = [0; login::TOKEN_LEN];
        rand_bytes(&mut token)?;
        login::request_encryption(&mut socket, &self.public_der, &token).await?;
        let reply = login::read_encryption_response(&mut socket, self.private.size()).await?;
        let private = self.private.clone();
        let secret = tokio::task::spawn_blocking(move || decrypt(&private, reply, &token))
            .await
            .map_err(|_| bad_response())??;
        let id = session_id(&secret[..], &self.public_der)?;
        Ok((Encrypted::new(socket, &secret)?, id))
    }
}

fn bad_response() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid encryption response")
}

fn decrypt(
    private: &PKey<Private>,
    reply: EncryptionResponse,
    token: &[u8; login::TOKEN_LEN],
) -> io::Result<Zeroizing<[u8; SECRET_LEN]>> {
    let mut rsa = Decrypter::new(private)?;
    rsa.set_rsa_padding(Padding::PKCS1)?;
    let mut key = Zeroizing::new(vec![0; private.size()]);
    let mut check = Zeroizing::new(vec![0; private.size()]);
    let key_size = rsa.decrypt(&reply.secret, &mut key);
    let check_size = rsa.decrypt(&reply.token, &mut check);
    if key_size.ok() != Some(SECRET_LEN)
        || check_size.ok() != Some(login::TOKEN_LEN)
        || !memcmp::eq(&check[..login::TOKEN_LEN], token)
    {
        return Err(bad_response());
    }
    let mut result = Zeroizing::new([0; SECRET_LEN]);
    result.copy_from_slice(&key[..SECRET_LEN]);
    Ok(result)
}

// The server ID in Encryption Request is empty. Java formats the digest as a signed BigInteger.
fn session_id(secret: &[u8], public_der: &[u8]) -> io::Result<String> {
    let mut hash = Hasher::new(MessageDigest::sha1())?;
    hash.update(secret)?;
    hash.update(public_der)?;
    Ok(BigInt::from_signed_bytes_be(&hash.finish()?).to_str_radix(16))
}

const CHUNK: usize = 4096;

/// Encryption starts at the next frame length, and never resets between packets.
pub struct Encrypted<S> {
    socket: S,
    rx: Crypter,
    tx: Crypter,
    pending: Vec<u8>,
    sent: usize,
}

impl<S> Encrypted<S> {
    pub(super) fn new(socket: S, secret: &[u8; SECRET_LEN]) -> io::Result<Self> {
        let cipher = Cipher::aes_128_cfb8();
        let make = |mode| Crypter::new(cipher, mode, secret, Some(secret));
        Ok(Self {
            socket,
            rx: make(Mode::Decrypt)?,
            tx: make(Mode::Encrypt)?,
            pending: Vec::new(),
            sent: 0,
        })
    }
}

fn transform(cipher: &mut Crypter, input: &[u8], output: &mut [u8]) -> io::Result<()> {
    // CFB8 is a stream cipher with one output byte for every input byte.
    if cipher.update(input, output)? != input.len() {
        return Err(io::Error::other("unexpected cipher output length"));
    }
    Ok(())
}

impl<S: AsyncRead + Unpin> AsyncRead for Encrypted<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        dst: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let mut bytes = [0; CHUNK];
        let mut chunk = ReadBuf::new(&mut bytes[..dst.remaining().min(CHUNK)]);
        ready!(Pin::new(&mut this.socket).poll_read(cx, &mut chunk))?;
        let n = chunk.filled().len();
        if n != 0 {
            transform(&mut this.rx, chunk.filled(), dst.initialize_unfilled_to(n))?;
            dst.advance(n);
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> Encrypted<S> {
    fn drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.sent < self.pending.len() {
            let n = ready!(Pin::new(&mut self.socket).poll_write(cx, &self.pending[self.sent..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.sent += n;
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Encrypted<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        src: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        // Keep the ciphertext on short writes. Encrypting the same bytes twice would
        // advance the cipher state twice when the underlying socket returns Pending.
        ready!(this.drain(cx))?;
        let n = src.len().min(CHUNK);
        if n != 0 {
            this.pending.resize(n, 0);
            transform(&mut this.tx, &src[..n], &mut this.pending)?;
            this.sent = 0;
        }
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.socket).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.socket).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    #[test]
    fn java_digest_format_keeps_sign_and_omits_leading_zeroes() {
        for (text, expected) in [
            ("Notch", "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"),
            ("jeb_", "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"),
            ("simon", "88e16a1019277b15d58faf0541e11910eb756f6"),
        ] {
            let (a, b) = text.as_bytes().split_at(2);
            assert_eq!(session_id(a, b).unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn encrypted_stream_survives_partial_writes_and_multiple_frames() {
        let (left, right) = duplex(3);
        let mut tx = Encrypted::new(left, &[3; 16]).unwrap();
        let mut rx = Encrypted::new(right, &[3; 16]).unwrap();
        let body = vec![0x88; CHUNK + 93];
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                async {
                    tx.write_all(b"first").await.unwrap();
                    tx.flush().await.unwrap();
                    tx.write_all(&body).await.unwrap();
                    tx.shutdown().await.unwrap();
                },
                async {
                    let mut out = vec![];
                    rx.read_to_end(&mut out).await.unwrap();
                    assert_eq!(&out[..5], b"first");
                    assert_eq!(&out[5..], body);
                },
            );
        })
        .await
        .unwrap();
    }
}
