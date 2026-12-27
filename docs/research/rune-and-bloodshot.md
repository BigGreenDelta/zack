# Rune, Bloodshot, tear-pbt: verified findings (Phase 0, 2026-12-27)

Host: Linux 6.8, x86_64, 32 threads, 125 GB RAM, Ubuntu 24.04, `rustc 1.100.1`. AMD Raphael iGPU; user `leo` is **not** in the `render`/`video` groups.
Every "verified" below was run on this machine. Probe code lived in a session scratchpad, so the parts you need are inlined here.

## 0. Decisions for builders

| Topic | Recommendation |
|---|---|
| Rune rev | Pin `fe9b5cfd5409a32d66958d3ecad4645197ae2c75` (`dev` HEAD today). No `[patch.crates-io]` needed. |
| v0.12 code reuse | v0.12 is on `e095cfae…` and needs 9 `[patch.crates-io]` lines. The 1.4 program (without the fx parts) also compiled there once `Color::srgb_u8`, which does not exist there, was replaced. |
| Bloodshot | **Works on Linux** (headless, CPU fallback). Not macOS-only. Build in an Arch container. |
| Rust tests | `tear-pbt` / `tear-host`, git tag `v0.4.0`. |
| Web | `wasm32-unknown-unknown` builds and renders (CPU fallback verified, WebGPU path **not** verified). |

---

## 1. Rune

### 1.1 Revisions and cache
- At task start `~/.cargo/git/db/rune-c9b805e9ed8a3730` held `e095cfae…` (2026-12-08) and `60692252…` (2026-12-23), **not** `fe9b5cfd…`; no checkouts. `fe9b5cfd…` (2026-12-23, "feat(markdown): add prose_text_width") is cached now, checked out under `~/.cargo/git/checkouts/rune-c9b805e9ed8a3730/fe9b5cf`.
- `git rev-list --count e095cfae..fe9b5cfd` = 5263. Treat APIs as moving; never bump casually.
- `dev` is documented as never rewritten (rune `README.md`).

### 1.2 What v0.12 does (`/home/leo/zack-internal/apps/desktop`)
- `Cargo.toml:15` onward: `rune` (feature `native-file-dialog`), `rune-notify`, `rune-mermaid`, `rune-fx`; `Cargo.toml:35` `[patch.crates-io]`.
- `src/main.rs`: `AppSpec::new("Zack", (1280.0, 820.0), State::new, views::root)`, then `spec.min_size/setup/poll/scenes/fonts/families`, `App::new(spec).window_options(..).titlebar(..).color_scheme(..).on_key_capture(capture).on_focus(..).on_close_request(..).on_open_url(..).compositor(gfx::Gfx::default())`; `app.cpu_first(rune::CpuFirst::Only).run()` for the plain path. `rune::single_instance`, `rune::url_schemes`, `global_shortcut_named`.
- `src/theme.rs:335` `rune_mermaid::DiagramStyle::neutral(dark)`; `theme.rs:516,571` `.effect(mark).effect_data([..]).effect_fallback(color).effect_backdrop(true)`.
- `src/gfx.rs:59` `impl Compositor<State> for Gfx` (rune-fx lens glass).
- `scripts/smoke.py:898-920`: every scene is `bin --mock --scale 1 --snap X.png --tree X.json [--settle --realtime --size WxH --scene N --script s.json --at T --fps N]` with a temp `HOME`/`XDG_CONFIG_HOME`. Keep this harness shape for v2.

### 1.3 Cargo setup (verified)
```toml
[dependencies]
rune         = { git = "https://github.com/anomalyco/rune", rev = "fe9b5cfd5409a32d66958d3ecad4645197ae2c75" }
rune-notify  = { git = "https://github.com/anomalyco/rune", rev = "fe9b5cfd5409a32d66958d3ecad4645197ae2c75" }
rune-mermaid = { git = "https://github.com/anomalyco/rune", rev = "fe9b5cfd5409a32d66958d3ecad4645197ae2c75" }
rune-fx      = { git = "https://github.com/anomalyco/rune", rev = "fe9b5cfd5409a32d66958d3ecad4645197ae2c75" }
```
```toml
# rust-toolchain.toml (copy of Rune's own)
[toolchain]
channel = "1.99.1"
components = ["clippy", "rustfmt"]
targets = ["wasm32-unknown-unknown"]
```
No Linux `-dev` packages were needed to build (xkbcommon and wayland are dlopened). Cold debug build about 2m15s.

