//! Colour sums, in sRGB like the renderer.
use rune::Color;

pub fn encode(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}
pub fn blend(a: Color, b: Color, k: f32) -> Color {
    let ch = |a: f32, b: f32| ((encode(a) * (1.0 - k) + encode(b) * k) * 255.0).round() as u8;
    Color::srgb_u8(ch(a.r, b.r), ch(a.g, b.g), ch(a.b, b.b))
}
/// `top` with its alpha on an opaque `below`.
pub fn over(top: Color, below: Color) -> Color {
    blend(below, top, top.a)
}
pub fn contrast(a: Color, b: Color) -> f32 {
    // `Color` holds linear light.
    let lum = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b + 0.05;
    let (a, b) = (lum(a), lum(b));
    a.max(b) / a.min(b)
}
/// The lowest contrast of `ink` on any of `grounds`.
pub fn worst(ink: Color, grounds: &[Color]) -> f32 {
    grounds
        .iter()
        .map(|g| contrast(ink, *g))
        .fold(21.0, f32::min)
}
/// `ink`, moved only as far as `least` needs: first to its most vivid, then towards white. On a light
/// look towards black, which keeps a colour vivid by itself. So orange stays orange.
pub fn readable(ink: Color, grounds: &[Color], least: f32, dark: bool) -> Color {
    let end = Color::srgb(if dark { 0xFFFFFF } else { 0x000000 });
    let peak = encode(ink.r).max(encode(ink.g)).max(encode(ink.b));
    let up = |x: f32| (encode(x) / peak.max(0.01) * 255.0).round() as u8;
    let vivid = if dark {
        Color::srgb_u8(up(ink.r), up(ink.g), up(ink.b))
    } else {
        ink
    };
    let steps = |a: Color, b: Color| (0..=50).map(move |n| blend(a, b, n as f32 / 50.0));
    steps(ink, vivid)
        .chain(steps(vivid, end))
        .find(|c| worst(*c, grounds) >= least)
        .unwrap_or(end)
}

/// Half way to the fullest colour of the same hue. Dark brown on a light look reads as black, a
/// richer brown does not. Only half, or "blocked" would turn into the amber of "working".
pub fn richer(c: Color) -> Color {
    let all = [encode(c.r), encode(c.g), encode(c.b)];
    let hi = all.iter().fold(0.0, |a: f32, b| a.max(*b));
    let lo = all.iter().fold(1.0, |a: f32, b| a.min(*b));
    let full = all.map(|x| ((x - lo) / (hi - lo).max(0.01) * hi * 255.0).round() as u8);
    blend(c, Color::srgb_u8(full[0], full[1], full[2]), 0.5)
}

/// All hues, for the strip somebody picks one from.
pub fn hues() -> [(f32, Color); 7] {
    let stops = [
        0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000,
    ];
    std::array::from_fn(|n| (n as f32 / 6.0, Color::srgb(stops[n])))
}
/// The field of one hue is this colour below two shades: white from the left, black from the bottom.
pub fn shades() -> [[(f32, Color); 2]; 2] {
    [Color::WHITE, Color::BLACK].map(|c| [(0.0, c), (1.0, c.alpha(0.0))])
}
