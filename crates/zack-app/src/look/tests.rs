//! What must hold for every look: ready, written by a person, or pasted from a stranger.
use super::color::{contrast as ratio, encode, over, worst};
use super::file::{LONGEST, read, set, write};
use super::paint::surfaces;
use super::shelf::{Change, OWN, Shelf, like};
use super::*;

const BEHIND: [Behind; 4] = [
    Behind::Mac,
    Behind::Acrylic,
    Behind::Blur,
    Behind::Picture { low: 60, high: 200 },
];
/// Glass and contrast.
const DIALS: [(u8, u8); 9] = [
    (1, 50),
    (5, 0),
    (25, 100),
    (50, 50),
    (60, 50),
    (75, 0),
    (100, 50),
    (100, 100),
    (100, 0),
];

fn look(id: &str) -> Look {
    let c = Shelf::ready().find(id).unwrap();
    Look::new(Theme::Dark, Accent::Steel).with(c)
}
/// Every ready look, system and strength, with the five accents, its own one and hard ones.
fn each(mut f: impl FnMut(&Tokens, Behind, String)) {
    let hard = ["#ffff00", "#000000", "#ffffff"].map(|x| Accent::parse(x).unwrap());
    for behind in BEHIND {
        for c in Shelf::ready().all() {
            let own = c.dials().accent;
            for accent in Accent::ALL.into_iter().chain(hard).chain(own) {
                for (glass, contrast) in DIALS {
                    let mut l = look(&c.id).with_accent(accent).with_glass(glass);
                    l = l.with_contrast(contrast);
                    l.lay_on(behind);
                    l.show(Some(behind));
                    let name = format!("{behind:?} {} {accent:?} {glass} {contrast}", c.id);
                    f(&l, behind, name);
                }
            }
        }
    }
}
fn inks(t: &Tokens) -> [Color; 8] {
    [
        t.ink,
        t.ink2,
        t.ink3,
        t.needs.ink,
        t.working.ink,
        t.blocked.ink,
        t.done.ink,
        t.accent.ink,
    ]
}
/// Text at 4.5:1, glyphs at 3:1, white on the main button at 4.5:1.
fn reads(t: &Tokens, behind: Behind, name: &str) {
    let g = surfaces(t, behind);
    for ink in inks(t) {
        let c = worst(ink, &g);
        assert!(c >= 4.5, "{name}: {ink:?} {c}");
    }
    for glyph in [
        t.idle,
        t.accent.mark,
        t.needs.glyph,
        t.working.glyph,
        t.blocked.glyph,
        t.done.glyph,
    ] {
        let c = worst(glyph, &g);
        assert!(c >= 3.0, "{name}: {glyph:?} {c}");
    }
    for solid in [t.accent.solid, t.accent.hover] {
        for ink in [t.on, over(t.on2, solid)] {
            let c = ratio(ink, solid);
            assert!(c >= 4.5, "{name}: button {solid:?} {c}");
        }
    }
}

#[test]
fn text_on_glass_reads_over_any_wallpaper() {
    each(|t, behind, name| reads(t, behind, &name));
}