### 1.4 Verified widget program
Compiled at `fe9b5cfd` and driven headlessly (results in 1.6).
```rust
mod fx;
use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, PointerPress, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

#[derive(Default)]
pub struct State {
    input: TextEdit,
    sent: Vec<String>,
    menu: Option<PointerPress>,
    modal: bool,
    dropped: Option<u32>,
    knob: f32,
}

fn style() -> TextStyle { TextStyle::new(14.0, 400.0) }
fn ink() -> Color { Color::srgb_u8(230, 230, 235) }

fn submit(s: &mut State, _: &mut Tx) {
    if !s.input.text.is_empty() {
        s.sent.push(std::mem::take(&mut s.input.text));
    }
}

fn button(key: &str, label: &str) -> El {
    row().key(key).role("button").label(label).focusable(true).px(12.0).h(28.0).radius(6.0)
        .items_center().fill(Color::srgb_u8(50, 52, 60)).child(text(label).font(style()).color(ink()))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let field = text_input(&s.input, style()).key("field").color(ink())
        .placeholder("Type…", Color::srgb_u8(120, 120, 130))
        .w_full().px(10.0).h(32.0).radius(6.0).fill(Color::srgb_u8(35, 36, 42))
        .on_edit(|s: &mut State| &mut s.input)
        .on_submit(submit);

    let list = col().key("list").h(120.0).w_full().scroll(ScrollSpec { stick_bottom: true }).gap(4.0)
        .children(s.sent.iter().enumerate().map(|(i, m)| {
            row().key(format!("msg-{i}")).h(24.0).child(text(m.clone()).font(style()).color(ink()))
                .drag_payload(i as u32)
        }));

    let target = el().key("drop").size(120.0, 40.0).radius(6.0).fill(Color::srgb_u8(30, 60, 50))
        .on_payload_drop_as::<State, u32>(|s, id, _point, _tx| s.dropped = Some(*id));

    let knob = el().key("knob").size(200.0, 12.0).radius(6.0).fill(Color::srgb_u8(60, 60, 70))
        .on_drag(|s: &mut State, d, _tx| s.knob = (d.x / d.w).clamp(0.0, 1.0));

    // None on wasm until the lazy mermaid.wasm has loaded: never unwrap.
    let diagram = rune_mermaid::render("flowchart LR\n A[Idea] --> B{Ship?} --> C[Done]", &rune_mermaid::DiagramStyle::neutral(true))
        .unwrap_or_else(|| text("diagram loading").font(style()).color(ink()));

    let mut root = col().key("root").w_full().h_full().px(16.0).py(16.0).gap(10.0).fill(Color::srgb_u8(18, 19, 22))
        .on_secondary_press(|s: &mut State, p, _| s.menu = Some(p))
        .child(field)
        .child(list)
        .child(row().gap(8.0).child(button("open-modal", "Modal").on_press(|s: &mut State| s.modal = true))
            .child(button("notify", "Notify").on_press(|_: &mut State| {
                rune_notify::post(&rune_notify::Notification::new("id1", "Zack").body("hello"));
            }))
            .child(target))
        .child(knob)
        .child(rune::effect(fx::SOURCE).absolute(0.0, 0.0).w_full().h_full().effect_backdrop(true).inert())
        .child(el().key("glass").size(200.0, 60.0).radius(14.0).effect(fx::GLASS).effect_backdrop(true).effect_fallback(Color::srgb_u8(60, 60, 80)))
        .child(diagram)
        .child(text(format!("dropped={:?} knob={:.2}", s.dropped, s.knob)).key("status").font(style()).color(ink()));

    if let Some(p) = s.menu {
        root = root.child(col().key("menu").absolute(p.x, p.y).w(160.0).px(6.0).py(6.0).radius(8.0).fill(Color::srgb_u8(44, 45, 52))
            .on_escape(|s: &mut State, _| s.menu = None)
            .child(button("menu-close", "Close").on_press(|s: &mut State| s.menu = None)));
    }
    if s.modal {
        root = root.child(el().key("scrim").absolute(0.0, 0.0).w_full().h_full().fill(Color::srgb_u8(0, 0, 0).alpha(0.5)).center()
            .child(col().key("dialog").role("dialog").label("Confirm").size(260.0, 120.0).radius(10.0).center().fill(Color::srgb_u8(44, 45, 52))
                .modal(true, |s: &mut State| s.modal = false)
                .child(button("dialog-ok", "OK").on_press(|s: &mut State| s.modal = false))));
    }
    root
}

fn capture(s: &mut State, e: &KeyEvent, _: &mut Tx) -> bool {
    if e.mods.cmd && matches!(e.key, Key::Command('k')) {
        s.modal = !s.modal;
        return true;
    }
    false
}

fn main() {
    let mut spec = AppSpec::new("Probe", (480.0, 560.0), State::default, view);
    spec.scenes = &[("modal", |s| s.modal = true)];
    let _ = rune_notify::register(&rune_notify::Identity::new("dev.zack.probe", "Zack"));
    rune::App::new(spec).on_key_capture(capture).compositor(fx::Gfx::default()).run();
}
```
The `mod fx;` file is v0.12 `src/gfx.rs` with its theme-dependent lens parameters replaced by fixed ones; the compositor itself compiled and drew at `fe9b5cfd` unchanged. So **reuse `gfx.rs`**: `Compositor<S>` with `release_gpu` + `render(&mut Frame<S>)`, `rune_fx::{FxRenderer, Fx::lens, FxFrame, FxSlot}`.

