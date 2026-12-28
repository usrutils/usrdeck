// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Slideshows of the open page: which slide is there, when the next one comes, and its way in.

use usrdeck_core::draw::{Area as Place, Shape};
use usrdeck_core::show::{ChangeKind, Show};
use usrdeck_render::Scene;

use super::paint::paint_scene;
use super::*;
use crate::glide::{Glide, Look as Whole, Sprite, Way};
use crate::slides::{Area, Piece, Turn};

const FIRST_STEP: Duration = Duration::from_millis(33);

/// All slideshows, by their ids.
#[derive(Default)]
pub(super) struct Shows {
    open: HashMap<String, Open>,
    /// Slides on their way in.
    pub(super) turns: BTreeMap<String, Turn>,
    /// The pictures of the open slides, behind the items.
    grounds: Vec<Ground>,
}

/// Stays when the page is gone, so the same slide is there again later.
#[derive(Default)]
struct Open {
    index: usize,
    /// How many seconds the slide stays.
    time: Option<u32>,
    /// None: it does not change by itself, nobody can see it, or a panel is open.
    next: Option<Instant>,
}

struct Ground {
    show: String,
    source: String,
    area: Area,
    picture: RgbaImage,
}

pub(super) enum Step {
    Next,
    Previous,
    To(usize),
}

impl Shows {
    /// With the slides that were open before the start.
    pub(super) fn restore(&mut self, slides: &BTreeMap<String, usize>) {
        for (show, index) in slides {
            self.open_at(show, *index);
        }
    }

    pub(super) fn index(&self, show: &str) -> usize {
        self.open.get(show).map_or(0, |open| open.index)
    }

    /// Without a change that anybody sees.
    pub(super) fn open_at(&mut self, show: &str, index: usize) {
        self.open.entry(show.to_owned()).or_default().index = index;
    }

    fn ground(&self, show: &str) -> Option<&RgbaImage> {
        let ground = self.grounds.iter().find(|ground| ground.show == show);
        ground.map(|ground| &ground.picture)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.open.values().filter_map(|open| open.next).min()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.turns.values().any(|turn| !turn.is_waiting())
    }

    /// The parts of the pictures behind the items.
    pub(super) fn pieces(&self) -> impl Iterator<Item = (&Piece, &RgbaImage)> {
        self.grounds.iter().flat_map(|ground| {
            let pieces = ground.area.pieces.iter();
            pieces.map(|piece| (piece, &ground.picture))
        })
    }
}

impl Daemon {
    pub(super) fn change_slides(&mut self, show: Option<&str>, step: &Step) -> Result<(), String> {
        let shows = self.desk.base.shows.iter();
        let shows = shows.filter(|own| show.is_none_or(|id| own.id == id));
        let shows = shows.filter(|own| !self.desk.blocks.has(&own.id));
        let ids: Vec<String> = shows.map(|show| show.id.clone()).collect();
        if let Some(id) = show.filter(|_| ids.is_empty()) {
            return Err(format!("there is no slideshow {id} on this page"));
        }
        if let (Step::To(index), Some(id)) = (step, show)
            && self
                .desk
                .base
                .show(id)
                .is_some_and(|show| *index >= show.slides.len())
        {
            return Err(format!("the slideshow has no slide {}", index + 1));
        }
        for id in ids {
            self.change_slide(&id, step);
        }
        self.arrange();
        Ok(())
    }

    /// Somebody pressed or tapped it.
    pub(super) fn change_by_hand(&mut self, show: &str) {
        self.change_slide(show, &Step::Next);
        self.arrange();
    }

