//! A person's own picture behind the glass. It is copied once, small and already blurred, and stays
//! on this device: no look carries it and nothing sends it.
use super::Behind;
use rune::{ImageLimits, Pixels, decode_rgba_scaled, task::block_on, to_png};
use std::path::Path;

/// The longer side of the copy. It is blurred, more would not show.
const SIDE: u32 = 960;
/// The largest file somebody can choose.
const LONGEST: u64 = 64 << 20;

#[derive(Clone)]
pub struct Picture {
    pub pixels: Pixels,
    /// How dark and how light it gets. Text is worked out for both ends.
    pub behind: Behind,
    /// The copy as it lies on the disk.
    png: Vec<u8>,
}

impl Picture {
    /// From the file somebody chose. Takes a moment, so not on the thread that draws.
    pub fn take(path: &Path) -> Result<Self, String> {
        let (w, h, mut rgba) = read(path)?;
        flatten(&mut rgba);
        blur(w as usize, h as usize, &mut rgba);
        let png = block_on(to_png(w, h, rgba.clone())).map_err(|e| e.to_string())?;
        Ok(Self::new(w, h, rgba, png))
    }
    /// The copy from last time. None if there is none, or somebody broke it.
    pub fn open(path: &Path) -> Option<Self> {
        let png = std::fs::read(path).ok()?;
        let (w, h, mut rgba) = read(path).ok()?;
        flatten(&mut rgba);
        Some(Self::new(w, h, rgba, png))
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, &self.png)
    }
    fn new(w: u32, h: u32, rgba: Vec<u8>, png: Vec<u8>) -> Self {
        let colors = || rgba.as_chunks::<4>().0.iter().flat_map(|p| &p[..3]);
        let low = colors().min().copied().unwrap_or(0);
        let high = colors().max().copied().unwrap_or(255);
        Self {
            behind: Behind::Picture { low, high },
            pixels: Pixels::from_rgba(w, h, rgba),
            png,
        }
    }
}

fn read(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > LONGEST {
        return Err("The file is larger than 64 MB".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let limits = ImageLimits::new().with_max_encoded_bytes(LONGEST);
    block_on(decode_rgba_scaled(bytes, SIDE, limits)).map_err(|e| e.to_string())
}
/// What is see-through in the file lies on black.
fn flatten(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = (u16::from(*c) * a / 255) as u8;
        }
        p[3] = 255;
    }
}

/// Three box blurs look like the soft one of the system.
fn blur(w: usize, h: usize, rgba: &mut [u8]) {
    let reach = (w.max(h) / 40).max(1);
    let mut line = vec![];
    for _ in 0..3 {
        for y in 0..h {
            smear(rgba, y * w, 1, w, reach, &mut line);
        }
        for x in 0..w {
            smear(rgba, x, w, h, reach, &mut line);
        }
    }
}
/// One row or column: `n` pixels from `first`, `step` apart. The edge goes on outside.
fn smear(rgba: &mut [u8], first: usize, step: usize, n: usize, reach: usize, line: &mut Vec<u8>) {
    let width = 2 * reach as u32 + 1;
    for c in 0..3 {
        let place = |i: usize| (first + i * step) * 4 + c;
        line.clear();
        line.extend((0..n).map(|i| rgba[place(i)]));
        let at = |i: isize| u32::from(line[i.clamp(0, n as isize - 1) as usize]);
        let r = reach as isize;
        let mut sum: u32 = (-r..=r).map(&at).sum();
        for i in 0..n {
            rgba[place(i)] = ((sum + width / 2) / width) as u8;
            let i = i as isize;
            sum = sum + at(i + r + 1) - at(i - r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_copied_small_soft_and_solid() {
        let dir = std::env::temp_dir().join(format!("zack-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from.png"), dir.join("to.png"));
        // Black and white stripes, one pixel each: the hardest thing to read on.
        let (w, h) = (2000_u32, 500_u32);
        let stripe = |n: u32| {
            if n.is_multiple_of(2) {
                [0, 0, 0, 255]
            } else {
                [255; 4]
            }
        };
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| stripe(i % w)).collect();
        std::fs::write(&from, block_on(to_png(w, h, rgba)).unwrap()).unwrap();
        let p = Picture::take(&from).unwrap();
        assert_eq!(p.pixels.size(), (SIDE, 240));
        let Behind::Picture { low, high } = p.behind else {
            panic!("a picture lies behind")
        };
        assert!(high - low < 100, "soft: {low} to {high}");
        p.save(&to).unwrap();
        let again = Picture::open(&to).unwrap();
        assert_eq!(again.behind, p.behind);
        std::fs::write(&to, "no picture").unwrap();
        assert!(Picture::open(&to).is_none());
        assert!(Picture::take(&dir.join("gone.png")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_blur_keeps_one_color_and_never_leaves_the_range() {
        let mut one: Vec<u8> = [90, 120, 40, 255].repeat(30 * 20);
        let was = one.clone();
        blur(30, 20, &mut one);
        assert_eq!(one, was);
    }
}