### 1.5 API map (paths relative to the rune checkout)
Compile-proven means it appears in 1.4. **Read from source only, not compiled at `fe9b5cfd`:** `scroll_x`, `scroll_fade`, `scroll_edge_fade`, `scroll_into_view`, `El::on_key*`, `on_secondary_press_local`, `draggable`, `drag_preview`, file drop, `modal_tx`, `modal_trap`, `anchored`, `popup_menu`, `notify::on_click`, `try_render`.

| Need | API | Source |
|---|---|---|
| Text input | `text_input(&TextEdit, TextStyle)`, `.on_edit`, `.on_submit`, `.placeholder(str, Color)`; multi-line by default, `.return_inserts_newline(true)` | `crates/rune-el/src/el/input.rs:101`, `el/text/selection/field.rs:74,162,188` |
| Scroll | `.scroll(ScrollSpec { stick_bottom })`, `.scroll_x()`, `.scroll_fade(..)`, `.scroll_edge_fade(px)`; `Tx::scroll_into_view(key)` | `el/scroll.rs:38,464`, `el/tx/scroll.rs:262` |
| Keys | `App::on_key_capture(fn(&mut S,&KeyEvent,&mut Tx)->bool)`, `El::on_key`, `on_key_preview`, `Key::Command(c)` + `mods.cmd` (Ctrl on Linux) | `el/focus.rs:257`; routing order `crates/rune/README.md:303` |
| Right-click | `.on_secondary_press(\|s, PointerPress{x,y}, tx\|)`, `.on_secondary_press_local` | `el/handlers/press_drag.rs:181` |
| Pointer drag | `.on_drag(\|s, &mut Drag, tx\|)`: `phase, x, y, w, h, dx, dy`; check `cancelled` before committing | `el/handlers/press_drag.rs:223` |
| Drag and drop | `.drag_payload(T)` / `.draggable(..)`, `.on_payload_drop_as::<S,T>(..)`, `.drag_preview(..)` | `crates/rune-el/src/app_drag/builders.rs:103,267` |
| File drop | `.on_drop_files`, `.on_drop_hover` | `el/drop.rs:476,581` |
| Modal | `.modal(click_outside, dismiss)`, `.modal_tx`, `.modal_trap()`, `.on_escape` | `el/focus/modal.rs:71,91` |
| Popover / menu | `.anchored(key, Side, Align, gap)`; `Tx::popup_menu(PopupMenu, at, cb)` | `el/anchor.rs:107`, `popup_menu/mod.rs:98` |
| Notifications | `rune_notify::register(&Identity::new(id,name))`, `post(&Notification::new(id,title).body(..))`, `on_click` | `crates/rune-notify/src/lib.rs:133,234,441` |
| Mermaid | `rune_mermaid::render(src,&DiagramStyle) -> Option<El>`, `try_render -> Result` | `crates/rune-mermaid/src/lib.rs:220` |
| FX | `rune::effect(mark)`, `.effect(mark)`, `.effect_backdrop(true)`, `.effect_fallback(c)`, `App::compositor` | `crates/rune-el/src/el.rs:27`, `crates/rune-host/src/app/options.rs:239` |
| Padding / colour | `.px(n).py(n)` (there is **no** `.p()`); `Color::srgb(0xRRGGBB)`, `Color::srgb_u8(r,g,b)`, `.alpha(a)` (there is **no** `Color::rgb`) | `crates/rune-core/src/color.rs:309-338` |

