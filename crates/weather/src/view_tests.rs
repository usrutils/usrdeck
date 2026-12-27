// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use serde_json::{Value, json};
use usrdeck_builtin::dress::Dress;
use usrdeck_core::draw::{Align, Drawing, Shape};
use usrdeck_core::model::Look;

use super::*;
use crate::report::tests::{TIME, answer};

/// For looking at the pictures: with `USRDECK_PREVIEW` set to a folder they are saved there.
fn save(drawing: &Drawing, name: &str, width: u32, height: u32) {
    let Some(folder) = std::env::var_os("USRDECK_PREVIEW") else {
        return;
    };
    let mut drawing = drawing.clone();
    drawing.set_accent("#3fd15f");
    let picture = usrdeck_render::Renderer::new().draw(&drawing, width, height);
    let file = format!("{name}-{width}x{height}.png");
    picture
        .save(std::path::Path::new(&folder).join(file))
        .unwrap();
}

/// Left, right, top and bottom of what one really sees.
fn edges(shape: &Shape) -> (f32, f32, f32, f32) {
    match shape {
        Shape::Icon { area, .. } => (
            area.x + 1.0,
            area.x + area.width - 1.0,
            area.y + 3.0,
            area.y + area.height - 3.0,
        ),
        Shape::Text {
            area,
            text,
            size,
            bold,
            align,
            ..
        } => {
            let width = width_of(text, *size, *bold).min(area.width);
            let x = match align {
                Align::Left => area.x,
                Align::Center => area.x + (area.width - width) / 2.0,
                Align::Right => area.x + area.width - width,
            };
            let middle = area.y + area.height / 2.0;
            (x, x + width, middle - size * 0.35, middle + size * 0.35)
        }
        _ => panic!("nothing else is drawn"),
    }
}

fn check(drawing: &Drawing, width: u32, height: u32, name: &str) {
    assert!(!drawing.shapes.is_empty() && drawing.has_look);
    let text = format!("{drawing:?}").to_lowercase();
    assert!(!text.contains("3fd15f"), "the accent color is fixed");
    let mut others: Vec<(f32, f32, f32, f32)> = Vec::new();
    for shape in &drawing.shapes {
        let (Shape::Text { area, .. } | Shape::Icon { area, .. }) = shape else {
            panic!("nothing else is drawn");
        };
        let fits = area.x >= 0.0
            && area.y >= 0.0
            && area.x + area.width <= width as f32 + 0.1
            && area.y + area.height <= height as f32 + 0.1;
        assert!(fits, "{name} {width}: {shape:?} is outside");
        if let Shape::Icon { name, .. } = shape {
            assert!(usrdeck_render::icon_svg(name).is_some(), "no icon {name}");
        }
        if let Shape::Text {
            text, size, bold, ..
        } = shape
            && !text.contains("Llanfair")
        {
            let needs = width_of(text, *size, *bold);
            assert!(needs <= area.width + 1.0, "{name} {width}: {text} is cut");
            assert!(*size >= 9.0, "{name} {width}: {text} is tiny, {size}");
        }
        let own = edges(shape);
        for other in &others {
            let apart = own.0 >= other.1 - 1.0
                || other.0 >= own.1 - 1.0
                || own.2 >= other.3 - 0.5
                || other.2 >= own.3 - 0.5;
            assert!(apart, "{name} {width}: {shape:?} is over another");
        }
        others.push(own);
    }
}

const SIZES: [(u32, u32); 11] = [
    (120, 120),
    (40, 100),
    (60, 100),
    (100, 100),
    (150, 100),
    (200, 100),
    (300, 100),
    (400, 100),
    (500, 100),
    (600, 100),
    (800, 100),
];

fn cold() -> Value {
    let mut data = answer(TIME);
    data["current"]["temperature_2m"] = json!(-18.6);
    data["current"]["is_day"] = json!(0);
    for (table, key) in [
        ("daily", "temperature_2m_max"),
        ("daily", "temperature_2m_min"),
        ("hourly", "temperature_2m"),
    ] {
        for value in data[table][key].as_array_mut().unwrap() {
            *value = json!(value.as_f64().unwrap() - 38.0);
        }
    }
    data
}

