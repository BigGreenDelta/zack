use super::Preview;
use crate::sync::files::Session;
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{ImageCache, ImageLimits, Pixels, RasterFormat};
use serde_json::json;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use zack_proto::{FILE_PART, FileGetOutput, Id};

const PICTURE: u32 = 16 * 1024 * 1024;
pub(super) const FILE: u32 = 50 * 1024 * 1024;
const LIMITS: ImageLimits = ImageLimits::new()
    .with_max_side(8192)
    .with_max_pixels(12_000_000)
    .with_max_alloc(48_000_000)
    .with_first_frame_only(true)
    .with_mips(false);

fn picture(bytes: Vec<u8>, mime: &str) -> Option<Pixels> {
    let (_, format) = rune::probe_raster_with_format(&bytes, LIMITS).ok()?;
    if !matches!(
        (format, mime),
        (RasterFormat::Png, "image/png")
            | (RasterFormat::Gif, "image/gif")
            | (RasterFormat::Jpeg, "image/jpeg")
            | (RasterFormat::Webp, "image/webp")
    ) {
        return None;
    }
    let cache = ImageCache::new(Arc::new(|| {}));
    let image = cache.load_with_limits(bytes, LIMITS);
    image.wait().ok()?;
    Some(image.pixels().clone())
}

// The handle owns the cache entry. No addressable copy survives a crash,
// closing the window, a refused read or changing workspaces.
pub(super) struct Cached {
    file: File,
    pub size: u32,
}

impl Cached {
    pub(super) fn store(dir: &Path, bytes: &[u8]) -> Option<Self> {
        let path = dir.join(format!("preview-{}", Id::new_v4()));
        let mut options = OpenOptions::new();
        options.create_new(true).read(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x04000000); // DELETE_ON_CLOSE
        let mut file = options.open(&path).ok()?;
        #[cfg(not(windows))]
        std::fs::remove_file(path).ok()?;
        file.write_all(bytes).ok()?;
        Some(Self {
            file,
            size: bytes.len() as u32,
        })
    }
    fn read(&mut self) -> Option<Vec<u8>> {
        self.file.rewind().ok()?;
        let mut bytes = vec![0; self.size as usize];
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }
}

fn checked(part: &FileGetOutput, offset: u32, size: u32, limit: u32) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(&part.data).ok()?;
    let end = offset.checked_add(bytes.len() as u32)?;
    if size != part.size
        || size > FILE
        || end > size
        || bytes.len() != limit.min(size.saturating_sub(offset)) as usize
        || (bytes.is_empty() && size != 0)
        || part.next != (end < size).then_some(end)
    {
        return None;
    }
    Some(bytes)
}

async fn part(session: &Session, id: Id, offset: u32, limit: u32) -> Option<FileGetOutput> {
    session
        .call("file.get", json!({"id":id,"offset":offset,"limit":limit}))
        .await
}

pub(super) async fn load(
    session: Session,
    id: Id,
    cached: Option<Cached>,
) -> Option<(Preview, Option<Cached>)> {
    // Check the current parent even on a hit. Completed file ids are immutable.
    let first = part(&session, id, 0, 1).await?;
    checked(&first, 0, first.size, 1)?;
    let mut preview = Preview {
        name: first.name,
        size: first.size,
        picture: None,
    };
    if first.size > PICTURE
        || !matches!(
            first.mime.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        )
    {
        return Some((preview, None));
    }
    let cached = cached.filter(|f| f.size == first.size);
    let mut bytes = Vec::new();
    if cached.is_none() {
        while bytes.len() < first.size as usize {
            let offset = bytes.len() as u32;
            let next = part(&session, id, offset, FILE_PART).await?;
            bytes.extend(checked(&next, offset, first.size, FILE_PART)?);
        }
    }
    tokio::task::spawn_blocking(move || {
        let mut cached = cached;
        if let Some(f) = &mut cached {
            bytes = f.read()?;
        } else if let Some(dir) = crate::app::data_dir() {
            cached = Cached::store(&dir, &bytes);
        }
        preview.picture = picture(bytes, &first.mime);
        Some((preview, cached))
    })
    .await
    .ok()?
}

pub(super) async fn save(session: Session, id: Id, path: PathBuf) -> Result<(), &'static str> {
    const FAILED: &str = "The download stopped. Check your connection and access to this file.";
    let mut next = part(&session, id, 0, FILE_PART).await.ok_or(FAILED)?;
    let size = next.size;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .open(&path)
        .await
        .map_err(|_| "Choose a new file in a folder you can write to.")?;
    let mut offset = 0;
    let result = async {
        loop {
            let bytes = checked(&next, offset, size, FILE_PART).ok_or(FAILED)?;
            file.write_all(&bytes).await.map_err(|_| FAILED)?;
            let Some(at) = next.next else {
                return file.flush().await.map_err(|_| FAILED);
            };
            offset = at;
            next = part(&session, id, offset, FILE_PART).await.ok_or(FAILED)?;
        }
    }
    .await;
    drop(file);
    if result.is_err() {
        let _ = tokio::fs::remove_file(path).await;
    }
    result
}