Ready-made components: `crates/rune-kit` / `rune-headless` (dialog, menu, toast, tooltip, date/time). Not compiled by this probe.

### 1.6 Headless capture, tree, scripting (verified)
No display server needed. Debug builds have the flags; release needs `features = ["tooling"]`.
```sh
BIN=target/debug/app
$BIN --list-scenes
$BIN --settle --scale 2 [--scene modal] [--size 480x560] --snap out.png --tree out.json
$BIN --script s.json --at 2.2 --snap after.png --tree after.json
# also: --video out.mp4 --fps 60 --duration 3, --strip sheet.png, --frames N --out DIR, --theme dark|light, --trace run.jsonl
```
Script that passed (typing + Enter, pointer drag, drag-and-drop, Ctrl+K modal):
```json
{"events":[
 {"t":0.1,"type":"tap","key":"field"},
 {"t":0.2,"type":"type","text":"hello zack","every":0.01},
 {"t":0.5,"type":"key","name":"Enter"},
 {"t":0.7,"type":"down","x":20,"y":244},
 {"t":0.75,"type":"move","x":166,"y":244},
 {"t":0.8,"type":"up","x":166,"y":244},
 {"t":1.0,"type":"drag","key":"msg-0","to":"drop"},
 {"t":1.6,"type":"key","name":"k","cmd":true}
]}
```
Right-click: `{"t":0.2,"type":"secondary-click","x":300,"y":400}` (parser: `crates/rune-devtools/src/tooling/script.rs:303`).
Observed in tree: `msg-0` with text "hello zack"; `dropped=Some(0) knob=0.75`; `scrim`+`dialog` after Ctrl+K; `menu` at (300,400) after right-click.
Traps: `"type"` goes to the focused element only (tap first); use `"cmd":true`, not `"ctrl":true`, for app shortcuts; `drag.to` is an element key string.
Tree format: `{viewport, scale, elements:[{path,key,role,rect:[x,y,w,h],text,fill,focused,...}]}`.
`cargo test` without a window: `rune::Runtime::new(state, view, (w,h), Env{system_dark, scale})`, then `rt.frame(dt)`, `rt.find("key")`, `rt.pointer_down/up`, `rt.key(KeyEvent{..})` (see `examples/hello/src/main.rs`).
Rune also prints accessibility warnings (e.g. a text field without `El::label`): give every field a label.

### 1.7 Web / WASM
Architecture (`WEB.md`): same views on one `<canvas data-rune-canvas>`; **WebGPU**, else **CpuPainter**. WebGL2 renderer retired.
```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <version in YOUR Cargo.lock> --locked   # fresh lock today: 0.2.131
bash <rune checkout>/scripts/web-build.sh <package> --out target/web             # needs python3 >= 3.11
# serve the whole folder (incl. snippets/) on localhost or HTTPS, .wasm as application/wasm
```
Verified with the probe: release build OK; `app_bg.wasm` 21.2 MB raw / 8.44 MB gzip (no `wasm-opt`; try `--size`), plus `mermaid.wasm` 644 KB and `spell.wasm` 202 KB side modules. In headless Chromium the console said `rune: the page draws on the CPU (WebGPU adapter unavailable …)` and the screenshot showed the UI. Software WebGPU adapters (SwiftShader) are rejected, so CI cannot test the GPU path this way.