#[test]
fn everything_fits() {
    let american = Units {
        temperature: Temperature::Fahrenheit,
        wind: Wind::Mph,
        rain: Rain::Inch,
        ..Units::default()
    };
    let usual = Units {
        temperature: Temperature::Celsius,
        wind: Wind::Kmh,
        rain: Rain::Mm,
        ..Units::default()
    };
    let long = "Llanfairpwllgwyngyll am See";
    let plain = json!({});
    let rich = json!({"unit": true, "label": "icon"});
    let words = json!({"label": "text", "long": "smaller"});
    let cases = [
        ("plain", answer(TIME), "Berlin", &plain, usual, 0),
        ("cold", cold(), long, &plain, usual, 0),
        ("rich", cold(), long, &rich, usual, 0),
        ("hot", answer(TIME), long, &rich, american, 0),
        ("words", cold(), long, &words, american, 0),
        ("old", answer(TIME), "Berlin", &plain, american, 14),
    ];
    for (name, data, place, settings, units, hours) in cases {
        let report = Report::read(&data, TIME).unwrap();
        for (width, height) in SIZES {
            for view in VIEWS {
                let dress = Dress::new(settings, &Look::default());
                let mut pen = Pen::new(width, height).dressed(dress);
                pen.units = units.resolve();
                let scene = Scene {
                    place,
                    report: &report,
                    time: TIME + hours * 3600,
                    twelve: name != "plain",
                    unit: settings["unit"] == true,
                    step: 1,
                };
                draw(&mut pen, view, &scene);
                let drawing = pen.finish();
                let name = format!("{name}-{}", view.id());
                save(&drawing, &name, width, height);
                check(&drawing, width, height, &name);
            }
        }
    }
    for (width, height) in SIZES {
        for (icon, text) in [
            ("map-pin", "Choose a place"),
            ("cloud-slash", "The weather server cannot be reached"),
            ("cloud", "Loading"),
        ] {
            let mut pen = Pen::new(width, height);
            notice(&mut pen, icon, text);
            let drawing = pen.finish();
            assert!(!drawing.shapes.is_empty());
            save(&drawing, &format!("notice-{icon}"), width, height);
        }
    }
}

#[test]
fn values_in_several_units() {
    let metric = Units {
        temperature: Temperature::Celsius,
        wind: Wind::Ms,
        rain: Rain::Mm,
        ..Units::default()
    };
    let other = Units {
        temperature: Temperature::Fahrenheit,
        wind: Wind::Knots,
        rain: Rain::Inch,
        ..Units::default()
    };
    assert_eq!(degrees(-0.4, metric), "0°");
    assert_eq!(degrees(-3.6, metric), "\u{2212}4°");
    assert_eq!(degrees(20.0, other), "68°");
    assert_eq!(wind(36.0, metric), "10 m/s");
    assert_eq!(wind(18.52, other), "10 kn");
    assert_eq!(rain(1.25, other), "0.05 in");
    assert_eq!(rain(12.4, metric), "12 mm");
}

#[test]
fn times_are_those_of_the_place() {
    let report = Report::read(&answer(TIME), TIME).unwrap();
    let mut scene = Scene {
        place: "",
        report: &report,
        time: TIME,
        twelve: false,
        unit: false,
        step: 3,
    };
    let units = Units::default().resolve();
    let heads = |columns: Vec<Column>| -> Vec<String> {
        columns.into_iter().take(3).map(|one| one.head).collect()
    };
    assert_eq!(heads(scene.hours(units)), ["13:00", "16:00", "19:00"]);
    assert_eq!(heads(scene.days(units)), ["Today", "Tue", "Wed"]);
    scene.twelve = true;
    assert_eq!(heads(scene.hours(units)), ["1 PM", "4 PM", "7 PM"]);
}

#[test]
fn every_code_has_an_icon() {
    for code in 0..=255 {
        for is_day in [true, false] {
            let name = format!("ph-bold:{}", icon(code, is_day));
            assert!(usrdeck_render::icon_svg(&name).is_some(), "{name}");
        }
    }
    assert_eq!((icon(0, false), icon(75, true)), ("moon", "cloud-snow"));
}
