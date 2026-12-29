// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::json;
use usrdeck_core::draw::Shape;

use super::*;
use crate::equalizer::Paint;
use crate::pen::tests::save;
use crate::pen::{Pen, area};
use crate::player::cover_behind;
use crate::player::scene::{Art, Change, Scene};

const PIXELS: u32 = 320;

fn file(paint: impl Fn(f32, f32) -> [u8; 4]) -> Vec<u8> {
    let picture = RgbaImage::from_fn(PIXELS, PIXELS, |x, y| {
        let at = |pixel: u32| pixel as f32 / PIXELS as f32;
        Rgba(paint(at(x), at(y)))
    });
    let mut file = Cursor::new(Vec::new());
    picture.write_to(&mut file, ImageFormat::Png).unwrap();
    file.into_inner()
}

fn mix(from: [u8; 3], to: [u8; 3], part: f32) -> [u8; 4] {
    let of = |at: usize| {
        let (from, to) = (f32::from(from[at]), f32::from(to[at]));
        (from + (to - from) * part.clamp(0.0, 1.0)) as u8
    };
    [of(0), of(1), of(2), 255]
}

fn is_in(x: f32, y: f32, at: (f32, f32), size: f32) -> bool {
    (x - at.0).hypot(y - at.1) < size
}

/// A sun over the sea.
fn colorful_cover() -> Vec<u8> {
    file(|x, y| match y {
        _ if is_in(x, y, (0.6, 0.45), 0.2) => [255, 122, 40, 255],
        y if y < 0.62 => mix([18, 60, 110], [30, 170, 190], y / 0.62),
        _ => mix([150, 20, 90], [70, 8, 50], (y - 0.62) / 0.38),
    })
}

fn dark_cover() -> Vec<u8> {
    file(|x, y| match is_in(x, y, (0.5, 0.5), 0.3) {
        true => mix([14, 12, 58], [8, 7, 34], y),
        false => mix([6, 6, 9], [3, 3, 4], y),
    })
}

fn bright_cover() -> Vec<u8> {
    file(|x, y| match is_in(x, y, (0.35, 0.6), 0.3) {
        true => [255, 226, 214, 255],
        false => mix([250, 250, 250], [226, 240, 252], x),
    })
}

/// An old photo, with the slightest tint.
fn gray_cover() -> Vec<u8> {
    file(|x, y| match is_in(x, y, (0.5, 0.4), 0.25) {
        true => mix([214, 211, 206], [120, 118, 114], y),
        false => mix([12, 12, 12], [70, 69, 67], x),
    })
}

fn spot_cover() -> Vec<u8> {
    file(|x, y| match is_in(x, y, (0.8, 0.2), 0.05) {
        true => [225, 30, 45, 255],
        false => [32, 32, 33, 255],
    })
}

fn half_cover() -> Vec<u8> {
    file(|x, _| match x < 0.5 {
        true => [40, 180, 90, 255],
        false => [230, 20, 20, 0],
    })
}

fn tones(file: &[u8]) -> Tones {
    Tones::of_picture(file).unwrap()
}

/// Around the color wheel, from 0 to 360, for the first, middle and last step.
fn hues(tones: &Tones) -> [f32; 3] {
    [0, STEPS / 2, STEPS - 1].map(|step| {
        let [_, a, b] = to_lab(tones.0[step]);
        b.atan2(a).to_degrees().rem_euclid(360.0)
    })
}

fn is_gray(tones: &Tones) -> bool {
    tones.0.iter().all(|color| colorful(to_lab(*color)) < 0.01)
}

#[test]
fn a_colorful_cover_gives_its_own_colors() {
    let found = hues(&tones(&colorful_cover()));
    // The ground is a dark pink, the sun is orange, the sea is a greenish blue.
    for wanted in [350.0, 50.0, 220.0] {
        let is_near = |hue: &f32| {
            let away = (hue - wanted).abs();
            away.min(360.0 - away) < 25.0
        };
        assert!(found.iter().any(is_near), "{wanted} in {found:?}");
    }
}