**Web traps**
1. **Mermaid is lazy on wasm: the first `try_render` fails.** `.expect()` on it panicked the whole app (`panicked at src/main.rs:47`). Use `render(..).unwrap_or_else(placeholder)`. The headless screenshot still showed the placeholder; whether it swaps in without further input was **not verified**, so test it in a real browser.
2. A wasm panic aborts the whole instance (`runepanic` event).
3. Not available or different on web: native threads/`blocking` reqwest, keyring, tray, global shortcuts. v0.12's HTTP layer (`reqwest` `blocking`) will not port as is (inference from its `Cargo.toml`, not compiled).

---

## 2. Bloodshot

Probe: `/tmp/bloodshot-probe` at `08436850f336bc2f2cce1b53e4ff482199887732` (2026-12-26). `0.1.0`-era, targets **Blood 0.0.23**, breaking changes expected. A film is a `.blood` program compiled to a native binary.

### 2.1 Linux status
- Official `linux-x86_64` support (`README.md`, `docs/setup.md:59` "Linux (headless)"). MetalRT is only the macOS accelerator; Linux uses CPU/WGSL via wgpu-native. Needs AVX2 and glibc 2.27+.
- The release CLI (`anoma.ly/release/bloodshot/cli/stable`, 0.1.1) is the **viewer** and updater (`docs/setup.md:237`). Films are built with `./scripts/bloodshot` from a **checkout**; add your film under `src/examples/`. I did not install the CLI.
- Linux gaps (`docs/setup.md:113`): nested compositions, mesh surface tracks, adjustment/matte layers, LUTs, pinned project fonts, optical glow, full SF Symbols.

### 2.2 Build recipe (verified, host untouched)
Ubuntu 24.04 lacks FFmpeg 8 and a C23 `#embed` clang, so use Docker (available to `leo`):
```sh
git clone https://github.com/anomalyco/bloodshot /home/leo/zack-v2-film/bloodshot   # any path outside zack-v2
docker run -d --name bs -v <checkout>:/bs archlinux:latest sleep infinity
docker exec bs pacman -Syu --noconfirm --needed base-devel clang shaderc util-linux ffmpeg wayland libxcb \
  libxkbcommon fontconfig harfbuzz freetype2 fribidi icu glu cairo libpng libexif zlib noto-fonts \
  ttf-dejavu ttf-liberation vulkan-swrast vulkan-icd-loader unzip git which curl
docker exec bs sh -c 'curl -fsSL -o /tmp/w.zip https://github.com/gfx-rs/wgpu-native/releases/download/v29.0.1.1/wgpu-linux-x86_64-release.zip && mkdir -p /opt/wgpu && unzip -qo /tmp/w.zip -d /opt/wgpu'
docker exec -w /bs -e WGPU_HOME=/opt/wgpu -e BLOODSHOT_TRACE=cpu bs sh -c '
  ./scripts/bloodshot setup &&                      # downloads Blood 0.0.23 into .toolchain/
  ./scripts/bloodshot verify copper_relay &&        # CLEAN (150 frames, 0 findings)
  ./scripts/bloodshot render copper_relay target/relay.mp4 &&
  ./scripts/bloodshot build celadon && ./target/celadon --still target/cup.png --at f57'
```
| Measured (1080p60, CPU) | Result |
|---|---|
| `copper_relay` 150 frames, 2D, 8x shutter | 66 s render (~2.2 fps) |
| composite film below, 120 frames, 3D emitter | 19.4 s (~6.1 fps) |
| `celadon` single path-traced still | 10 s wall (2m46s CPU) |

GPU: passing `--device /dev/dri` gave `Permission denied` and fell back to llvmpipe. A GPU would need `render` group access; not tested. VAAPI encode (`--backend vaapi`) is therefore also untested. Budget: at 2–6 fps a 60 s 1080p60 film takes about 10–30 min; heavy path tracing much longer. Iterate with `--still`, render once.

