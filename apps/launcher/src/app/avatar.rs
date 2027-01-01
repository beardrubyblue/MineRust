use super::{App, Message};
use iced::{Task, widget::image::Handle};
use image::{DynamicImage, ImageDecoder, RgbaImage, codecs::png::PngDecoder, imageops};
use sha1::{Digest, Sha1};
use sha2::{Digest as _, Sha256};
use std::{
    io::Cursor,
    path::{Path, PathBuf},
    time::Duration,
};

const LIMIT: usize = 128 * 1024;

#[derive(Clone, Debug)]
pub(super) struct Head {
    pub texture: String,
    pub image: Handle,
}

impl App {
    pub(super) fn load_avatar(&mut self) -> Task<Message> {
        let skin = self.account.as_ref().and_then(|a| a.skin.as_ref());
        if self.avatar.as_ref().map(|head| &head.texture) == skin {
            return Task::none();
        }
        self.avatar = None;
        match skin {
            Some(id) => Task::perform(
                fetch(self.http.clone(), self.root.clone(), id.clone()),
                Message::Avatar,
            ),
            None => Task::none(),
        }
    }
}

// Java Edition keys its skin cache by SHA-1 of the texture ID as UTF-16LE.
fn cache_name(texture: &str) -> String {
    use std::fmt::Write;
    let key = texture
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let mut name = String::with_capacity(40);
    for byte in Sha1::digest(key) {
        write!(&mut name, "{byte:02x}").unwrap();
    }
    name
}

// Only reuse a file if its contents also match the active texture.
fn cached(root: &Path, texture: &str) -> Option<Vec<u8>> {
    let name = cache_name(texture);
    let dir = root.join("cache/assets/skins").join(&name[..2]);
    let bytes = crate::storage::read_limited(&dir, &name, LIMIT as u64).ok()??;
    (format!("{:x}", Sha256::digest(&bytes)) == texture).then_some(bytes)
}

// The texture request has no credentials, runs independently of the login job,
// and retains only the composited 8x8 face.
async fn fetch(http: reqwest::Client, root: PathBuf, texture: String) -> Option<Head> {
    let id = texture.clone();
    if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || cached(&root, &id)).await {
        return Head::from_png(texture, &bytes);
    }
    let mut response = http
        .get(format!("https://textures.minecraft.net/texture/{texture}"))
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > LIMIT {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Head::from_png(texture, &bytes)
}

impl Head {
    pub(super) fn from_png(texture: String, bytes: &[u8]) -> Option<Self> {
        let face = decode(bytes)?;
        Some(Self {
            texture,
            image: Handle::from_rgba(8, 8, face.into_raw()),
        })
    }
}

fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let png = PngDecoder::new(Cursor::new(bytes)).ok()?;
    if !matches!(png.dimensions(), (64, 32 | 64)) {
        return None;
    }
    let skin = DynamicImage::from_decoder(png).ok()?.into_rgba8();
    let mut face = imageops::crop_imm(&skin, 8, 8, 8, 8).to_image();
    // Legacy skins sometimes use a solid filler for the entire unused hat area.
    let has_hat = skin.height() == 64
        || skin
            .enumerate_pixels()
            .any(|(x, _, p)| x >= 32 && p[3] < 128);
    for (x, y, base) in face.enumerate_pixels_mut() {
        base[3] = 255;
        if has_hat {
            let top = skin[(40 + x, 8 + y)];
            let alpha = u16::from(top[3]);
            for c in 0..3 {
                let blend = u16::from(top[c]) * alpha + u16::from(base[c]) * (255 - alpha);
                base[c] = ((blend + 127) / 255) as u8;
            }
        }
    }
    Some(face)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba};

    fn png(skin: &RgbaImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        skin.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[tokio::test]
    async fn cached_face_is_loaded_only_for_the_matching_texture() {
        let root = tempfile::tempdir().unwrap();
        let bytes = png(&RgbaImage::new(64, 64));
        let texture = format!("{:x}", Sha256::digest(&bytes));
        let name = cache_name(&texture);
        let dir = root.path().join("cache/assets/skins").join(&name[..2]);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, &bytes).unwrap();
        let http = reqwest::Client::builder()
            .no_proxy()
            .resolve("textures.minecraft.net", "127.0.0.1:1".parse().unwrap())
            .build()
            .unwrap();
        let mut app = App::new(root.path().to_owned(), http);
        let mut account = crate::auth::Account::fixture();
        account.skin = Some(texture.clone());
        app.job = Some(crate::app::Job::Restore);
        let task = app.update(Message::SignedIn(app.job_id, Ok(Some(account.into()))));
        crate::app::tests::run_task(&mut app, task).await;
        assert_eq!(app.avatar.unwrap().texture, texture);
        std::fs::write(path, b"wrong texture").unwrap();
        assert!(cached(root.path(), &texture).is_none());
    }

    #[test]
    fn face_uses_both_front_layers_and_ignores_legacy_filler() {
        let mut skin = RgbaImage::new(64, 64);
        skin.put_pixel(8, 8, Rgba([22, 33, 44, 0]));
        skin.put_pixel(15, 15, Rgba([255, 0, 0, 255]));
        skin.put_pixel(47, 15, Rgba([0, 0, 255, 128]));
        let face = decode(&png(&skin)).unwrap();
        assert_eq!(face.dimensions(), (8, 8));
        assert_eq!(face[(0, 0)].0, [22, 33, 44, 255]);
        assert_eq!(face[(7, 7)].0, [127, 0, 128, 255]);
        let mut old = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 255]));
        old.put_pixel(8, 8, Rgba([20, 40, 60, 255]));
        assert_eq!(decode(&png(&old)).unwrap()[(0, 0)], old[(8, 8)]);
        assert!(decode(&png(&RgbaImage::new(8, 8))).is_none());
        assert!(decode(b"not a PNG").is_none());
    }
}