/// The span is only a corner. Grey, red and blue wallpapers lie between them.
#[test]
fn what_lies_between_black_and_white_is_no_worse() {
    each(|t, behind, name| {
        let [low, high] = behind.span(t.theme.is_dark());
        for wall in [0x808080, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x00FFFF] {
            let end = readable_mix(low, high, Color::srgb(wall));
            let w = over(t.ground.map_or(t.canvas, |g| g[0]), end);
            for g in [w, over(t.panel, w)] {
                for ink in inks(t) {
                    let c = ratio(ink, g);
                    assert!(c >= 4.5, "{name} on {wall:06x}: {c}");
                }
            }
        }
    });
}
/// `wall` squeezed into the span of a material.
fn readable_mix(low: Color, high: Color, wall: Color) -> Color {
    let ch = |l: f32, h: f32, w: f32| {
        let (l, h) = (encode(l), encode(h));
        ((l + (h - l) * encode(w)) * 255.0).round() as u8
    };
    Color::srgb_u8(
        ch(low.r, high.r, wall.r),
        ch(low.g, high.g, wall.g),
        ch(low.b, high.b, wall.b),
    )
}
/// Orange means "somebody needs you", so it has to stay a strong orange.
#[test]
fn orange_stays_orange_on_glass() {
    each(|t, _, name| {
        let solid = Tokens::new(t.theme, Accent::Steel).needs;
        let turn = |a: Color, b: Color| {
            let d = (hue(a) - hue(b)).abs();
            d.min(360.0 - d)
        };
        assert!(turn(t.needs.glyph, solid.glyph) < 8.0, "{name}");
        assert!(turn(t.needs.ink, solid.ink) < 8.0, "{name}");
        for (c, least) in [(t.needs.glyph, 0.5), (t.needs.ink, 0.33)] {
            let vivid = 1.0 - encode(c.b) / encode(c.r);
            assert!(vivid > least, "{name}: {c:?} is pale ({vivid})");
        }
    });
}
/// "At risk" and "Off track" are read by their colour too, at every strength.
#[test]
fn status_colours_stay_colours_on_glass() {
    let strong = |c: Color| {
        let all = [encode(c.r), encode(c.g), encode(c.b)];
        1.0 - all.iter().fold(1.0, |a: f32, b| a.min(*b)) / all.iter().fold(0.0, |a, b| b.max(a))
    };
    each(|t, _, name| {
        let s = Tokens::new(t.theme, Accent::Steel);
        for (now, solid) in [
            (t.needs, s.needs),
            (t.working, s.working),
            (t.blocked, s.blocked),
            (t.done, s.done),
        ] {
            for (now, solid) in [(now.ink, solid.ink), (now.glyph, solid.glyph)] {
                let kept = strong(now) / strong(solid);
                assert!(kept > 0.6, "{name}: {solid:?} became {now:?}, {kept}");
            }
        }
    });
}
/// A meaning colour gives up lightness, never its hue.
#[test]
fn meanings_stay_apart_on_glass() {
    each(|t, _, name| {
        let hues = [t.needs, t.working, t.done].map(|s| hue(s.ink));
        for (a, b) in [(0, 1), (1, 2), (0, 2)] {
            let d = (hues[a] - hues[b]).abs();
            assert!(d.min(360.0 - d) > 12.0, "{name}: {hues:?}");
        }
        // The same hue: blocked is the quiet one of the two.
        let spread = |c: Color| {
            let all = [encode(c.r), encode(c.g), encode(c.b)];
            all.iter().fold(0.0, |a: f32, b| a.max(*b))
                - all.iter().fold(1.0, |a: f32, b| a.min(*b))
        };
        let (quiet, loud) = (spread(t.blocked.ink), spread(t.working.ink));
        assert!(quiet < 0.85 * loud, "{name}: {quiet} next to {loud}");
        let solid = spread(Tokens::new(t.theme, Accent::Steel).blocked.ink);
        assert!(quiet > 0.9 * solid, "{name}: {quiet}, solid {solid}");
    });
}
fn hue(c: Color) -> f32 {
    let (r, g, b) = (encode(c.r), encode(c.g), encode(c.b));
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    assert!(hi - lo > 0.05, "a grey has no meaning: {c:?}");
    let h = if hi == r {
        (g - b) / (hi - lo)
    } else if hi == g {
        2.0 + (b - r) / (hi - lo)
    } else {
        4.0 + (r - g) / (hi - lo)
    };
    (h * 60.0).rem_euclid(360.0)
}

#[test]
fn solid_is_the_table_value_for_value() {
    for behind in BEHIND {
        for theme in Theme::ALL {
            for accent in Accent::ALL {
                let table = format!("{:?}", Tokens::new(theme, accent));
                // At 0 even a system that could show glass changes nothing.
                let mut look = Look::new(theme, accent).with_glass(0);
                look.lay_on(behind);
                look.show(Some(behind));
                assert_eq!(format!("{:?}", *look), table);
                // And neither does a strength the system cannot show.
                let look = look.with_glass(100);
                look.show(None);
                assert_eq!(format!("{:?}", *look), table);
                // Contrast goes away and comes back.
                let look = look.with_contrast(90).with_contrast(NORMAL);
                assert_eq!(format!("{:?}", *look), table);
                assert_eq!(look.r(8.0), 8.0);
            }
        }
    }
}