### 2.3 Composite: real Rune PNG + 3D motion + VO + master (verified)
Inputs: `target/in/ui.png` (a Rune `--snap --scale 2`), `target/in/vo.wav` (48 kHz stereo). File: `src/examples/flagship/uicomposite.blood`.
```blood
/// Rune PNG capture on a 3D card + voiceover + ducked music + master.
namespace bloodshot.uicomposite

priv fn v(x: f32, y: f32, z: f32) -> bloodshot.V3 { bloodshot.v3(x, y, z) }

@derive(Copy)
priv struct Rig { card: bloodshot.MeshId, ui_map: bloodshot.Map3D }

impl bloodshot.Painter for Rig {
    fn draw(r: Rig, sample: bloodshot.Sample, mut stage: bloodshot.Stage, mut view: ui.View<bloodshot.PreviewMsg>) {
        view.stack("root", ui.Box { w: ui.Sizing.Fill, h: ui.Sizing.Fill }) { mut _v =>
            let t = bloodshot.secs(sample.t_ns)
            let cam = bloodshot.Camera3D { eye: v(0.0, 0.0, 3.2), target: v(0.0, 0.0, 0.0), focus_distance: 3.2, fov_y_deg: 32.0 }
            stage.scene3d.begin(cam, bloodshot.Trace3D { spp: 4u32, bounces: 2u32, sample_key: .Some(7u64), environment: v(0.012, 0.014, 0.02) })
            // Pure emitter: the UI pixels keep their colour, no scene lights needed.
            stage.scene3d.instance(r.card, bloodshot.Transform3D {}.scaled(1.2, 1.46, 1.0).yaw(-0.55 + 0.45 * t), bloodshot.Material3D {
                albedo: v(0.0, 0.0, 0.0), base_ior: 1.0, emission: v(1.0, 1.0, 1.0), emissive_map: r.ui_map
            })
        }
    }
}

priv fn soundtrack() -> bloodshot.MixBounce needs { std.sys.Fs } fails { bloodshot.Error } {
    let voice = bloodshot.read_wav("target/in/vo.wav")?
    let score = audio.Score.new(audio.Groove.straight(120.0), audio.Key.d_minor(), bloodshot.ms(2000))
    score.pluck(audio.Rack.glass_fm_pluck(), 1u32, 1u32, "1...3...5.......", "7...6...5.......", 4)
    let mix = bloodshot.MixGraph.new(bloodshot.ms(2000), 48000u32)
    mix.add_voice(voice, bloodshot.ms(200), 0, bloodshot.ms(1400), 0.0)
    mix.add_music(score.bounce_raw(audio.KitBank.empty()), 0, 0, bloodshot.ms(2000), -9.0)
    mix.bounce_report()
}

priv fn film() -> bloodshot.Scene<Rig> needs { bloodshot.Host, std.sys.Fs } fails { bloodshot.Error } {
    let png = bloodshot.decode_image_rgba("target/in/ui.png")?
    let g = bloodshot.Geometry3D {}
    let rig = Rig { card: g.add(bloodshot.Mesh3D.panel()), ui_map: g.image(png.width, png.height, png.rgba.view_of())? }
    let mixed = soundtrack()?
    bloodshot.write_wav_i16("target/uicomposite.wav", mixed.buffer)?
    let seq = bloodshot.Seq.new()
    let _ = seq.beat("UI")
    seq.seek(bloodshot.ms(2000))
    bloodshot.Scene<Rig> {
        title: "UI composite", duration_ns: bloodshot.ms(2000), rig: move rig, geometry: move g
        spec: bloodshot.CanvasSpec.hd1080p60(), tl: seq.compile_timeline()?
        audio: [bloodshot.AudioClip.single("target/uicomposite.wav")]
    }
}

pub fn main() -> u8 {
    provide { bloodshot.FilmHost } {
        try { bloodshot.run_cli(film()?) } catch {
            e => { std.sys.Stdio.eprintln("uicomposite: ${e.detail}"); 1u8 }
        }
    }
}
```
```sh
# inside the container, in /bs
./scripts/bloodshot build uicomposite
./target/uicomposite --still target/comp.png --at f60
./scripts/bloodshot render uicomposite target/comp.mp4        # h264 1920x1080, 120 frames + AAC stereo
./scripts/bloodshot qa --audio target/uicomposite.wav
```
Result: the UI capture appeared correctly on the rotating 3D card, text legible; master measured **-16.50 LUFS, -9.74 dBTP**. QA reported `FAIL` on one item, `sof_chop=true`: the music starts abruptly at sample 0. Give the bed a lead-in or fade. My test VO was a synthetic tone, not speech.