#[test]
fn all_colors_can_be_seen_and_none_glares() {
    let covers = [
        colorful_cover(),
        dark_cover(),
        bright_cover(),
        gray_cover(),
        spot_cover(),
        half_cover(),
    ];
    let all = covers.iter().map(|file| tones(file));
    for (number, tones) in all.chain([Tones::of_dj()]).enumerate() {
        for color in *tones.0 {
            let lab = to_lab(color);
            assert!((0.64..0.8).contains(&lab[0]), "{number}: {color:?}");
            assert!(colorful(lab) < VIVID.1 + 0.02, "{number}: {color:?}");
        }
        // Soft, so no step is to be seen.
        for pair in tones.0.windows(2) {
            let step = pair[0].iter().zip(pair[1]);
            let step = step.map(|(one, two)| one.abs_diff(two)).max();
            assert!(step < Some(24), "{number}: {pair:?}");
        }
    }
}

#[test]
fn only_real_colors_count() {
    assert!(is_gray(&tones(&gray_cover())));
    assert!(is_gray(&tones(&file(|_, _| [0, 0, 0, 255]))));
    assert!(is_gray(&tones(&file(|_, _| [255; 4]))));
    let all_in = |file: &[u8], from: f32, to: f32| {
        let hues = hues(&tones(file));
        let is_in = hues.iter().all(|hue| (from..to).contains(hue));
        assert!(is_in, "{hues:?} between {from} and {to}");
    };
    // Dark blue stays blue.
    all_in(&dark_cover(), 255.0, 300.0);
    // The spot has less than a hundredth of the picture.
    all_in(&spot_cover(), 5.0, 40.0);
    // What cannot be seen has a color, too, but nobody knows it.
    all_in(&half_cover(), 130.0, 170.0);
    assert_eq!(Tones::of_picture(&file(|_, _| [200, 0, 0, 0])), None);
    assert_eq!(Tones::of_picture(b"\x89PNG\r\n\x1a\n and no more"), None);
}

#[test]
fn the_next_colors_glide() {
    let (one, two) = (tones(&colorful_cover()), tones(&gray_cover()));
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let mut glide = Glide::default();
    glide.update(Some(one.clone()), start);
    assert!(glide.leaving(start).is_none(), "the first are simply there");
    glide.update(Some(two.clone()), after(1000));
    assert_eq!(glide.leaving(after(1250)), Some((Some(&one), 0.5)));
    // The same again changes nothing.
    glide.update(Some(two.clone()), after(1250));
    assert_eq!(glide.leaving(after(1250)), Some((Some(&one), 0.5)));
    assert_eq!(glide.leaving(after(1500)), None);
    glide.update(None, after(3000));
    assert_eq!(glide.leaving(after(3000)), Some((Some(&two), 0.0)));
    assert_eq!(glide.tones(), None);
}

fn alpha(color: &str) -> f32 {
    let end = color.len() - 2;
    f32::from(u8::from_str_radix(&color[end..], 16).unwrap()) / 255.0
}

/// Both layers together are as strong as one, or the bars would blink with every song.
#[test]
fn a_glide_does_not_get_weaker() {
    let start = Instant::now();
    let mut glide = Glide::default();
    glide.update(Some(tones(&colorful_cover())), start);
    glide.update(Some(tones(&gray_cover())), start);
    for behind in [false, true] {
        for millis in [0, 100, 250, 400, 499, 600] {
            let mut pen = Pen::new(200, 100);
            let at = area(0.0, 0.0, 200.0, 100.0);
            let paint = Paint::new(&json!({"eq_color": "cover"}));
            let now = start + Duration::from_millis(millis);
            paint.draw_with(&mut pen, at, &[1.0; 48], &glide, behind, now);
            let mut rest = 1.0;
            let mut count = 0;
            for shape in pen.finish().shapes {
                let Shape::Box { area, color, .. } = shape else {
                    panic!("only boxes");
                };
                if area.x < 5.0 {
                    rest *= 1.0 - alpha(&color);
                    count += 1;
                }
            }
            assert_eq!(count, if millis < 500 { 2 } else { 1 });
            let wanted = if behind { 0.35 } else { 1.0 };
            assert!((1.0 - rest - wanted).abs() < 0.01, "{millis}: {rest}");
        }
    }
}

