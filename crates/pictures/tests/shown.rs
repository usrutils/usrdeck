// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures and packs that were added are what the renderer draws. A file of its own, because it
//! moves the data folder for the whole process.

use usrdeck_core::draw::{Area, Drawing, Shape};
use usrdeck_pictures::{Store, packs};
use usrdeck_render::Renderer;

#[test]
fn what_was_added_is_drawn() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: this is the only test of the process, and no other thread runs yet.
    unsafe { std::env::set_var("USRDECK_HOME", home.path()) };
    let svg = |color: &str| {
        format!(r#"<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="{color}"/></svg>"#)
    };

    let name = Store::default().add(svg("#ff0000").as_bytes(), "red.svg");
    let folder = home.path().join("My pack");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("dot.svg"), svg("#ffffff")).unwrap();
    std::fs::write(folder.join("pack.toml"), "author = 'Mia'").unwrap();
    let added = packs::add(&folder, false).unwrap();
    assert_eq!(packs::own(), std::slice::from_ref(&added.pack));
    let info = usrdeck_render::icon_packs()
        .iter()
        .find(|it| it.id == "my-pack");
    let info = info.unwrap();
    assert_eq!(
        (info.name.as_str(), info.author.as_str()),
        ("My pack", "Mia")
    );

    let area = |x: f32| Area {
        x,
        y: 0.,
        width: 20.,
        height: 20.,
    };
    let drawing = Drawing {
        shapes: vec![
            Shape::Image {
                area: area(0.),
                source: name.unwrap(),
                radius: 0.,
                opacity: 1.,
            },
            Shape::Icon {
                area: area(20.),
                name: "my-pack:dot".into(),
                color: "#00ff00".into(),
            },
        ],
        ..Drawing::default()
    };
    let drawn = Renderer::new().draw(&drawing, 40, 20);
    assert_eq!(drawn.get_pixel(10, 10).0, [255, 0, 0, 255]);
    assert_eq!(drawn.get_pixel(30, 10).0, [0, 255, 0, 255]);

    packs::remove("my-pack").unwrap();
    assert!(usrdeck_render::icon_svg("my-pack:dot").is_none());
}