- **VO source:** `espeak-ng` exists on the host (robotic; fine as a timing stand-in): `espeak-ng -v en-us -w raw.wav "…" && ffmpeg -i raw.wav -ar 48000 -ac 2 -c:a pcm_s16le vo.wav` (verified). Get a human or better TTS track for the final.
- **Colour:** the UI looks dimmer than the source PNG (scene tone mapping). Raise `emission` or set exposure/grade and compare; or draw flat with `Scene.images: [ImageSpec{slot:1,path}]` + `Stage.image(1, rect, alpha)` (`src/stage/frame.blood:411`), not tested here.
- APIs: `decode_image_rgba` (`src/host/io/media.blood:15`), `Geometry3D.image` (`src/geometry/mesh/mesh3d.blood:61`), `MixGraph.new/add_voice/add_music/bounce_report` (`src/audio/mix.blood:38,80,92,309`; default target -16.5 LUFS / -1.6 dBTP). `add_voice` ducks music.
- Animated UI: render Rune with `--video`, then use `VideoSource.plate` or `project` CLI (`skills/bloodshot/references/footage.md`); not tested.
- Authoring guide for agents: `skills/bloodshot/SKILL.md` and `references/`.

**Fallback** if Bloodshot blocks: `rune --script … --video clip.mp4 --fps 60` per scene, then ffmpeg for concat, `sidechaincompress` ducking and two-pass `loudnorm`. No 3D, but no Blood toolchain.

---

## 3. tear (Rust)

Repo `anomalyco/tear`, HEAD `799f341c` (2026-12-26), tag `v0.4.0` = `5826b5cf`. Crates: `tear-pbt` (properties, `cargo test`), `tear-host` (model tests, run by the `tear` CLI). `/home/leo/lestack/vendor/tear/SKILL.md` covers the workflow; its examples are TypeScript.

```toml
[dependencies]        # only for a model-test host binary
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tear-host = { git = "https://github.com/anomalyco/tear", tag = "v0.4.0" }

[dev-dependencies]
tear-pbt = { git = "https://github.com/anomalyco/tear", tag = "v0.4.0" }
```
Code under test (`src/lib.rs`):
```rust
/// Bounded undo-less counter; `bug` plants a stale reset.
pub struct Counter { pub count: u64, pub cap: u64, pub bug: bool }

impl Counter {
    pub fn inc(&mut self) -> u64 { self.count = (self.count + 1).min(self.cap); self.count }
    pub fn reset(&mut self) -> u64 { if !(self.bug && self.count >= 2) { self.count = 0; } self.count }
}
```
### 3.1 Property + in-process stateful test (`tests/props.rs`, verified)
```rust
use tear_pbt::prelude::*;
use tp::Counter;

#[tear_pbt::test]
fn sort_is_idempotent(xs: Vec<i32>) {
    let mut once = xs.clone();
    once.sort();
    let mut twice = once.clone();
    twice.sort();
    assert_eq!(once, twice);
}

/// Stateful: a generated sequence of ops against one instance, invariants after every step.
#[tear_pbt::test]
fn counter_ops() {
    property(gens::vec(gens::i32_range(0..=3), 0..=20), |_cx, ops| {
        let mut c = Counter { count: 0, cap: 4, bug: std::env::var_os("PLANT").is_some() };
        for op in ops {
            if op == 0 {
                assert_eq!(c.reset(), 0, "reset must zero");
            } else {
                let before = c.count;
                assert_eq!(c.inc(), (before + 1).min(c.cap));
            }
            assert!(c.count <= c.cap);
        }
    })
    .check();
}
```
`cargo test`: 2 passed. `PLANT=1 cargo test counter_ops`: failed with `reset must zero`, shrunk, saved to `.tear-failures/` and printed `PBT_REPLAY=tpbt2_…`. Add `.tear-failures/` to `.gitignore`. In Rust 2024 use `gens::`, not `gen::`; discard inputs with `assume!(…)`.

