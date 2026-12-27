// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Measures how long a full touch strip takes, and saves pictures to look at when it gets a
//! folder: `cargo run --release -p usrdeck-render --example speed [FOLDER]`

use std::path::Path;
use std::time::{Duration, Instant};

use image::RgbaImage;
use usrdeck_core::draw::{Align, Area, Drawing, Fill, Shape};
use usrdeck_core::model::Look;
use usrdeck_render::{Renderer, apply_look};

fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

fn text(text: &str, area: Area, size: f32, color: &str, bold: bool) -> Shape {
    Shape::Text {
        area,
        text: text.into(),
        size,
        color: color.into(),
        bold,
        mono: false,
        align: Align::Left,
    }
}

fn mono(words: &str, area: Area, size: f32) -> Shape {
    let mut shape = text(words, area, size, "#a0a0a0", false);
    if let Shape::Text { mono, align, .. } = &mut shape {
        (*mono, *align) = (true, Align::Right);
    }
    shape
}

fn strip(cover: &str, step: u32) -> Drawing {
    let shapes = vec![
        Shape::Image {
            area: area(8., 8., 84., 84.),
            source: cover.into(),
            radius: 8.,
            opacity: 1.,
        },
        text(
            "Weißes Rauschen im Zimmer nebenan",
            area(108., 10., 560., 30.),
            24.,
            "#ffffff",
            true,
        ),
        text(
            "The Example Band, 夜の音楽 🎵",
            area(108., 40., 560., 24.),
            16.,
            "#a0a0a0",
            false,
        ),
        Shape::Bar {
            area: area(108., 76., 600., 8.),
            part: step as f32 / 1000.,
            color: "#1db954".into(),
            track: "#ffffff30".into(),
        },
        mono(
            &format!("{}:{:02}", step / 60, step % 60),
            area(716., 68., 76., 24.),
            16.,
        ),
        Shape::Icon {
            area: area(740., 14., 40., 40.),
            name: "ph-fill:pause".into(),
            color: "#ffffff".into(),
        },
    ];
    Drawing {
        background: Some("#101010".into()),
        shapes,
        ..Drawing::default()
    }
}

fn keys() -> Vec<Drawing> {
    let look = |title: Option<&str>, icon: Option<&str>| Look {
        title: title.map(str::to_string),
        icon: icon.map(str::to_string),
        ..Look::default()
    };
    let ring = Drawing {
        shapes: vec![
            Shape::Ring {
                area: area(16., 6., 88., 88.),
                part: 0.62,
                width: 9.,
                color: "#3b82f6".into(),
                track: "#ffffff30".into(),
            },
            mono("62%", area(16., 36., 63., 28.), 22.),
        ],
        ..Drawing::default()
    };
    let looks = [
        look(Some("Mute"), Some("ph-bold:microphone-slash")),
        look(Some("Starting soon scene"), Some("lucide:clapperboard")),
        look(None, Some("simple-icons:obsstudio")),
        look(Some("Start recording"), None),
        look(Some("Game audio only"), Some("fluent-fill:games")),
        look(None, Some("ph-duotone:cloud-moon")),
        look(Some("Größe"), Some("icon-park-twotone:game-handle")),
    ];
    let mut keys: Vec<Drawing> = looks
        .iter()
        .map(|look| apply_look(Drawing::default(), look, 120, 120))
        .collect();
    keys.push(apply_look(ring, &look(Some("CPU"), None), 120, 120));
    keys
}

