// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::Cursor;
use std::time::Instant;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, Rgba};
use usrdeck_core::draw::Align;
use usrdeck_core::model::Look;

use super::*;

const RED: &str = "#ff0000";
const WHITE: &str = "#ffffff";

fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

fn draw(shapes: Vec<Shape>, width: u32, height: u32) -> RgbaImage {
    let drawing = Drawing {
        background: None,
        shapes,
    };
    Renderer::new().draw(&drawing, width, height)
}

fn rgb(image: &RgbaImage, x: u32, y: u32) -> [u8; 3] {
    let Rgba([r, g, b, alpha]) = *image.get_pixel(x, y);
    assert_eq!(alpha, 255);
    [r, g, b]
}

/// The columns and rows from the first to the last pixel that is not black.
fn ink(image: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let pixels = image
        .enumerate_pixels()
        .filter(|(.., p)| p.0[..3] != [0; 3]);
    pixels.fold(None, |all, (x, y, _)| {
        let (left, right, top, bottom) = all.unwrap_or((x, x, y, y));
        Some((left.min(x), right.max(x), top.min(y), bottom.max(y)))
    })
}

fn text(text: &str, area: Area, size: f32) -> Shape {
    Shape::Text {
        area,
        text: text.into(),
        size,
        color: WHITE.into(),
        bold: false,
        mono: false,
        align: Align::Left,
    }
}

fn moving(text: &str, area: Area, offset: f32) -> Shape {
    Shape::MovingText {
        area,
        text: text.into(),
        size: 20.,
        color: WHITE.into(),
        bold: false,
        offset,
    }
}

fn picture(color: [u8; 4], side: u32) -> String {
    let mut png = Cursor::new(Vec::new());
    let image = RgbaImage::from_pixel(side, side, Rgba(color));
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    let data = BASE64_STANDARD.encode(png.into_inner());
    format!("data:image/png;base64,{data}")
}

#[test]
fn boxes_have_sharp_edges_and_round_corners() {
    let shape = |radius| Shape::Box {
        area: area(10., 10., 20., 20.),
        color: RED.into(),
        radius,
    };
    let image = draw(vec![shape(0.)], 40, 40);
    assert_eq!(ink(&image), Some((10, 29, 10, 29)));
    assert_eq!(rgb(&image, 10, 10), [255, 0, 0]);
    let image = draw(vec![shape(8.)], 40, 40);
    assert_eq!(rgb(&image, 10, 10), [0; 3]);
    assert_eq!(rgb(&image, 20, 10), [255, 0, 0]);
    assert_eq!(rgb(&image, 20, 20), [255, 0, 0]);
}

#[test]
fn transparent_colors_mix() {
    let drawing = Drawing {
        background: Some("#0000ff".into()),
        shapes: vec![Shape::Box {
            area: area(0., 0., 4., 4.),
            color: "#ff000080".into(),
            radius: 0.,
        }],
    };
    let image = Renderer::new().draw(&drawing, 8, 4);
    assert_eq!(rgb(&image, 0, 0), [128, 0, 127]);
    assert_eq!(rgb(&image, 6, 0), [0, 0, 255]);
}

#[test]
fn capitals_are_in_the_middle() {
    for size in [14., 20., 40.] {
        let image = draw(vec![text("HH", area(0., 0., 120., 60.), size)], 120, 60);
        let (_, _, top, bottom) = ink(&image).unwrap();
        let middle = (top + bottom + 1) as f32 / 2.;
        assert!((middle - 30.).abs() <= 1., "{size}: {top} to {bottom}");
        // Sharp: the bottom of the letters is not smeared over two rows.
        let row = |y| (0..120).map(|x| rgb(&image, x, y)[0]).max().unwrap();
        assert!(row(bottom) > 200, "{size}: {}", row(bottom));
        assert!(row(top) > 200, "{size}: {}", row(top));
    }
}

#[test]
fn text_is_aligned_and_cut() {
    let shape = |words: &str, new: Align| {
        let mut shape = text(words, area(20., 0., 100., 30.), 16.);
        if let Shape::Text { align, .. } = &mut shape {
            *align = new;
        }
        let image = draw(vec![shape], 140, 30);
        let (left, right, ..) = ink(&image).unwrap();
        (left, right)
    };
    assert!(shape("Hi", Align::Left).0 <= 23);
    assert!(shape("Hi", Align::Right).1 >= 116);
    let (left, right) = shape("Hi", Align::Center);
    assert!((left + right).abs_diff(139) <= 4, "{left} {right}");
    for align in [Align::Left, Align::Center, Align::Right] {
        let (left, right) = shape("A title that is much too long", align);
        assert!(left >= 19 && right <= 120, "{left} {right}");
        assert!(right - left > 80);
    }
}

