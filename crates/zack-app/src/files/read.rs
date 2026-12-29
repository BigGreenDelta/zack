use super::{Loaded, Picture, Preview};
use crate::sync::files::{Session, TransferError};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{ImageLimits, Pixels, RasterFormat};
use serde_json::json;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use zack_proto::{FILE_PART, FileGetOutput, Id};

const PICTURE: u32 = 16 * 1024 * 1024;
pub(super) const FILE: u32 = 50 * 1024 * 1024;
const SIDE: u32 = 2048;
const LIMITS: ImageLimits = ImageLimits::new()
    .with_max_source_side(8192)
    .with_max_source_pixels(50_000_000)
    .with_max_source_alloc(200_000_000)
    .with_max_side(SIDE)
    .with_max_pixels((SIDE * SIDE) as u64)
    .with_max_alloc((SIDE * SIDE * 4) as u64)
    .with_first_frame_only(true)
    .with_mips(false);

fn allowed(bytes: &[u8], mime: &str) -> Option<u32> {
    if bytes.len() > PICTURE as usize {
        return None;
    }
    let (info, format) = rune::probe_raster_with_format(bytes, LIMITS).ok()?;
    if !matches!(
        (format, mime),
        (RasterFormat::Png, "image/png")
            | (RasterFormat::Gif, "image/gif")
            | (RasterFormat::Jpeg, "image/jpeg")
            | (RasterFormat::Webp, "image/webp")
    ) {
        return None;
    }
    Some(info.upright_size?[0])
}

fn picture(bytes: &[u8], mime: &str) -> Option<Picture> {
    let width = allowed(bytes, mime)?;
    let (w, h, rgba) = rune::raster_rgba_contain(bytes, SIDE, SIDE, LIMITS).ok()?;
    Some(Picture {
        pixels: Pixels::from_rgba(w, h, rgba),
        width,
    })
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

async fn part(
    session: &Session,
    id: Id,
    offset: u32,
    limit: u32,
) -> Result<FileGetOutput, TransferError> {
    session
        .call("file.get", json!({"id":id,"offset":offset,"limit":limit}))
        .await
}

pub(super) async fn load(
    session: Session,
    id: Id,
    cached: Option<Cached>,
    resident: Option<u32>,
) -> Option<Loaded> {
    // Check the current parent even on a hit. Completed file ids are immutable.
    let first = part(&session, id, 0, 1).await.ok()?;
    // Above the transfer limit we only show metadata from the access check.
    if first.size <= FILE {
        checked(&first, 0, first.size, 1)?;
    }
    if let Some(size) = resident {
        return (size == first.size).then_some(Loaded::Checked);
    }
    let mut preview = Preview {
        name: first.name,
        size: first.size,
        picture: None,
        note: None,
    };
    if !preview.can_save() {
        preview.note = Some("Over transfer limit");
        return Some(Loaded::New(preview, None));
    }
    if !matches!(
        first.mime.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return Some(Loaded::New(preview, None));
    }
    if first.size > PICTURE {
        preview.note = Some("Too large to preview");
        return Some(Loaded::New(preview, None));
    }
    let cached = cached.filter(|f| f.size == first.size);
    let mut bytes = Vec::new();
    if cached.is_none() {
        while bytes.len() < first.size as usize {
            let offset = bytes.len() as u32;
            let next = part(&session, id, offset, FILE_PART).await.ok()?;
            bytes.extend(checked(&next, offset, first.size, FILE_PART)?);
        }
    }
    // A blocking decode may outlive a cancelled request. Include it in the limit.
    static DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = DECODER.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut cached = cached;
        if let Some(f) = &mut cached {
            bytes = f.read()?;
        } else if let Some(dir) = crate::app::data_dir() {
            cached = Cached::store(&dir, &bytes);
        }
        preview.picture = picture(&bytes, &first.mime);
        if preview.picture.is_none() {
            preview.note = Some("Too large or invalid");
        }
        Some(Loaded::New(preview, cached))
    })
    .await
    .ok()?
}