/// The same level in several ways: a bar, the background, that with inverted text, and a pie.
fn levels(part: f32) -> [(&'static str, Drawing); 5] {
    let words = || {
        vec![
            text("Processor", area(12., 10., 170., 24.), 18., "#ffffff", true),
            mono("62%", area(12., 40., 100., 40.), 32.),
            Shape::Icon {
                area: area(140., 30., 44., 44.),
                name: "ph-bold:cpu".into(),
                color: "#ffffff".into(),
            },
        ]
    };
    let with = |shape: Option<Shape>, fill: Option<bool>| Drawing {
        fill: fill.map(|invert| Fill {
            part,
            color: "#3fd15f".into(),
            invert,
        }),
        shapes: shape.into_iter().chain(words()).collect(),
        ..Drawing::default()
    };
    let (color, track) = ("#3fd15f".to_string(), "#ffffff30".to_string());
    let bar = Shape::Bar {
        area: area(12., 84., 176., 8.),
        part,
        color: color.clone(),
        track: track.clone(),
    };
    let pie = Shape::Pie {
        area: area(110., 10., 80., 80.),
        part,
        color,
        track,
    };
    let squeezed = Shape::Group {
        area: area(0., 0., 200., 50.),
        shapes: words(),
        stretch: 0.6,
        middle: 50.,
    };
    let mut group = with(None, None);
    group.shapes = vec![squeezed];
    [
        ("bar", with(Some(bar), None)),
        ("fill", with(None, Some(false))),
        ("inverted fill", with(None, Some(true))),
        ("pie", with(Some(pie), None)),
        ("squeezed group", group),
    ]
}

fn main() {
    let cover = std::env::temp_dir().join(format!("usrdeck-cover-{}.png", std::process::id()));
    let image = RgbaImage::from_fn(640, 640, |x, y| {
        image::Rgba([(x / 3) as u8, (y / 3) as u8, 160, 255])
    });
    image
        .save(&cover)
        .expect("the temporary folder is writable");
    let source = cover.to_string_lossy().into_owned();

    let start = Instant::now();
    let mut renderer = Renderer::new();
    println!("new renderer: {:?}", start.elapsed());
    let start = Instant::now();
    let first = renderer.draw(&strip(&source, 0), 800, 100);
    println!("first strip: {:?}", start.elapsed());

    let mut times: Vec<Duration> = (1..=1000)
        .map(|step| {
            let drawing = strip(&source, step);
            let start = Instant::now();
            std::hint::black_box(renderer.draw(&drawing, 800, 100));
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("next strips: {:?}, 99% below {:?}", times[500], times[990]);

    for at in 0..5 {
        let mut times: Vec<Duration> = (1..=2000)
            .map(|step| {
                let (_, drawing) = &levels(step as f32 / 2000.)[at];
                let start = Instant::now();
                std::hint::black_box(renderer.draw(drawing, 200, 100));
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("{} on 200x100: {:?}", levels(0.)[at].0, times[1000]);
    }

    // Other families than ours, as far as they are installed.
    let families = [
        "Adwaita Sans",
        "Cantarell",
        "C059",
        "Noto Sans Condensed",
        "Adwaita Mono",
    ];
    let mut fonts = Vec::new();
    for family in families {
        let mut drawing = strip(&source, 1234);
        drawing.font = Some(family.into());
        let start = Instant::now();
        let picture = renderer.draw(&drawing, 800, 100);
        let first = start.elapsed();
        let start = Instant::now();
        std::hint::black_box(renderer.draw(&drawing, 800, 100));
        println!("strip in {family}: {first:?}, then {:?}", start.elapsed());
        fonts.push(picture);
    }

    let start = Instant::now();
    let keys: Vec<RgbaImage> = keys()
        .iter()
        .map(|key| renderer.draw(key, 120, 120))
        .collect();
    println!("eight new keys: {:?}", start.elapsed());
    let _ = std::fs::remove_file(&cover);

    if let Some(folder) = std::env::args_os().nth(1) {
        let folder = Path::new(&folder);
        first
            .save(folder.join("strip.png"))
            .expect("the folder is writable");
        let mut all = RgbaImage::from_pixel(8 * 130, 120, image::Rgba([60, 60, 60, 255]));
        for (at, key) in keys.iter().enumerate() {
            image::imageops::replace(&mut all, key, at as i64 * 130, 0);
        }
        let mut strips = RgbaImage::new(800, 110 * fonts.len() as u32);
        for (at, picture) in fonts.iter().enumerate() {
            image::imageops::replace(&mut strips, picture, 0, at as i64 * 110);
        }
        strips
            .save(folder.join("fonts.png"))
            .expect("the folder is writable");
        let mut different = RgbaImage::new(5 * 210, 4 * 110);
        for (row, part) in [0.04, 0.33, 0.62, 0.97].into_iter().enumerate() {
            for (at, (_, drawing)) in levels(part).iter().enumerate() {
                let picture = renderer.draw(drawing, 200, 100);
                let place = (at as i64 * 210, row as i64 * 110);
                image::imageops::replace(&mut different, &picture, place.0, place.1);
            }
        }
        different
            .save(folder.join("levels.png"))
            .expect("the folder is writable");
        all.save(folder.join("keys.png"))
            .expect("the folder is writable");
    }
}