    /// `arrange` has to follow.
    pub(super) fn change_slide(&mut self, id: &str, step: &Step) {
        let Some(show) = self.desk.base.show(id).cloned() else {
            return;
        };
        let count = show.slides.len();
        if count == 0 {
            return;
        }
        let old = self.desk.shows.index(id);
        let (new, is_back) = match step {
            Step::Next => ((old + 1) % count, false),
            Step::Previous => ((old + count - 1) % count, true),
            Step::To(index) if *index < count => (*index, *index < old),
            // Meant for a longer slideshow of the page.
            Step::To(_) => return,
        };
        // The time starts again, also when somebody chooses the slide that is there.
        let next = self.next_slide_at(&show, new);
        let is_new = new != old;
        let deck = self.layout_deck();
        if is_new
            && self.is_visible()
            && let Some(area) = Area::of(&show, &deck)
        {
            let is_morph = show.change.kind == ChangeKind::Morph;
            let look = is_morph.then(|| self.look_now(id, &area));
            let from = self.canvas_now(id, &area, &deck);
            match Turn::new(&show, new, area, from, is_back) {
                Some(mut turn) => {
                    turn.glide = look.map(Glide::Waiting);
                    self.desk.shows.turns.insert(id.to_owned(), turn)
                }
                None => self.desk.shows.turns.remove(id),
            };
        }
        let open = self.desk.shows.open.entry(id.to_owned()).or_default();
        (open.index, open.next) = (new, next);
        open.time = show.time_of(new);
        if is_new && !self.desk.blocks.has(id) {
            self.keep_slide(&show, new);
            self.tell_here(&Told::Slide {
                show: id.to_owned(),
                index: new as u32,
            });
        }
    }

    /// For the next start. A slideshow that changes by itself begins with its first slide.
    fn keep_slide(&mut self, show: &Show, index: usize) {
        let slides = &mut self.desk.state.slides;
        let old = slides.get(&show.id).copied();
        let new = Some(index).filter(|index| *index > 0 && show.every.is_none());
        match new {
            Some(index) => slides.insert(show.id.clone(), index),
            None => slides.remove(&show.id),
        };
        if old != new {
            self.state_changed();
        }
    }

    fn next_slide_at(&self, show: &Show, index: usize) -> Option<Instant> {
        let time = show.time_of(index).filter(|_| show.slides.len() > 1)?;
        self.desk.deck.as_ref()?;
        if self.panel_stops(show) {
            return None;
        }
        Some(Instant::now() + Duration::from_secs(time.into()))
    }

    /// The spaces as they look at this moment.
    fn canvas_now(&self, id: &str, area: &Area, deck: &DeckInfo) -> RgbaImage {
        if let Some(turn) = self
            .desk
            .shows
            .turns
            .get(id)
            // The pictures on the deck are the same, and there is nothing to draw again.
            .filter(|turn| turn.area == *area && turn.glide.is_none())
        {
            let strip = self.strip(deck);
            return turn.frame(&self.canvas(id, area, Some(&strip)), Instant::now());
        }
        let mut canvas = area.canvas(self.desk.shows.ground(id));
        for piece in &area.pieces {
            if let Some(picture) = self.desk.pictures.get(&piece.part) {
                let (width, height) = (piece.width, piece.height);
                let own = imageops::crop_imm(picture.as_ref(), piece.column, 0, width, height);
                piece.put(&mut canvas, &own.to_image());
            }
        }
        canvas
    }

    /// The spaces in parts, as they are at this moment.
    fn look_now(&self, id: &str, area: &Area) -> Whole {
        let turn = self.desk.shows.turns.get(id);
        let turn = turn.filter(|turn| turn.area == *area);
        match turn.and_then(|turn| Some((turn.glide.as_ref()?, turn.part(Instant::now())))) {
            Some((Glide::Going(way), Some(part))) => way.look(part),
            // Nobody has seen the slide that is open now.
            Some((Glide::Waiting(look), _)) => look.clone(),
            _ => self.parts(id, area),
        }
    }