/// With `USRDECK_PREVIEW`: what it looks like on a key, in a widget and behind the whole strip.
#[test]
fn covers_and_their_bars() {
    let bands = crate::spectrum::tests::music().bands;
    let folder = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let players = crate::player::view::tests::playing("A song with a name");
    let player = players.find("spotify").unwrap();
    let how = Change {
        animate: true,
        scroll: false,
        back: false,
        drift: true,
        pauses: false,
    };
    for (name, file) in [
        ("colorful", colorful_cover()),
        ("dark", dark_cover()),
        ("bright", bright_cover()),
        ("gray", gray_cover()),
        ("spot", spot_cover()),
        ("half", half_cover()),
    ] {
        let path = folder.path().join(name);
        std::fs::write(&path, &file).unwrap();
        let mut scene = Scene::default();
        scene.update(player, Art::Ready(path.to_str().unwrap()), &how, start);
        scene.tint(Tones::of_file(&path), start);
        for style in ["bars", "wave"] {
            let paint = Paint::new(&json!({"eq_style": style, "eq_color": "cover"}));
            for (width, height, has_cover, has_song) in [
                (120, 120, false, false),
                (120, 120, true, false),
                (400, 100, false, true),
                (400, 100, true, true),
                (1200, 100, false, false),
                (1200, 100, true, false),
            ] {
                let mut pen = Pen::new(width, height);
                if has_cover {
                    cover_behind(&mut pen, &scene, start);
                }
                let at = area(0.0, 0.0, pen.width, pen.height);
                let behind = has_song || width > 1000;
                paint.draw_with(&mut pen, at, &bands, &scene.tones, behind, start);
                if has_song {
                    crate::player::view::draw(&mut pen, player, &scene, false, start);
                }
                let drawing = pen.finish();
                let file = format!("tones-{name}-{style}-{has_cover}");
                save(&drawing, &file, width, height);
            }
        }
    }
}

/// A widget from before has no value for the color, and it keeps the one of its progress.
#[test]
fn only_new_widgets_begin_with_the_cover() {
    let known = crate::known::Known::default();
    for service in [&crate::player::SPOTIFY, &crate::player::TIDAL] {
        let infos = crate::player::infos(service, &known);
        let fields = &infos[0].fields;
        let field = fields.iter().find(|field| field.key == "eq_color");
        let field = field.unwrap();
        assert_eq!(
            (&field.default, field.in_new()),
            (&json!("progress"), &json!("cover"))
        );
        assert!(!field.counts(&json!({}), fields));
        assert!(field.counts(&json!({"behind": "both"}), fields));
    }
    assert!(!Paint::new(&json!({"behind": "equalizer"})).wants_cover());

    let start = Instant::now();
    let mut glide = Glide::default();
    glide.update(Some(tones(&colorful_cover())), start);
    let color = |settings| {
        let settings: serde_json::Value = settings;
        let look = usrdeck_core::model::Look::default();
        let dress = crate::dress::Dress::new(&settings, &look);
        let mut pen = Pen::new(200, 100).dressed(dress);
        let at = area(0.0, 0.0, 200.0, 100.0);
        let paint = Paint::new(&settings);
        paint.draw_with(&mut pen, at, &[1.0; 48], &glide, true, start);
        match pen.finish().shapes.swap_remove(0) {
            Shape::Box { color, .. } => color[..color.len() - 2].to_string(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(color(json!({})), "accent");
    let red = json!({"progress_color": "#ff0000"});
    assert_eq!(color(red), "#ff0000");
    let own = json!({"progress_color": "#ff0000", "eq_color": "own", "eq_own": "#00ff00"});
    assert_eq!(color(own), "#00ff00");
    let cover = json!({"progress_color": "#ff0000", "eq_color": "cover"});
    assert_ne!(color(cover), "#ff0000");
}