#[test]
fn a_look_survives_the_settings_and_broken_ones_harm_nothing() {
    let shelf = Shelf::ready();
    let find = |id: &str| shelf.find(id);
    let base = Look::new(Theme::Dark, Accent::Steel);
    let light = Look::new(Theme::Light, Accent::Cobalt).with_glass(35);
    assert_eq!(light.text(), "light cobalt light:35\n");
    let back = base.parse(&light.text(), find);
    assert_eq!(back.seeds, light.seeds);
    // Another look has its own strength, and the way back finds the old one.
    assert_eq!(back.with(find("dark").unwrap()).seeds.glass, 0);
    let there = back.with(find("glass").unwrap());
    assert_eq!(
        there.seeds.accent,
        Accent::Cobalt,
        "the first four share one"
    );
    assert_eq!(there.with(find("light").unwrap()).seeds.glass, 35);

    // The others have an accent of their own, and turning it stays with them.
    let evening = there.with(find("evening").unwrap());
    let own = evening.seeds.accent;
    assert_ne!(own, Accent::Cobalt);
    let red = Accent::parse("#aa2233").unwrap();
    let evening = evening.with_accent(red).with_contrast(80);
    assert_eq!(
        evening.text(),
        "evening cobalt evening:0:80:#aa2233 light:35\n"
    );
    let back = base.parse(&evening.text(), find);
    assert_eq!(back.seeds, evening.seeds);
    assert_eq!(
        back.with(find("dark").unwrap()).seeds.accent,
        Accent::Cobalt
    );
    // Turned back to how it was made, nothing is left to remember.
    let plain = evening.with_accent(own).with_contrast(45);
    assert_eq!(plain.text(), "evening cobalt light:35\n");

    // The file of an older version, and nonsense.
    assert_eq!(base.parse("glass ember", find).seeds.theme, Theme::Glass);
    for text in [
        "",
        "x",
        "dark steel dark:",
        "dark steel dark:999 :: a:b own/x:3",
    ] {
        assert_eq!(base.parse(text, find).seeds, base.seeds, "{text}");
    }
}

#[test]
fn ready_looks_are_all_there_and_the_glass_one_is_first() {
    let shelf = Shelf::ready();
    let ids: Vec<_> = shelf.all().map(|c| c.id.as_str()).collect();
    let all = [
        "glass", "light", "dark", "black", "evening", "forest", "nocturne", "paper", "frost",
        "blossom",
    ];
    assert_eq!(ids, all);
}

#[test]
fn a_file_says_the_same_after_it_was_written() {
    for c in Shelf::ready().all() {
        let l = look(&c.id);
        let text = l.file();
        assert_eq!(read(&text).unwrap(), l.sheet(), "{text}");
        assert!(text.len() < LONGEST / 2);
        // Every single colour in it is a comment. Without the sign it is still a look.
        let open = text.replace("\n# ", "\n");
        let open = &open[open.find("[colors]").unwrap()..];
        let top = &text[..text.find("[colors]").unwrap()];
        let all = read(&format!("{top}{open}")).unwrap();
        assert_eq!(all.colors.len(), 31);
    }
}

#[test]
fn a_mistake_names_its_line() {
    let good = "name = \"Rain\"\nmode = \"dark\"\nground = \"#101418\"\n";
    assert!(read(good).is_ok());
    for (more, line, says) in [
        ("acent = \"#123456\"", 4, "maybe accent?"),
        ("\n\nglass = 101", 6, "0 to 100"),
        ("corners = -1", 4, "0 to 200"),
        ("glass = \"60\"", 4, "0 to 100"),
        ("tint = \"blue\"", 4, "needs a colour"),
        ("tint = \"#12345\"", 4, "needs a colour"),
        ("tint = \"#12", 4, "at each end"),
        ("tint = #123456", 4, "in quotes"),
        ("mode = \"light\"", 4, "twice"),
        ("just words", 4, "name = value"),
        ("[picture]", 4, "[colors]"),
        ("[colors]\nink = \"#fff\"\ninkk = \"#fff\"", 6, "maybe ink?"),
        ("picture = \"/etc/passwd\"", 4, "there is no picture"),
    ] {
        let p = read(&format!("{good}{more}\n")).unwrap_err();
        assert_eq!(p.line, line, "{more}: {p}");
        assert!(p.to_string().contains(says), "{more}: {p}");
    }
    for (text, says) in [
        ("", "name is missing"),
        ("name = \"a\"", "mode is missing"),
        ("name = \"a\"\nmode = \"light\"", "ground is missing"),
    ] {
        assert!(read(text).unwrap_err().to_string().contains(says));
    }
    // Windows line ends, a mark at the start, comments and single quotes are fine.
    let odd = "\u{feff}name = 'It'\r\nmode = \"light\" # why # not\r\n ground=\"#FFF\"\r\n";
    assert_eq!(read(odd).unwrap().name, "It");
}

