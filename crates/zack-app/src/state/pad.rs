//! A small sheet to draw on. What is drawn becomes a picture under the open issue.
use super::*;
use crate::sync::files::Source;
use rune::{Drag, Phase, Pixels};

/// The picture, in pixels. White paper and dark ink in every theme, for it is read elsewhere too.
pub const WIDE: u32 = 1200;
pub const HIGH: u32 = 750;
const PEN: f32 = 3.0;
const INK: [f32; 3] = [28.0, 30.0, 34.0];

type Stroke = Vec<[f32; 2]>;

#[derive(Clone, Debug, Default)]
pub struct Local {
    /// The issue it is for. Closing the sheet loses nothing.
    of: String,
    strokes: HashMap<String, Vec<Stroke>>,
    /// On their way as the file with this id, with the issue they are for. The server can still say no.
    sent: HashMap<zack_proto::Id, (String, Vec<Stroke>)>,
    paper: Vec<u8>,
    /// The paper as it is shown.
    pub shown: Option<Pixels>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Open,
    /// Takes the last stroke away.
    Back,
    Clear,
    /// Puts it under the issue.
    Add,
}
impl From<Do> for Act {
    fn from(act: Do) -> Self {
        Act::Pad(act)
    }
}

/// A line with round ends. Where two meet, the darker one stays, so no joint shows.
fn line(paper: &mut [u8], a: [f32; 2], b: [f32; 2]) {
    let reach = PEN + 1.0;
    let from = |a: f32, b: f32| (a.min(b) - reach).max(0.0) as u32;
    let to = |a: f32, b: f32, most: u32| ((a.max(b) + reach).max(0.0) as u32 + 1).min(most);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx * dx + dy * dy;
    for y in from(a[1], b[1])..to(a[1], b[1], HIGH) {
        for x in from(a[0], b[0])..to(a[0], b[0], WIDE) {
            let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
            let along = if long > 0.0 {
                (px * dx + py * dy) / long
            } else {
                0.0
            };
            let along = along.clamp(0.0, 1.0);
            let off = (px - along * dx).hypot(py - along * dy);
            let ink = (PEN + 0.5 - off).clamp(0.0, 1.0);
            if ink > 0.0 {
                let at = ((y * WIDE + x) * 4) as usize;
                for (c, full) in paper[at..at + 3].iter_mut().zip(INK) {
                    *c = (*c).min((255.0 + (full - 255.0) * ink) as u8);
                }
            }
        }
    }
}

impl Local {
    fn strokes(&self) -> &[Stroke] {
        self.strokes.get(&self.of).map_or(&[], |s| s)
    }
    pub fn is_empty(&self) -> bool {
        self.strokes().is_empty()
    }
    fn show(&mut self) {
        self.shown = Some(Pixels::from_shared(
            WIDE,
            HIGH,
            self.paper.as_slice().into(),
        ));
    }
    /// All of it anew.
    fn redraw(&mut self) {
        let mut paper = vec![255; (WIDE * HIGH * 4) as usize];
        for s in self.strokes() {
            for (n, p) in s.iter().enumerate() {
                line(&mut paper, s[n.saturating_sub(1)], *p);
            }
        }
        self.paper = paper;
        self.show();
    }
    pub fn draw(&mut self, d: &Drag) {
        if d.cancelled {
            if let Some(all) = self.strokes.get_mut(&self.of) {
                all.pop();
            }
            return self.redraw();
        }
        let x = d.x / d.w.max(1.0) * WIDE as f32;
        let y = d.y / d.h.max(1.0) * HIGH as f32;
        self.stroke(d.phase, [x, y]);
    }
    /// The pen on the paper, in its pixels.
    pub(crate) fn stroke(&mut self, phase: Phase, p: [f32; 2]) {
        let all = self.strokes.entry(self.of.clone()).or_default();
        if phase == Phase::Down {
            all.push(vec![]);
        }
        let Some(last) = all.last_mut() else { return };
        let before = last.last().copied().unwrap_or(p);
        last.push(p);
        line(&mut self.paper, before, p);
        self.show();
    }
}

impl State {
    /// The server has this drawing, or did not take it. Then it is on its sheet again, below what was
    /// drawn since. True if it is.
    pub(super) fn pad_told(&mut self, file: zack_proto::Id, taken: bool) -> bool {
        let Some((of, mut drawn)) = self.pad.sent.remove(&file).filter(|_| !taken) else {
            return false;
        };
        let now = self.pad.strokes.entry(of.clone()).or_default();
        drawn.append(now);
        *now = drawn;
        if matches!(self.ov, Some(Overlay::Pad)) && self.pad.of == of {
            self.pad.redraw();
        }
        true
    }
    pub(super) fn pad(&mut self, act: Do) {
        match act {
            Do::Open => {
                let open = self.open.as_deref().and_then(|id| self.db.issue(id));
                let Some(i) = open.filter(|i| !i.draft) else {
                    return;
                };
                self.pad.of = i.lasting().into();
                self.pad.redraw();
                self.ov = Some(Overlay::Pad);
            }
            Do::Back | Do::Clear => {
                if let Some(all) = self.pad.strokes.get_mut(&self.pad.of) {
                    all.truncate(if act == Do::Back {
                        all.len().saturating_sub(1)
                    } else {
                        0
                    });
                }
                self.pad.redraw();
            }
            Do::Add => {
                let open = self.open.as_deref().and_then(|id| self.db.issue(id));
                let here = open.is_some_and(|i| i.lasting() == self.pad.of);
                if self.pad.is_empty() || !here {
                    return;
                }
                let png = rune::ClipboardImage::from_rgba(WIDE, HIGH, &self.pad.paper);
                let Some(png) = png else { return };
                let name = chrono::Local::now().format("drawing-%Y-%m-%d-%H%M%S.png");
                let file = (name.to_string(), Source::Bytes(png.png().into()));
                let before = self.files().len();
                self.file_do(files::Do::Add(vec![file], false));
                // It said why, and the drawing is still there.
                let Some(new) = self.files().get(before) else {
                    return;
                };
                let (id, sending) = (new.file.id, new.sending);
                let drawn = self.pad.strokes.remove(&self.pad.of);
                if let Some(drawn) = drawn.filter(|_| sending) {
                    self.pad.sent.insert(id, (self.pad.of.clone(), drawn));
                }
                self.ov = None;
            }
        }
    }
}