#[test]
fn moving_text_stays_in_its_area() {
    let place = area(20., 0., 60., 30.);
    let words = "A long title that has to move";
    let first = draw(vec![moving(words, place, 0.)], 100, 30);
    let second = draw(vec![moving(words, place, 15.)], 100, 30);
    for image in [&first, &second] {
        let (left, right, ..) = ink(image).unwrap();
        assert!(left >= 20 && right < 80, "{left} {right}");
    }
    // Whole pixels move the same letters.
    for x in 40..60 {
        for y in 0..30 {
            assert_eq!(rgb(&first, x, y), rgb(&second, x - 15, y));
        }
    }
    let gone = text_width(words, 20., false, false) + 1.;
    assert_eq!(ink(&draw(vec![moving(words, place, gone)], 100, 30)), None);
    let later = draw(vec![moving(words, place, -40.)], 100, 30);
    assert!(ink(&later).unwrap().0 >= 60);
}

#[test]
fn digits_have_the_same_width() {
    let width = |text| text_width(text, 30., false, true);
    assert_eq!(width("11:11"), width("08:45"));
    assert!(text_width("Wide", 20., true, false) > text_width("Wide", 20., false, false));
    assert_eq!(text_width("", 20., false, false), 0.);
    assert_eq!(text_width("a", f32::NAN, false, false), 0.);
}

#[test]
fn bars_show_their_level() {
    let bar = |part, area| {
        let shape = Shape::Bar {
            area,
            part,
            color: RED.into(),
            track: "#0000ff".into(),
        };
        draw(vec![shape], 100, 100)
    };
    let flat = area(0., 0., 100., 10.);
    let image = bar(0.5, flat);
    assert_eq!(rgb(&image, 40, 5), [255, 0, 0]);
    assert_eq!(rgb(&image, 60, 5), [0, 0, 255]);
    assert_eq!(rgb(&image, 0, 0), [0; 3]);
    assert_eq!(rgb(&bar(0., flat), 5, 5), [0, 0, 255]);
    assert_eq!(rgb(&bar(f32::NAN, flat), 5, 5), [0, 0, 255]);
    assert_eq!(rgb(&bar(7., flat), 94, 5), [255, 0, 0]);
    let image = bar(0.25, area(0., 0., 10., 100.));
    assert_eq!(rgb(&image, 5, 90), [255, 0, 0]);
    assert_eq!(rgb(&image, 5, 60), [0, 0, 255]);
}

#[test]
fn rings_are_open_at_the_bottom() {
    let ring = |part| {
        let shape = Shape::Ring {
            area: area(0., 0., 100., 100.),
            part,
            width: 10.,
            color: RED.into(),
            track: "#0000ff".into(),
        };
        draw(vec![shape], 100, 100)
    };
    let image = ring(0.4);
    assert_eq!(rgb(&image, 5, 50), [255, 0, 0]);
    assert_eq!(rgb(&image, 94, 50), [0, 0, 255]);
    assert_eq!(rgb(&image, 50, 94), [0; 3]);
    assert_eq!(rgb(&image, 50, 50), [0; 3]);
    assert_eq!(rgb(&ring(1.), 94, 50), [255, 0, 0]);
    assert_eq!(rgb(&ring(0.), 5, 50), [0, 0, 255]);
}

#[test]
fn icons_get_the_color() {
    let shape = Shape::Icon {
        area: area(20., 20., 80., 80.),
        name: "ph-fill:square".into(),
        color: RED.into(),
    };
    let image = draw(vec![shape], 120, 120);
    assert_eq!(rgb(&image, 60, 60), [255, 0, 0]);
    let (left, right, top, bottom) = ink(&image).unwrap();
    assert!(left >= 20 && right < 100 && top >= 20 && bottom < 100);
}

#[test]
fn images_fill_their_area() {
    let shape = |radius| Shape::Image {
        area: area(10., 0., 60., 40.),
        source: picture([0, 255, 0, 255], 30),
        radius,
        opacity: 1.,
    };
    let image = draw(vec![shape(0.)], 80, 40);
    assert_eq!(ink(&image), Some((10, 69, 0, 39)));
    assert_eq!(rgb(&image, 10, 0), [0, 255, 0]);
    let image = draw(vec![shape(10.)], 80, 40);
    assert_eq!(rgb(&image, 10, 0), [0; 3]);
    assert_eq!(rgb(&image, 40, 20), [0, 255, 0]);
    let see_through = Shape::Image {
        area: area(0., 0., 8., 8.),
        source: picture([255, 255, 255, 128], 3),
        radius: 0.,
        opacity: 1.,
    };
    assert_eq!(rgb(&draw(vec![see_through], 8, 8), 4, 4), [128; 3]);
}

#[test]
fn images_fade_into_each_other() {
    let shape = |color, radius, opacity| Shape::Image {
        area: area(0., 0., 20., 20.),
        source: picture(color, 3),
        radius,
        opacity,
    };
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    for radius in [0., 4.] {
        let both = |opacity| {
            let shapes = vec![shape(red, radius, 1.), shape(blue, radius, opacity)];
            rgb(&draw(shapes, 20, 20), 10, 10)
        };
        assert_eq!(both(0.), [255, 0, 0]);
        assert_eq!(both(0.6), [102, 0, 153]);
        assert_eq!(both(7.), [0, 0, 255]);
        assert_eq!(both(f32::NAN), [255, 0, 0]);
    }
}