#[test]
fn one_value_changes_and_the_comments_stay() {
    let text = "# mine\nname = \"A\"\nglass = 3 # a # b\r\n[colors]\n# glass = 1\nink = \"#fff\"";
    let next = set(text, "glass", "70");
    assert_eq!(next, text.replace("glass = 3 # a", "glass = 70  # a"));
    let next = set(&next, "contrast", "20");
    assert!(next.contains("\r\ncontrast = 20\n\n[colors]\n"), "{next}");
    assert_eq!(
        set("name = \"A\"", "glass", "1"),
        "name = \"A\"\nglass = 1\n"
    );
}

/// Numbers that look random and are the same on every machine.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn color(&mut self) -> String {
        match self.roll(8) {
            0 => "#000000".into(),
            1 => "#ffffff".into(),
            _ => format!("#{:06x}", self.roll(1 << 24)),
        }
    }
}

/// Whatever somebody writes into the eight values, the look can be read, solid and as glass.
#[test]
fn any_eight_values_make_a_readable_look() {
    let mut d = Dice(0x5EED);
    for n in 0..400 {
        let mode = ["dark", "light"][d.roll(2)];
        let text = format!(
            "name = \"x\"\nmode = \"{mode}\"\nground = \"{}\"\ntint = \"{}\"\naccent = \"{}\"\nglass = {}\ncontrast = {}\ncorners = {}\n[colors]\npanel = \"{}\"\nhover = \"{}40\"\n",
            d.color(),
            d.color(),
            d.color(),
            d.roll(101),
            d.roll(101),
            d.roll(201),
            d.color(),
            d.color(),
        );
        // Half of them without colours of their own: there the promise holds for every surface.
        let text = if n % 2 == 0 {
            text.split("[colors]").next().unwrap().to_string()
        } else {
            text
        };
        let sheet = read(&text).unwrap();
        let c = Choice {
            id: "own/x".into(),
            name: "x".into(),
            from: Source::Sheet(Rc::new(sheet)),
        };
        let mut l = Look::new(Theme::Dark, Accent::Steel).with(c);
        for behind in BEHIND {
            l.lay_on(behind);
            for on in [None, Some(behind)] {
                l.show(on);
                if n % 2 == 0 {
                    reads(&l, behind, &text);
                }
                assert!(
                    l.real || l.canvas.a == 1.0,
                    "a hole in a solid window: {text}"
                );
            }
        }
        assert_eq!(read(&l.file()).unwrap(), l.sheet());
    }
}