pub(super) async fn save(session: Session, id: Id, path: PathBuf) -> Result<(), TransferError> {
    use TransferError::{Destination, Interrupted};
    let mut next = part(&session, id, 0, FILE_PART).await?;
    let size = next.size;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&path).await.map_err(|_| Destination)?;
    // Remove the incomplete copy even if the login ends between parts.
    struct Partial(Option<PathBuf>);
    impl Drop for Partial {
        fn drop(&mut self) {
            if let Some(path) = self.0.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let mut partial = Partial(Some(path));
    let mut offset = 0;
    loop {
        let bytes = checked(&next, offset, size, FILE_PART).ok_or(Interrupted)?;
        file.write_all(&bytes).await.map_err(|_| Interrupted)?;
        let Some(at) = next.next else {
            file.flush().await.map_err(|_| Interrupted)?;
            partial.0 = None;
            return Ok(());
        };
        offset = at;
        next = part(&session, id, offset, FILE_PART).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_dimensions_before_the_decoder_sees_any_pixels() {
        let mut png = rune::encode_png_rgba8(1, 1, &[255; 4]).unwrap();
        png[16..20].copy_from_slice(&8000u32.to_be_bytes());
        png[20..24].copy_from_slice(&6250u32.to_be_bytes());
        assert_eq!(allowed(&png, "image/png"), Some(8000));
        for (w, h) in [(8193u32, 1u32), (1, 8193), (8000, 6251), (0, 1)] {
            png[16..20].copy_from_slice(&w.to_be_bytes());
            png[20..24].copy_from_slice(&h.to_be_bytes());
            assert!(allowed(&png, "image/png").is_none());
        }
        assert!(allowed(b"<svg xmlns='http://www.w3.org/2000/svg'/>", "image/png").is_none());
        assert!(
            allowed(
                &rune::encode_png_rgba8(1, 1, &[255; 4]).unwrap(),
                "image/svg+xml"
            )
            .is_none()
        );
    }

    #[test]
    fn a_phone_photo_fits_the_preview_without_losing_its_original_width() {
        let png = rune::encode_png_rgba8(4032, 3024, &vec![255; 4032 * 3024 * 4]).unwrap();
        let photo = picture(&png, "image/png").unwrap();
        assert_eq!(photo.pixels.size(), (2048, 1536));
        assert_eq!(photo.width, 4032);

        let mut files = crate::files::Files::default();
        for n in 1..=8 {
            let id = Id::new_v4();
            let preview = Preview {
                name: "photo.png".into(),
                size: png.len() as u32,
                picture: Some(photo.clone()),
                note: None,
            };
            files.complete(id, Some(Loaded::New(preview, None)));
            assert_eq!(files.previews[&id].picture.is_some(), n <= 7);
            assert_eq!(files.previews[&id].note.is_some(), n == 8);
        }
    }

    #[test]
    fn rotation_applies_to_the_pixels_and_the_inline_width() {
        let mut png = rune::encode_png_rgba8(2, 1, &[255; 8]).unwrap();
        // PNG eXIf chunk with TIFF orientation 6 (a clockwise quarter turn).
        let exif = b"\0\0\0\x1aeXIfII*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0\xb7H\x11)";
        png.splice(33..33, exif.iter().copied());
        let photo = picture(&png, "image/png").unwrap();
        assert_eq!(photo.pixels.size(), (1, 2));
        assert_eq!(photo.width, 1);
    }

    #[test]
    fn only_matching_raster_types_are_decoded() {
        let png = rune::encode_png_rgba8(1, 1, &[255; 4]).unwrap();
        let webp = rune::encode_webp_lossless(1, 1, &[255; 4]).unwrap();
        let gif = STANDARD
            .decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAkQBADs=")
            .unwrap();
        // One grayscale pixel, with a single DC and end-of-block code.
        let jpeg = STANDARD.decode("/9j/2wBDAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQH/wAALCAABAAEBAREA/8QAJgABAAAAAAAAAAAAAAAAAAAAABABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQAAPwA//9k=").unwrap();
        for (mime, bytes) in [
            ("image/jpeg", jpeg),
            ("image/png", png),
            ("image/webp", webp),
            ("image/gif", gif),
        ] {
            assert!(allowed(&bytes, "image/svg+xml").is_none());
            assert_eq!(picture(&bytes, mime).unwrap().pixels.size(), (1, 1));
        }
    }

    #[test]
    fn reject_inconsistent_part_boundaries_and_unbounded_sizes() {
        let mut reply = FileGetOutput {
            name: "route".into(),
            mime: "text/plain".into(),
            size: 3,
            data: STANDARD.encode(b"abc"),
            next: None,
        };
        assert!(checked(&reply, 0, 3, 2).is_none());
        assert!(checked(&reply, 0, 4, 4).is_none());
        reply.next = Some(0);
        assert!(checked(&reply, 0, 3, 3).is_none());
        reply.size = FILE + 1;
        reply.next = Some(3);
        assert!(checked(&reply, 0, reply.size, 3).is_none());
    }
}