    /// The open slide in parts.
    fn parts(&self, id: &str, area: &Area) -> Whole {
        let mut ground = area.canvas(self.desk.shows.ground(id));
        if self.desk.shows.ground(id).is_none() {
            let mut shown = self.desk.shown.values();
            let behind = shown.find(|shown| shown.slot.spot == Spot::Behind);
            let behind = behind.and_then(|shown| shown.picture.as_ref());
            let strip = area.pieces.iter().find(|piece| piece.part == Part::Strip);
            if let (Some(behind), Some(piece)) = (behind, strip) {
                let own = imageops::crop_imm(behind, piece.column, 0, piece.width, piece.height);
                piece.put(&mut ground, &own.to_image());
            }
        }
        let sprites = self.desk.shown.values().filter_map(|shown| {
            let slot = &shown.slot;
            let part = slot.part()?;
            let piece = area.pieces.iter().find(|piece| piece.part == part)?;
            let x = match slot.spot {
                Spot::Strip(x) => x.checked_sub(piece.column).filter(|x| *x < piece.width)?,
                Spot::Key(_) => 0,
                _ => return None,
            };
            Some(Sprite {
                id: slot.item.id.clone(),
                part,
                x: piece.x + x,
                y: piece.y,
                action: slot.item.action.clone(),
                scene: self.scene(shown),
            })
        });
        Whole {
            sprites: sprites.collect(),
            ground,
        }
    }

    /// Finds out which items become each other, as soon as the new slide is drawn. `painted` are
    /// the places with something new.
    pub(super) fn plan_glides(&mut self, painted: &[Part]) {
        let turns = self.desk.shows.turns.iter();
        let due = turns.filter(|(_, turn)| match turn.glide {
            Some(Glide::Waiting(_)) => !turn.is_waiting(),
            Some(Glide::Going(_)) => {
                let mut pieces = turn.area.pieces.iter();
                pieces.any(|piece| painted.contains(&piece.part))
            }
            None => false,
        });
        let ids: Vec<String> = due.map(|(id, _)| id.clone()).collect();
        for id in ids {
            let new = self.parts(&id, &self.desk.shows.turns[&id].area);
            let Some(turn) = self.desk.shows.turns.get_mut(&id) else {
                continue;
            };
            let painter = self.painter.as_mut();
            let mut draw = |scene: &Scene| paint_scene(painter, scene);
            turn.glide = turn.glide.take().map(|glide| match glide {
                Glide::Waiting(old) => Glide::Going(Way::new(old, new, &mut draw)),
                Glide::Going(mut way) => {
                    way.update(new, &mut draw);
                    Glide::Going(way)
                }
            });
        }
    }

    /// The spaces with the open slide.
    pub(super) fn canvas(&self, id: &str, area: &Area, strip: Option<&RgbaImage>) -> RgbaImage {
        let mut canvas = area.canvas(self.desk.shows.ground(id));
        for piece in &area.pieces {
            match (piece.part, strip) {
                (Part::Key(key), _) => piece.put(&mut canvas, &self.key(key)),
                (Part::Strip, Some(strip)) => {
                    let (width, height) = (piece.width, piece.height);
                    let own = imageops::crop_imm(strip, piece.column, 0, width, height);
                    piece.put(&mut canvas, &own.to_image());
                }
                (Part::Strip, None) => {}
            }
        }
        canvas
    }

    /// After a change of the page. Items are not told here.
    pub(super) fn arrange_shows(&mut self, deck: &DeckInfo) {
        for (id, open) in &mut self.desk.shows.open {
            if self.desk.base.show(id).is_none() {
                open.next = None;
            }
        }
        let last = |show: &Show| show.slides.len().saturating_sub(1);
        let shows: Vec<_> = self.desk.base.shows.iter().collect();
        let nexts: Vec<_> = shows
            .iter()
            .map(|show| {
                let index = self.desk.shows.index(&show.id).min(last(show));
                (index, self.next_slide_at(show, index))
            })
            .collect();
        for (show, (index, next)) in shows.into_iter().zip(nexts) {
            let open = self.desk.shows.open.entry(show.id.clone()).or_default();
            open.index = index;
            let time = show.time_of(index);
            if open.time != time || open.next.is_some() != next.is_some() {
                (open.time, open.next) = (time, next);
            }
        }

        let is_visible = self.is_visible();
        let base = &self.desk.base;
        self.desk.shows.turns.retain(|id, turn| {
            let area = base.show(id).and_then(|show| Area::of(show, deck));
            is_visible && area.as_ref() == Some(&turn.area)
        });
        let mut wanted = Vec::new();
        for show in self.desk.base.shows.iter().filter(|_| is_visible) {
            let slide = show.slide(self.desk.shows.index(&show.id));
            let picture = slide.and_then(|slide| slide.picture.as_ref());
            if let (Some(source), Some(area)) = (picture, Area::of(show, deck)) {
                wanted.push((show.id.clone(), source.clone(), area));
            }
        }
        let is_like = |old: &Ground, new: &(String, String, Area)| {
            (&old.show, &old.source, &old.area) == (&new.0, &new.1, &new.2)
        };
        let old = &self.desk.shows.grounds;
        if wanted.len() == old.len() && wanted.iter().zip(old).all(|(new, old)| is_like(old, new)) {
            return;
        }
        let mut old = std::mem::take(&mut self.desk.shows.grounds);
        for new in wanted {
            let known = old.iter().position(|old| is_like(old, &new));
            let ground = match known {
                Some(at) => old.swap_remove(at),
                None => {
                    let (show, source, area) = new;
                    Ground {
                        picture: self.picture_file(&source, area.width, area.height),
                        show,
                        source,
                        area,
                    }
                }
            };
            self.desk.shows.grounds.push(ground);
        }
        self.desk.dirty_keys.extend(0..deck.keys());
        self.desk.is_strip_outdated = true;
    }