### 3.2 Model test with `tear-host` (`src/bin/model.rs`, verified)
There is no in-process Rust model runner: the binary serves a host and `tear test` drives it.
```rust
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{
    expect_eq, serve_tests, Choice, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World,
};

use tp::Counter;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Action {
    Increment,
    Reset,
}

#[derive(Clone, Debug, Default, Serialize)]
struct CounterState {
    count: u64,
}

struct CounterHost;

impl Host for CounterHost {
    type App = Counter;
    type Action = Action;
    type Reply = u64;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<Counter, Failure> {
        Ok(Counter { count: 0, cap: 4, bug: ctx.bug.as_deref() == Some("stale-reset") })
    }

    fn act(&self, app: &mut Counter, action: Action, _ctx: &HostCtx) -> Result<u64, Failure> {
        Ok(match action { Action::Increment => app.inc(), Action::Reset => app.reset() })
    }

    fn observe(&self, app: &Counter, _ctx: &HostCtx) -> Option<Value> {
        Some(json!({ "count": app.count, "cap": app.cap }))
    }
}

struct CounterTest;

impl Test for CounterTest {
    type State = CounterState;
    type Action = Action;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "counter".to_owned(),
            description: Some("a bounded counter".to_owned()),
            max_steps: Some(12),
            bug: Some("stale-reset".to_owned()),
            services: None,
            hosts: vec!["counter".to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: None,
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host("counter", CounterHost)
    }

    fn state(&self) -> CounterState {
        CounterState::default()
    }

    fn choices(&self, _w: &World<'_, CounterState>) -> Vec<Choice<Action>> {
        vec![
            Choice::exact(Action::Increment).weight(3),
            Choice::exact(Action::Reset),
        ]
    }

    fn act(&self, w: &mut World<'_, CounterState>, action: Action) -> Result<(), Failure> {
        if matches!(action, Action::Increment) {
            w.state.count = (w.state.count + 1).min(4);
        } else {
            w.state.count = 0;
        }
        w.send("counter", action);
        Ok(())
    }

    fn reply(
        &self,
        w: &mut World<'_, CounterState>,
        _sent: &Sent,
        reply: Value,
    ) -> Result<(), Failure> {
        let count: u64 = serde_json::from_value(reply)
            .map_err(|e| Failure::assert("reply", format!("the counter's reply isn't a count: {e}")))?;
        expect_eq!("reply", count, w.state.count);
        Ok(())
    }

    fn check(&self, w: &World<'_, CounterState>) -> Result<(), Failure> {
        let app = w.app::<Counter>("counter");
        expect_eq!("count-agrees", app.count, w.state.count);
        Ok(())
    }
}

fn main() {
    if let Err(err) = serve_tests(vec![Box::new(CounterTest)]) {
        eprintln!("counter-host: {err}");
        std::process::exit(1);
    }
}
```
```sh
cargo install --git https://github.com/anomalyco/tear --tag v0.4.0 tear-cli   # I built the same crate from a checkout
cargo build --bin model
tear test --host ./target/debug/model --runs 200              # PASS 200/200 (2400 steps)
tear test --host ./target/debug/model --runs 200 --plant-bug  # FAIL, shrunk 10 -> 3 steps, prints tpbt1_ replay token
```
(The `cargo install --git` line itself was not run.) Use `choices`/`check`/`reply` as above for Zack sync, vault and task state; name every assertion.

---

## 4. Not verified
Real windowed run (no display used); native GPU rendering; WebGPU path; mermaid swap-in on web; `rune-kit` components; native notification delivery; popup menu at runtime; macOS/Windows; Bloodshot GPU encode and standalone CLI.
