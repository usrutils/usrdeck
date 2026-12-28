// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use std::io::Cursor;
use std::time::Instant;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, Rgba};
use usrdeck_core::draw::{Align, Fill};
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
        ..Drawing::default()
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
        ..Drawing::default()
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
        ..Drawing::default()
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
                    Shape::Pie {
                        area: place,
                        part: b,
                        color: color(),
                        track: color(),
                    },
                    Shape::Group {
                        area: place,
                        shapes: vec![text("Text", place, 20.)],
                        stretch: a,
                        middle: b,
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
                    fill: Some(Fill {
                        part: a,
                        color: color(),
                        invert: true,
                    }),
                    shapes,
                    ..Drawing::default()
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

fn filled(part: f32, color: &str, shapes: Vec<Shape>, size: (u32, u32)) -> RgbaImage {
    let drawing = Drawing {
        fill: Some(Fill {
            part,
            color: color.into(),
            invert: true,
        }),
        shapes,
        ..Drawing::default()
    };
    Renderer::new().draw(&drawing, size.0, size.1)
}

#[test]
fn a_fill_ends_at_its_level() {
    for part in [0., 0.125, 0.1337, 0.5, 0.998, 1.] {
        let image = filled(part, RED, vec![], (200, 10));
        for y in [0, 9] {
            let sum: f32 = (0..200).map(|x| f32::from(rgb(&image, x, y)[0])).sum();
            assert!((sum / 255. - 200. * part).abs() < 0.01, "{part}");
        }
    }
    assert_eq!(rgb(&filled(f32::NAN, RED, vec![], (9, 9)), 0, 0), [0; 3]);
}

#[test]
fn inverted_text_changes_exactly_at_the_edge() {
    // One dash over the edge at 50.5, in the middle of a pixel.
    let dash = || vec![text("\u{2014}", area(20., 0., 80., 40.), 60.)];
    let plain = draw(dash(), 101, 40);
    let image = filled(0.5, "#ffff00", dash(), (101, 40));
    let (_, _, top, bottom) = ink(&plain).unwrap();
    let y = (top + bottom) / 2;
    assert_eq!(rgb(&plain, 50, y), [255; 3]);
    assert_eq!(rgb(&image, 49, y), [0; 3]);
    assert_eq!(rgb(&image, 51, y), [255; 3]);
    let [red, _, blue] = rgb(&image, 50, y);
    assert!((120..=135).contains(&red) && (120..=135).contains(&blue));
    // White is easier to read on blue, also when the blue is mostly the black behind it.
    for color in ["#0000ff", "#ffff0020"] {
        let image = filled(0.5, color, dash(), (101, 40));
        assert_eq!(rgb(&image, 49, y), [255; 3], "{color}");
    }
}

#[test]
fn inverted_icons_change_and_pictures_do_not() {
    let box_icon = Shape::Icon {
        area: area(0., 0., 40., 40.),
        name: "ph-fill:square".into(),
        color: WHITE.into(),
    };
    let image = filled(0.5, "#ffff00", vec![box_icon], (40, 40));
    assert_eq!(rgb(&image, 15, 20), [0; 3]);
    assert_eq!(rgb(&image, 25, 20), [255; 3]);
    let photo = Shape::Image {
        area: area(0., 0., 40., 40.),
        source: picture([10, 20, 30, 255], 4),
        radius: 0.,
        opacity: 1.,
    };
    let image = filled(0.5, "#ffff00", vec![photo], (40, 40));
    assert_eq!(rgb(&image, 5, 5), rgb(&image, 35, 5));
}

fn pie(part: f32) -> RgbaImage {
    let shape = Shape::Pie {
        area: area(0., 0., 100., 100.),
        part,
        color: RED.into(),
        track: "#0000ff".into(),
    };
    draw(vec![shape], 100, 100)
}

#[test]
fn pies_fill_clockwise_from_the_top() {
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    // Top right, bottom right, bottom left, top left.
    let quarters = [(70, 30), (70, 70), (30, 70), (30, 30)];
    for full in 0..=4 {
        let image = pie(full as f32 / 4.);
        for (at, (x, y)) in quarters.into_iter().enumerate() {
            assert_eq!(rgb(&image, x, y), if at < full { red } else { blue });
        }
        assert_eq!(rgb(&image, 1, 1), [0; 3]);
    }
}

#[test]
fn pies_have_the_right_size_at_every_level() {
    let whole = std::f32::consts::PI * 50. * 50.;
    let mut last = 0.;
    for step in 0..=400 {
        let part = step as f32 / 400.;
        let red: f32 = pie(part).pixels().map(|p| f32::from(p.0[0]) / 255.).sum();
        assert!(
            (red / whole - part).abs() < 0.003,
            "{part}: {}",
            red / whole
        );
        assert!(red >= last, "{part}");
        last = red;
    }
}

fn group(shapes: Vec<Shape>, area: Area, stretch: f32) -> Shape {
    Shape::Group {
        area,
        shapes,
        stretch,
        middle: 50.,
    }
}

#[test]
fn groups_draw_only_in_their_area() {
    let all = || Shape::Box {
        area: area(-10., -10., 200., 200.),
        color: RED.into(),
        radius: 0.,
    };
    let part = area(20., 30., 40., 20.);
    for stretch in [1., 0.9] {
        let image = draw(vec![group(vec![all()], part, stretch)], 100, 100);
        assert_eq!(ink(&image), Some((20, 59, 30, 49)), "{stretch}");
        assert_eq!(rgb(&image, 40, 40), [255, 0, 0]);
    }
    // What comes after it is not cut.
    let image = draw(vec![group(vec![], part, 1.), all()], 100, 100);
    assert_eq!(ink(&image), Some((0, 99, 0, 99)));
}

#[test]
fn groups_become_less_high_around_the_middle() {
    let half = || Shape::Box {
        area: area(10., 10., 40., 80.),
        color: "#ff000080".into(),
        radius: 0.,
    };
    let whole = area(0., 0., 100., 100.);
    let at = |stretch| draw(vec![group(vec![half()], whole, stretch)], 100, 100);
    assert_eq!(ink(&at(0.5)), Some((10, 49, 30, 69)));
    // Transparent things stay transparent.
    assert_eq!(rgb(&at(0.5), 20, 50), rgb(&at(1.), 20, 50));
    assert_eq!(ink(&at(0.)), None);
    let sharp = draw(vec![group(vec![half()], whole, 1.)], 100, 100);
    assert_eq!(sharp, draw(vec![half()], 100, 100));
}

#[test]
fn many_shapes_in_groups_are_limited() {
    let dot = || Shape::Box {
        area: area(0., 0., 1., 1.),
        color: RED.into(),
        radius: 0.,
    };
    let marker = Shape::Box {
        area: area(5., 5., 1., 1.),
        color: RED.into(),
        radius: 0.,
    };
    let whole = area(0., 0., 10., 10.);
    let crowd = group((0..600).map(|_| dot()).collect(), whole, 1.);
    let image = draw(vec![crowd, marker], 10, 10);
    assert_eq!(ink(&image), Some((0, 0, 0, 0)));
}

#[test]
fn an_svg_becomes_a_picture_without_a_border() {
    let svg = r##"<svg viewBox="0 0 20 10"><rect width="20" height="10" fill="#ff8000" fill-opacity="0.5"/></svg>"##;
    for (size, expected) in [
        ((100, 100), (100, 50)),
        ((5, 5), (5, 3)),
        ((300, 40), (80, 40)),
    ] {
        let image = draw_svg(svg, size.0, size.1).unwrap();
        assert_eq!(image.dimensions(), expected);
        let last = image.get_pixel(expected.0 - 1, expected.1 - 1);
        assert_eq!(last.0, [255, 128, 0, 128], "{size:?}");
    }
    // Nothing is cut off when one side becomes a pixel.
    let line = r#"<svg viewBox="0 0 1000 1"><path d="M0 0h500v1H0z"/></svg>"#;
    let image = draw_svg(line, 50, 50).unwrap();
    assert_eq!(image.dimensions(), (50, 1));
    assert_eq!(image.get_pixel(10, 0).0[3], 255);
    assert_eq!(image.get_pixel(40, 0).0[3], 0);
    assert!(draw_svg(svg, 0, 5).is_none());
    assert!(draw_svg("<svg", 5, 5).is_none());
}

/// Every computer has other families, and some have hundreds. Those that nearly all have are always
/// in it: Liberation Sans moves the digits of 11 together.
fn some_of(families: &[String]) -> impl Iterator<Item = &String> {
    let step = families.len() / 40 + 1;
    let common = ["Liberation", "DejaVu", "Noto Sans Mono"];
    let some = families.iter().enumerate();
    let some = some.filter(move |(at, name)| {
        at % step == 0 || common.iter().any(|common| name.starts_with(common))
    });
    some.map(|(_, name)| name)
}

#[test]
fn no_font_is_wider_than_ours() {
    let mut writer = Writer::new();
    let style = |font, bold, mono| Style {
        size: 20.,
        color: Color::WHITE,
        bold,
        mono,
        font,
    };
    let families = font_families();
    assert!(families.is_sorted_by_key(|name| name.to_lowercase()));
    for family in some_of(&families) {
        for bold in [false, true] {
            let font = Some(family.as_str());
            let own = writer.width("0123456789", style(font, bold, true));
            let ours = writer.width("0123456789", style(None, bold, true));
            assert!(own <= ours + 0.1, "{family}: {own} and {ours}");
            let [ones, zeros] =
                ["1111", "0000"].map(|text| writer.width(text, style(font, bold, true)));
            assert!((ones - zeros).abs() < 0.1, "{family}: {ones} and {zeros}");
        }
    }
}

/// Where a text ends in each font, in an area that is just wide enough for ours.
#[test]
fn a_text_that_fits_in_our_font_fits_in_all() {
    let words = "WWW Milliwatt mmm";
    let width = text_width(words, 20., true, false).ceil();
    let families = font_families();
    let mut renderer = Renderer::new();
    for family in some_of(&families) {
        let mut drawing = Drawing {
            font: Some(family.clone()),
            ..Drawing::default()
        };
        let mut last = None;
        // Without room for an ellipsis, a text that is cut ends somewhere else.
        for room in [0., 300.] {
            let mut shape = text(words, area(0., 0., width + room, 40.), 20.);
            if let Shape::Text { bold, .. } = &mut shape {
                *bold = true;
            }
            drawing.shapes = vec![shape];
            let image = renderer.draw(&drawing, width as u32 + 300, 40);
            let (_, right, ..) = ink(&image).unwrap_or_else(|| panic!("{family}"));
            assert!(right as f32 <= width + 1. || room > 0., "{family}");
            // Smaller by a few percent at most.
            let last = last.get_or_insert(right);
            assert!(last.abs_diff(right) < 30, "{family}: {last} and {right}");
        }
    }
}

#[test]
fn unknown_fonts_become_ours() {
    let shapes = || vec![text("Text 123", area(0., 0., 100., 30.), 20.)];
    let with = |font: &str| {
        let drawing = Drawing {
            font: Some(font.into()),
            shapes: shapes(),
            ..Drawing::default()
        };
        Renderer::new().draw(&drawing, 100, 30)
    };
    let ours = draw(shapes(), 100, 30);
    for font in [
        "",
        "No Such Font",
        "\0",
        "DejaVu Sans",
        "dejavu sans",
        &"x".repeat(9999),
    ] {
        assert!(with(font) == ours, "{font:.20}");
    }
}

/// Run it in release: `cargo test --release -p usrdeck-render -- --ignored --nocapture morph`.
#[test]
#[ignore = "it only measures"]
fn how_long_a_morph_takes() {
    let noise = RgbaImage::from_fn(640, 640, |x, y| {
        Rgba([
            (x * 7 % 256) as u8,
            (y * 5 % 256) as u8,
            (x * y % 256) as u8,
            255,
        ])
    });
    let mut png = Cursor::new(Vec::new());
    noise.write_to(&mut png, ImageFormat::Png).unwrap();
    let cover = format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(png.into_inner())
    );
    let player = |width: u32, side: f32, size: f32| Scene {
        drawing: Drawing {
            shapes: vec![
                Shape::Image {
                    area: area(8., 8., side, side),
                    source: cover.clone(),
                    radius: 6.,
                    opacity: 1.,
                },
                text(
                    "A rather long title of a song",
                    area(side + 16., 8., width as f32 - side - 24., 30.),
                    size,
                ),
                text(
                    "The artist",
                    area(side + 16., 40., width as f32 - side - 24., 24.),
                    size * 0.8,
                ),
                Shape::Bar {
                    area: area(side + 16., 80., width as f32 - side - 24., 8.),
                    part: 0.4,
                    color: RED.into(),
                    track: "#333333".into(),
                },
            ],
            ..Drawing::default()
        },
        width,
        height: 100,
        is_clear: false,
    };
    let key = |size: f32, icon: &str| Scene {
        drawing: Drawing {
            shapes: vec![
                Shape::Icon {
                    area: area(30., 20., size, size),
                    name: icon.into(),
                    color: RED.into(),
                },
                text("Sunday", area(0., 85., 120., 30.), size / 2.),
            ],
            ..Drawing::default()
        },
        width: 120,
        height: 120,
        is_clear: false,
    };
    let part = |mut scene: Scene, range: std::ops::Range<usize>| {
        scene.drawing.shapes = scene.drawing.shapes.drain(range).collect();
        scene
    };
    let only = |range| part(player(500, 84., 20.), range);
    let only_to = |range| part(player(300, 60., 16.), range);
    let cases = [
        ("widget", player(500, 84., 20.), player(300, 60., 16.), 1),
        ("texts", only(1..3), only_to(1..3), 1),
        ("cover", only(0..1), only_to(0..1), 1),
        ("strip", player(800, 84., 26.), player(800, 50., 18.), 1),
        (
            "8 keys",
            key(40., "ph-bold:play"),
            key(60., "ph-bold:pause"),
            8,
        ),
    ];
    for (name, from, to, count) in cases {
        let mut renderer = Renderer::new();
        renderer.draw(&from.drawing, from.width, from.height);
        renderer.draw(&to.drawing, to.width, to.height);
        let morph = Morph::new(from, to).unwrap();
        for round in ["first", "again"] {
            let mut times: Vec<f64> = (1..30)
                .map(|frame| {
                    let start = busy();
                    for _ in 0..count {
                        let scene = morph.at(frame as f32 / 30.);
                        renderer.draw(&scene.drawing, scene.width, scene.height);
                    }
                    (busy() - start) * 1000.
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{name}, {round}: median {:.2} ms, longest {:.2} ms",
                times[14], times[28]
            );
        }
    }
}

/// Seconds that this thread was computing. Other programs do not count.
fn busy() -> f64 {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
    let time = text.split(' ').next().unwrap();
    time.parse::<f64>().unwrap() / 1e9
}

/// The tests about fonts again, on a computer without fonts whose settings name some that are
/// missing. A second process, because the fonts are only read once.
#[test]
fn a_computer_can_have_no_fonts() {
    let folder = std::env::temp_dir().join(format!("usrdeck-no-fonts-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("fonts")).unwrap();
    let names = ["serif", "sans-serif", "monospace", "cursive", "fantasy"];
    let alias = |name| {
        format!("<alias><family>{name}</family><prefer><family>Gone</family></prefer></alias>")
    };
    let settings = format!(
        "<fontconfig><dir>{}</dir>{}</fontconfig>",
        folder.join("fonts").display(),
        names.map(alias).concat()
    );
    std::fs::write(folder.join("fonts.conf"), settings).unwrap();
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env("FONTCONFIG_FILE", folder.join("fonts.conf"))
        .args(["--exact", "svg::tests::text_is_drawn"])
        .args([
            "tests::no_font_is_wider_than_ours",
            "tests::unknown_fonts_become_ours",
        ])
        .output()
        .unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{text}");
    assert!(text.contains("3 passed"), "{text}");
}
