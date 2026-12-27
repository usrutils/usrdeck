// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The change "Morph" from one slide to the next. Items that both slides have become each other:
//! on a key where the same action is there again, and on the strip also at another place and in
//! another width. Everything else fades.

use image::{RgbaImage, imageops};
use usrdeck_core::ipc::Part;
use usrdeck_render::{Morph, Scene, ease};

use crate::slides::{blend, lay_over};

/// An item of a slide, at its place on the canvas of the slideshow.
#[derive(Clone)]
pub struct Sprite {
    pub id: String,
    pub part: Part,
    pub x: u32,
    pub y: u32,
    pub action: String,
    pub scene: Scene,
}

/// A slide in parts.
#[derive(Clone)]
pub struct Look {
    /// What is behind the items, in the size of the canvas.
    pub ground: RgbaImage,
    pub sprites: Vec<Sprite>,
}

pub enum Glide {
    /// The new slide is not drawn yet.
    Waiting(Look),
    Going(Way),
}

pub struct Way {
    /// Both slides without the items that become each other.
    from: RgbaImage,
    to: RgbaImage,
    pairs: Vec<Pair>,
}

struct Pair {
    /// Of the new item.
    id: String,
    morph: Morph,
    from: (u32, u32),
    to: (u32, u32),
    part: Part,
    action: String,
}

/// Draws a scene. The colors of a clear one are multiplied by alpha.
pub type Draw<'a> = &'a mut dyn FnMut(&Scene) -> RgbaImage;

impl Way {
    pub fn new(old: Look, new: Look, draw: Draw) -> Self {
        let mut candidates = Vec::new();
        for (ours, from) in old.sprites.iter().enumerate() {
            for (theirs, to) in new.sprites.iter().enumerate() {
                if let Some(rank) = rank(from, to) {
                    candidates.push((rank, ours, theirs));
                }
            }
        }
        candidates.sort_unstable();
        let mut partners: Vec<Option<(usize, Morph)>> = new.sprites.iter().map(|_| None).collect();
        let mut is_taken = vec![false; old.sprites.len()];
        for ((is_other, _), ours, theirs) in candidates {
            if is_taken[ours] || partners[theirs].is_some() {
                continue;
            }
            let (from, to) = (&old.sprites[ours], &new.sprites[theirs]);
            let morph = Morph::new(from.scene.clone(), to.scene.clone());
            if let Some(morph) = morph.filter(|morph| !is_other || morph.fits()) {
                is_taken[ours] = true;
                partners[theirs] = Some((ours, morph));
            }
        }

        let (mut from, mut to) = (old.ground, new.ground);
        let mut pairs = Vec::new();
        for (sprite, partner) in new.sprites.into_iter().zip(partners) {
            let Some((ours, morph)) = partner else {
                put(&mut to, &sprite.scene, (sprite.x, sprite.y), draw);
                continue;
            };
            let place = (sprite.x, sprite.y);
            let old = &old.sprites[ours];
            if old.scene == sprite.scene && (old.x, old.y) == place {
                // It stays as it is, so nobody has to draw it all the time.
                put(&mut from, &sprite.scene, place, draw);
                put(&mut to, &sprite.scene, place, draw);
                continue;
            }
            pairs.push(Pair {
                id: sprite.id,
                morph,
                from: (old.x, old.y),
                to: place,
                part: sprite.part,
                action: sprite.action,
            });
        }
        let left = old.sprites.iter().zip(is_taken);
        for (sprite, _) in left.filter(|(_, is_taken)| !is_taken) {
            put(&mut from, &sprite.scene, (sprite.x, sprite.y), draw);
        }
        Self { from, to, pairs }
    }

    /// Items of the new slide have drawn something else in the meantime, such as a cover that has
    /// just arrived.
    pub fn update(&mut self, new: Look, draw: Draw) {
        let mut to = new.ground;
        for sprite in new.sprites {
            let Some(pair) = self.pairs.iter_mut().find(|pair| pair.id == sprite.id) else {
                put(&mut to, &sprite.scene, (sprite.x, sprite.y), draw);
                continue;
            };
            if *pair.morph.to() != sprite.scene
                && let Some(morph) = Morph::new(pair.morph.from().clone(), sprite.scene)
            {
                pair.morph = morph;
            }
        }
        self.to = to;
    }

    /// The canvas after a part of the time.
    pub fn frame(&self, part: f32, draw: Draw) -> RgbaImage {
        let mut canvas = self.rest(part);
        for pair in &self.pairs {
            put(&mut canvas, &pair.morph.at(part), pair.place(part), draw);
        }
        canvas
    }

    fn rest(&self, part: f32) -> RgbaImage {
        let mut canvas = self.from.clone();
        blend(&mut canvas, &self.to, ease(part.clamp(0., 1.)));
        canvas
    }

    /// As it is now, for another slide that comes before this one has arrived.
    pub fn look(&self, part: f32) -> Look {
        let sprites = self.pairs.iter().map(|pair| {
            let (x, y) = pair.place(part);
            Sprite {
                id: pair.id.clone(),
                part: pair.part,
                x,
                y,
                action: pair.action.clone(),
                scene: pair.morph.at(part),
            }
        });
        Look {
            ground: self.rest(part),
            sprites: sprites.collect(),
        }
    }
}

impl Pair {
    fn place(&self, part: f32) -> (u32, u32) {
        let part = ease(part.clamp(0., 1.));
        let mix = |from: u32, to: u32| {
            let (from, to) = (from as f32, to as f32);
            (from + (to - from) * part).round() as u32
        };
        (mix(self.from.0, self.to.0), mix(self.from.1, self.to.1))
    }
}

