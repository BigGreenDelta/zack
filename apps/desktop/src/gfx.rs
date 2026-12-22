//! The glass. Rune draws the frame; where a pane asks for it (`theme::pane`), this compositor
//! refracts and blurs the liquid chrome behind the pane with Rune's own lens (`rune-fx`): the
//! edge bends what is under it, splits it a little into colours and catches the light.
//!
//! Every pane lies directly on the chrome, so one copy of it, taken at the slot `SOURCE` that
//! `views::window` puts right above the backdrop, serves them all. Nothing here moves on its
//! own: a window at rest draws no frames.

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune::wgpu;
use rune_fx::{Fx, FxFrame, FxLayer, FxOptions, FxRenderer, FxSlot, LensParams, Rgb, Shape};

use crate::State;
use crate::theme::{self, Glass};

/// Where the copy of the chrome is taken.
pub const SOURCE: u32 = 1;
/// A pane; `effect_data[0]` is its [`Glass`].
pub const GLASS: u32 = 2;

/// Blur of the chrome behind a pane, in points.
const BLUR: f32 = 7.0;
/// The lens lifts and flattens what it frosts the more the higher this is; the design wants the
/// chrome as it is, only out of focus.
const FROST: f32 = 0.1;

fn lens(kind: f32, shape: Shape) -> FxLayer {
    let glass = [Glass::Pane, Glass::Card, Glass::Sheet][(kind as usize).min(2)];
    let (body, amount) = glass.veil();
    let small = shape.rect.h < 60.0;
    Fx::lens(LensParams {
        bevel: if small { 10.0 } else { 20.0 },
        depth: if small { 12.0 } else { 30.0 },
        dispersion: 0.12,
        magnification: 1.0,
        frost: FROST,
        frost_sigma: BLUR / FROST,
        shadow: 0.0,
        rim: theme::pick(0.55, 1.1),
        tint: Rgb(body),
        veil: amount,
        ..LensParams::default()
    })
    .on(shape)
}

struct Cache {
    device: DeviceKey,
    format: wgpu::TextureFormat,
    fx: FxRenderer,
}

#[derive(Default)]
pub struct Gfx {
    cache: Option<Cache>,
}

impl Compositor<State> for Gfx {
    fn release_gpu(&mut self) {
        self.cache = None;
    }

    fn render(&mut self, f: &mut Frame<'_, State>) {
        let (device, queue, size) = (f.device, f.queue, f.size);
        let mut slots: Vec<u32> = Vec::new();
        let mut layers: Vec<FxLayer> = Vec::new();
        let mut places: Vec<FxSlot> = Vec::new();
        for (index, instance) in f.rt.instances.iter().enumerate() {
            if instance.params[1] != KIND_EFFECT || f.rt.marks.get(index).copied() != Some(GLASS) {
                continue;
            }
            let scale = instance.params[3];
            let [x, y, w, h] = instance.rect.map(|v| v / scale);
            let radius = instance.radii.iter().fold(0.0f32, |most, r| most.max(r.abs())) / scale;
            slots.push(index as u32);
            layers.push(lens(instance.uv[0], Shape::rounded(x, y, w, h, radius)).opacity(instance.fill[3]));
            places.push(FxSlot::default().scale(scale).clip(instance.clip, instance.fade));
        }
        let key = f.device_key();
        if self.cache.as_ref().is_none_or(|c| c.device != key || c.format != f.format) {
            self.cache = None;
            let mut fx = FxRenderer::new(device, f.format, FxOptions { dither: true });
            fx.add_format(device, wgpu::TextureFormat::Rgba16Float);
            self.cache = Some(Cache { device: key, format: f.format, fx });
        }
        let fx = &mut self.cache.as_mut().unwrap().fx;
        fx.set_srgb_blend(f.srgb_blend());
        let frame = FxFrame { viewport: [size.0, size.1], scale: 1.0, layers: &layers, backdrop: None, sources: &[] };
        fx.prepare_with_encoder(device, queue, f.encoder, &frame, &places);
        let clear = f.rt.clear_color();
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |phase, site: &EffectSite<'_>| match phase {
            EffectPhase::Backdrop(encoder) if site.mark == SOURCE => {
                if let Some(chrome) = site.backdrop {
                    for layer in 0..layers.len() {
                        fx.blur_backdrop(device, queue, encoder, chrome, layer);
                    }
                }
            }
            EffectPhase::Backdrop(_) => {}
            EffectPhase::Draw(pass) => {
                if let Some(layer) = slots.iter().position(|index| *index == site.index) {
                    fx.draw_layer_in(pass, site.format, site.origin, layer);
                }
            }
        });
    }
}