#[test]
fn drawings_as_text_work() {
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'><rect width='1' height='1' fill='%2300ff00'/></svg>";
    for source in [
        format!("data:image/svg+xml;charset=utf8,{svg}"),
        format!(
            "data:image/svg+xml;base64,{}",
            BASE64_STANDARD.encode(svg.replace("%23", "#"))
        ),
    ] {
        let shape = Shape::Image {
            area: area(0., 0., 10., 10.),
            source,
            radius: 0.,
            opacity: 1.,
        };
        assert_eq!(rgb(&draw(vec![shape], 10, 10), 5, 5), [0, 255, 0]);
    }
}

#[test]
fn changed_files_are_read_again() {
    let path = std::env::temp_dir().join(format!("usrdeck-picture-{}.png", std::process::id()));
    let mut renderer = Renderer::new();
    let drawing = Drawing {
        background: None,
        shapes: vec![Shape::Image {
            area: area(0., 0., 4., 4.),
            source: path.to_str().unwrap().into(),
            radius: 0.,
            opacity: 1.,
        }],
    };
    assert_eq!(rgb(&renderer.draw(&drawing, 4, 4), 0, 0), [0; 3]);
    for (color, side) in [([255, 0, 0, 255], 4), ([0, 0, 255, 255], 90)] {
        RgbaImage::from_pixel(side, side, Rgba(color))
            .save(&path)
            .unwrap();
        assert_eq!(rgb(&renderer.draw(&drawing, 4, 4), 0, 0), color[..3]);
    }
    std::fs::remove_file(&path).unwrap();
}

/// Whatever a plugin sends, the box that comes after it has to be there.
#[test]
fn nonsense_does_not_stop_the_rest() {
    let numbers = [
        f32::NAN,
        f32::INFINITY,
        f32::MIN,
        f32::MAX,
        -5.,
        0.,
        1e-30,
        0.4,
        3000.,
        90_000.,
    ];
    let mut renderer = Renderer::new();
    for a in numbers {
        for b in numbers {
            for place in [
                area(a, b, 10., 10.),
                area(1., 1., a, b),
                area(a, 1., b, 10.),
                area(-20_000., -20_000., 50_000., 50_000.),
            ] {
                let color = || "#ff0".to_string();
                let mut shapes = vec![
                    Shape::Box {
                        area: place,
                        color: "red".into(),
                        radius: a,
                    },
                    Shape::Box {
                        area: place,
                        color: color(),
                        radius: b,
                    },
                    Shape::Bar {
                        area: place,
                        part: a,
                        color: color(),
                        track: "?".into(),
                    },
                    Shape::Ring {
                        area: place,
                        part: a,
                        width: b,
                        color: color(),
                        track: color(),
                    },
                    text("Text \n\0 مرحبا", place, a),
                    text("Text", place, 20.),
                    moving("Text", place, b),
                    Shape::Icon {
                        area: place,
                        name: "ph:play".into(),
                        color: "nothing".into(),
                    },
                    Shape::Icon {
                        area: place,
                        name: "no such icon".into(),
                        color: color(),
                    },
                    Shape::Image {
                        area: place,
                        source: "data:image/png;base64,AAAA".into(),
                        radius: a,
                        opacity: 1.,
                    },
                    Shape::Image {
                        area: place,
                        source: "/nowhere.png".into(),
                        radius: a,
                        opacity: 1.,
                    },
                ];
                shapes.push(Shape::Box {
                    area: area(0., 0., 20., 10.),
                    color: RED.into(),
                    radius: 0.,
                });
                let drawing = Drawing {
                    background: Some("blue".into()),
                    shapes,
                };
                let image = renderer.draw(&drawing, 20, 10);
                assert_eq!(rgb(&image, 10, 5), [255, 0, 0]);
            }
        }
    }
}

#[test]
fn sizes_are_limited() {
    assert_eq!(draw(vec![], 0, 0).dimensions(), (0, 0));
    assert_eq!(draw(vec![], 0, 5).dimensions(), (0, 5));
    assert_eq!(draw(vec![], u32::MAX, 1).dimensions(), (MAX_SIDE, 1));
}

#[test]
fn long_text_takes_no_time() {
    let start = Instant::now();
    let long = "Long ".repeat(1_000_000);
    draw(
        vec![
            text(&long, area(0., 0., 100., 20.), 16.),
            moving(&long, area(0., 0., 100., 20.), 9.),
        ],
        100,
        20,
    );
    apply_look(
        Drawing::default(),
        &Look {
            title: Some(long),
            ..Look::default()
        },
        120,
        120,
    );
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn a_renderer_can_live_on_a_thread() {
    fn check<T: Send>() {}
    check::<Renderer>();
}