/// How well two items go together, the best first. None: they never become each other.
fn rank(old: &Sprite, new: &Sprite) -> Option<(bool, u32)> {
    if old.part != new.part {
        return None;
    }
    let is_other = old.action != new.action;
    let is_here = old.x == new.x && old.scene.width == new.scene.width;
    // Another action has to look like it, and be at the same place.
    (is_here || !is_other).then(|| (is_other, old.x.abs_diff(new.x)))
}

fn put(canvas: &mut RgbaImage, scene: &Scene, (x, y): (u32, u32), draw: Draw) {
    let picture = draw(scene);
    if !scene.is_clear {
        imageops::replace(canvas, &picture, x.into(), y.into());
        return;
    }
    let (width, height) = picture.dimensions();
    let mut ground = imageops::crop_imm(canvas, x, y, width, height).to_image();
    lay_over(&mut ground, &picture, 0);
    imageops::replace(canvas, &ground, x.into(), y.into());
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use usrdeck_core::draw::Drawing;

    use super::*;

    const GRAY: Rgba<u8> = Rgba([40, 40, 40, 255]);

    fn sprite(part: Part, x: u32, width: u32, action: &str, color: &str) -> Sprite {
        Sprite {
            id: format!("{action}{x}{color}"),
            part,
            x,
            y: 0,
            action: action.into(),
            scene: Scene {
                drawing: Drawing {
                    background: Some(color.into()),
                    ..Drawing::default()
                },
                width,
                height: 10,
                is_clear: false,
            },
        }
    }

    fn look(sprites: Vec<Sprite>) -> Look {
        Look {
            ground: RgbaImage::from_pixel(100, 10, GRAY),
            sprites,
        }
    }

    fn draw(scene: &Scene) -> RgbaImage {
        let mut renderer = usrdeck_render::Renderer::new();
        renderer.draw(&scene.drawing, scene.width, scene.height)
    }

    #[test]
    fn a_widget_glides_to_its_new_place() {
        let old = sprite(Part::Strip, 0, 20, "a", "#ff0000");
        let new = sprite(Part::Strip, 60, 40, "a", "#ff0000");
        let way = Way::new(look(vec![old]), look(vec![new]), &mut draw);
        let frame = way.frame(0.5, &mut draw);
        let red = Rgba([255, 0, 0, 255]);
        let reds = (0..100).filter(|x| *frame.get_pixel(*x, 5) == red);
        assert_eq!(reds.collect::<Vec<_>>(), (30..60).collect::<Vec<_>>());
        assert_eq!(*frame.get_pixel(5, 5), GRAY);

        // The next slide takes over where it is.
        let back = sprite(Part::Strip, 0, 20, "a", "#ff0000");
        let way = Way::new(way.look(0.5), look(vec![back]), &mut draw);
        assert_eq!(way.frame(0., &mut draw), frame);
    }

    #[test]
    fn a_late_drawing_is_the_new_goal() {
        let sprites = |color: &str| {
            let mut all = [
                sprite(Part::Strip, 0, 20, "a", color),
                sprite(Part::Strip, 50, 20, "b", color),
            ];
            all[0].id = "a".into();
            all.to_vec()
        };
        let old = vec![sprite(Part::Strip, 30, 20, "a", "#000000")];
        let mut way = Way::new(look(old), look(sprites("#111111")), &mut draw);
        way.update(look(sprites("#ff0000")), &mut draw);
        let end = way.frame(1., &mut draw);
        for x in [5, 55] {
            assert_eq!(*end.get_pixel(x, 5), Rgba([255, 0, 0, 255]), "{x}");
        }
    }

    #[test]
    fn only_what_goes_together_becomes_each_other() {
        let count = |old: Vec<Sprite>, new: Vec<Sprite>| {
            Way::new(look(old), look(new), &mut draw).pairs.len()
        };
        let (key, other) = (Part::Key(1), Part::Key(2));
        let one = |part, x, action: &str| sprite(part, x, 20, action, "#ff0000");
        let two = |part, x, action: &str| sprite(part, x, 20, action, "#0000ff");
        assert_eq!(count(vec![one(key, 0, "a")], vec![two(key, 0, "a")]), 1);
        assert_eq!(count(vec![one(key, 0, "a")], vec![two(other, 0, "a")]), 0);
        // Both are only a color, so they look alike.
        assert_eq!(count(vec![one(key, 0, "a")], vec![two(key, 0, "b")]), 1);
        let strip = Part::Strip;
        assert_eq!(count(vec![one(strip, 0, "a")], vec![two(strip, 9, "b")]), 0);
        // Nothing happens to it.
        assert_eq!(count(vec![one(key, 0, "a")], vec![one(key, 0, "a")]), 0);
        // The nearest one, and each only once.
        let old = vec![one(strip, 0, "a"), one(strip, 40, "a")];
        let way = Way::new(look(old), look(vec![two(strip, 50, "a")]), &mut draw);
        assert_eq!((way.pairs.len(), way.pairs[0].from), (1, (40, 0)));
    }

    #[test]
    fn everything_else_fades() {
        let new = sprite(Part::Key(0), 0, 100, "a", "#c80000");
        let way = Way::new(look(Vec::new()), look(vec![new]), &mut draw);
        assert_eq!(*way.frame(0., &mut draw).get_pixel(5, 5), GRAY);
        let half = *way.frame(0.5, &mut draw).get_pixel(5, 5);
        assert_eq!(half, Rgba([120, 20, 20, 255]));
        let end = *way.frame(1., &mut draw).get_pixel(5, 5);
        assert_eq!(end, Rgba([200, 0, 0, 255]));
    }
}