/// People paste looks from strangers. Whatever comes, it is refused or it is a look.
#[test]
fn hostile_files_are_refused_or_harmless() {
    let mut d = Dice(0xBAD);
    let good = look("evening").file();
    let bits = [
        "\"",
        "'",
        "#",
        "=",
        "[colors]",
        "[[",
        "]]",
        "\n",
        "\r",
        "\0",
        "\u{202e}",
        "\u{200b}",
        "\\u0000",
        "999999999999999999999",
        "-1",
        "1e9",
        "nan",
        "name",
        "ground",
        "\"\"\"",
        "{",
        "😀",
        "../../x",
        "file:///etc/passwd",
        "<script>",
        "#ffffffff",
        "\u{feff}",
        "glass = 100",
        "true",
    ];
    let mut taken = 0;
    for _ in 0..4000 {
        let mut text = good.clone();
        for _ in 0..=d.roll(4) {
            let mut at = d.roll(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            match d.roll(3) {
                0 => text.insert_str(at, bits[d.roll(bits.len())]),
                1 => text.truncate(at.max(1)),
                _ => {
                    text.remove(at);
                }
            }
        }
        match read(&text) {
            Ok(s) => {
                taken += 1;
                assert!(s.glass <= 100 && s.contrast <= 100 && s.corners <= 200);
                assert!(s.name.chars().count() <= 40 && !s.name.chars().any(char::is_control));
                // Written down again it holds nothing that was not a value.
                let l = Look::new(Theme::Dark, Accent::Steel);
                let clean = write(&s, &l);
                assert_eq!(read(&clean).unwrap(), s);
            }
            Err(p) => {
                assert!(p.line <= text.lines().count());
                assert!(
                    p.text.len() < 160 && !p.text.chars().any(char::is_control),
                    "{p}"
                );
            }
        }
    }
    assert!(taken > 100, "the dice only made nonsense");
    assert!(read(&"#\n".repeat(LONGEST)).is_err());
    for name in [
        "",
        " ",
        "a\u{202e}b",
        "a\tb",
        "<b>",
        "/etc",
        &"x".repeat(41),
    ] {
        let text = format!("name = \"{name}\"\nmode = \"dark\"\nground = \"#000\"");
        assert!(read(&text).is_err(), "{name:?}");
    }
}

#[test]
fn a_colour_in_the_file_wins_and_a_faint_one_is_named() {
    let text = "name = \"x\"\nmode = \"dark\"\nground = \"#101418\"\n[colors]\nink3 = \"#333333\"\nneeds = \"#0000ff\"\n";
    let sheet = |t: &str| Source::Sheet(Rc::new(read(t).unwrap()));
    let c = |t: &str| Choice {
        id: "own/x".into(),
        name: "x".into(),
        from: sheet(t),
    };
    let base = Look::new(Theme::Dark, Accent::Steel);
    let l = base.with(c(text));
    assert_eq!(l.ink3, Color::srgb(0x333333));
    let (name, ratio) = l.faint().unwrap();
    assert!((name == "ink3" || name == "needs") && ratio < 4.5);
    // Blue as "needs you" would say something else. It only gets darker.
    let turn = (hue(l.needs.ink) - hue(Tokens::new(Theme::Dark, Accent::Steel).needs.ink)).abs();
    assert!(turn < 8.0, "{turn}");
    // A light panel in a dark look: text follows it.
    let l = base.with(c(&text
        .split("ink3")
        .next()
        .unwrap()
        .replace("[colors]", "[colors]\nelevated = \"#e0e0e0\"")));
    assert_eq!(l.elevated, Color::srgb(0xE0E0E0));
}

#[test]
fn saved_files_arrive_and_broken_ones_keep_the_old_look() {
    let dir = std::env::temp_dir().join(format!("zack-looks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut shelf = Shelf::open(dir.clone());
    assert!(shelf.read().is_empty(), "no folder yet");
    let text = look("evening").file();
    let a = shelf.add("Rainy night, Tokyo!", &text).unwrap();
    assert_eq!(a.id, format!("{OWN}rainy-night-tokyo"));
    assert_eq!(
        shelf.add("Rainy night Tokyo", &text).unwrap().id,
        "own/rainy-night-tokyo-2"
    );
    assert!(shelf.read().is_empty(), "what the app wrote is no news");
    assert_eq!(shelf.all().count(), 12);

    let file = shelf.path(&a.id).unwrap();
    std::fs::write(&file, set(&text, "glass", "70")).unwrap();
    let news = shelf.read();
    assert!(matches!(&news[..], [Change::Saved(c)] if c.dials().glass == 70));
    std::fs::write(&file, set(&text, "glass", "7000")).unwrap();
    let news = shelf.read();
    assert!(
        matches!(&news[..], [Change::Broken(stem, p)] if stem == "rainy-night-tokyo" && p.line > 0)
    );
    assert_eq!(shelf.find(&a.id).unwrap().dials().glass, 70);
    assert_eq!(shelf.broken.len(), 1);
    std::fs::write(&file, &text).unwrap();
    assert!(matches!(&shelf.read()[..], [Change::Saved(_)]));
    assert!(shelf.broken.is_empty());

    // Somebody else's file, a folder and a name that is no name.
    std::fs::write(dir.join("new-one.toml"), &text).unwrap();
    std::fs::write(dir.join("two words.toml"), &text).unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    std::fs::create_dir(dir.join("folder.toml")).unwrap();
    let news = shelf.read();
    assert_eq!(news.len(), 2, "{news:?}");
    std::fs::remove_file(&file).unwrap();
    shelf.read();
    assert!(shelf.find(&a.id).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file started from one of the first four looks like it.
#[test]
fn a_copy_of_a_table_comes_close() {
    for theme in [Theme::Light, Theme::Dark, Theme::Black] {
        let table = Tokens::new(theme, Accent::Steel);
        let c = Choice {
            id: "own/x".into(),
            name: "x".into(),
            from: Source::Sheet(Rc::new(like(theme))),
        };
        let made = Look::new(theme, Accent::Steel).with(c);
        for (a, b) in [
            (table.canvas, made.canvas),
            (table.panel, made.panel),
            (table.elevated, made.elevated),
            (table.overlay, made.overlay),
            (table.ink, made.ink),
            (table.ink2, made.ink2),
            (table.ink3, made.ink3),
            (table.thumb, made.thumb),
        ] {
            for (x, y) in [(a.r, b.r), (a.g, b.g), (a.b, b.b)] {
                let far = (encode(x) - encode(y)).abs() * 255.0;
                assert!(far <= 13.0, "{theme:?}: {} {}", file::hex(a), file::hex(b));
            }
        }
    }
}