    fn picture_file(&mut self, source: &str, width: u32, height: u32) -> RgbaImage {
        let shape = Shape::Image {
            area: Place {
                x: 0.,
                y: 0.,
                width: width as f32,
                height: height as f32,
            },
            source: source.into(),
            radius: 0.,
            opacity: 1.,
        };
        let drawing = Drawing {
            shapes: vec![shape],
            ..Drawing::default()
        };
        self.painter.paint(&drawing, width, height)
    }

    /// Whether something is behind an item at this place.
    pub(super) fn has_ground(&self, slot: &Slot) -> bool {
        let mut pieces = self.desk.shows.pieces().map(|(piece, _)| piece);
        match slot.spot {
            Spot::Key(key) => pieces.any(|piece| piece.part == Part::Key(key)),
            Spot::Strip(x) => {
                self.desk.now.strip_background.is_some()
                    || pieces.any(|piece| {
                        piece.part == Part::Strip
                            && x < piece.column + piece.width
                            && piece.column < x + slot.width
                    })
            }
            Spot::Dial(_) | Spot::Extra(_) | Spot::Behind => false,
        }
    }

    /// Turns to the next slide where it is time, and lets slides in that are drawn.
    pub(super) fn do_what_is_due_for_shows(&mut self, now: Instant) {
        let open = self.desk.shows.open.iter();
        let due = open.filter(|(_, open)| open.next.is_some_and(|at| at <= now));
        let due: Vec<String> = due.map(|(id, _)| id.clone()).collect();
        if !due.is_empty() {
            for id in &due {
                self.change_slide(id, &Step::Next);
            }
            self.arrange();
        }
        // The first picture shows that it moves, but does not jump when there are few pictures.
        let start = now.checked_sub(self.frame().min(FIRST_STEP)).unwrap_or(now);
        let shown = &self.desk.shown;
        for turn in self
            .desk
            .shows
            .turns
            .values_mut()
            .filter(|turn| turn.is_waiting())
        {
            let is_drawn = !shown.values().any(|shown| {
                shown.is_waiting()
                    && turn.area.pieces.iter().any(|piece| match shown.slot.spot {
                        Spot::Key(key) => piece.part == Part::Key(key),
                        Spot::Strip(x) => {
                            piece.part == Part::Strip
                                && (piece.column..piece.column + piece.width).contains(&x)
                        }
                        _ => false,
                    })
            });
            if is_drawn {
                turn.start(start);
            }
        }
    }

    pub(super) fn tell_slides(&self, output: &Output) {
        let shows = self.desk.base.shows.iter();
        for show in shows.filter(|show| !self.desk.blocks.has(&show.id)) {
            output.send(&Message::Event(Told::Slide {
                show: show.id.clone(),
                index: self.desk.shows.index(&show.id) as u32,
            }));
        }
    }
}
