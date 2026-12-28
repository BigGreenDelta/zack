//! PROBE, replaced before review: which native material shows what.
//! `ZACK_GLASS=<material>[:<window tint %>:<panel tint %>]`, `bare` as a tint draws the material alone.
use rune::{El, MacVisualEffectMaterial as M, MaterialParams, SystemMaterial, el};

pub fn probe() -> Option<(SystemMaterial, MaterialParams, Option<(f32, f32)>)> {
    let v = std::env::var("ZACK_GLASS").ok()?;
    let mut w = v.split(':');
    let name = w.next()?;
    let p = MaterialParams::new();
    let (m, p) = match name {
        "glass" => (SystemMaterial::Glass, p),
        "sidebar" => (SystemMaterial::Sidebar, p),
        "popover" => (SystemMaterial::Popover, p),
        "under" => (
            SystemMaterial::Popover,
            p.macos_material(M::UnderWindowBackground),
        ),
        "hud" => (SystemMaterial::Popover, p.macos_material(M::HudWindow)),
        "full" => (SystemMaterial::Popover, p.macos_material(M::FullScreenUi)),
        "always" => (SystemMaterial::Popover, p.macos_material(M::Sidebar)),
        _ => return None,
    };
    let mut n = || w.next()?.parse::<f32>().ok().map(|x| x / 100.0);
    let tints = n().zip(n());
    Some((m, p, tints))
}

pub fn behind(size: (f32, f32), root: El) -> El {
    match probe() {
        None => root,
        Some((m, p, tints)) => {
            let e = el().size(size.0, size.1).system_material_with(m, p);
            if tints.is_some() { e.child(root) } else { e }
        }
    }
}
