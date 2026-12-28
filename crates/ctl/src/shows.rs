// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Slideshows and their slides.

use serde_json::Value;
use usrdeck_core::ipc::Call;
use usrdeck_core::model::{Gesture, Page, Profile, Widget};
use usrdeck_core::provider::Command as Order;
use usrdeck_core::show::{Show, Slide, Stretch};

use crate::cli::{Cli, OnPage, ShowGesture, ShowOptions, SlideCommand, SlideshowCommand};
use crate::client::Client;
use crate::pages::print_new;
use crate::session::{PageAt, Session, page_mut, page_of, show_position};
use crate::spot::{MIN_WIDTH, Shape, name_of, new_id, range_of, renew};
use crate::values::picture;
use crate::{Problem, done, json, print, words};

/// A copy of the profile that can be changed and saved, and which page is meant.
fn copy(session: &Session, at: &OnPage) -> Result<(Profile, PageAt), Problem> {
    let (profile, page) = session.page(at)?;
    Ok((session.profiles[profile].clone(), page))
}

pub fn slideshow(
    cli: &Cli,
    client: &mut Client,
    command: &SlideshowCommand,
) -> Result<(), Problem> {
    let mut session = Session::open(client)?;
    let (SlideshowCommand::List { at }
    | SlideshowCommand::Show { at, .. }
    | SlideshowCommand::New { at, .. }
    | SlideshowCommand::Set { at, .. }
    | SlideshowCommand::Delete { at, .. }) = command;
    let (mut profile, page_at) = copy(&session, at)?;
    let page = page_mut(&mut profile, page_at);
    match command {
        SlideshowCommand::List { .. } => {
            let text: Vec<_> = page.shows.iter().map(words::show_line).collect();
            return print(cli, &json(&page.shows)?, &text.join("\n"));
        }
        SlideshowCommand::Show { slideshow, .. } => {
            let show = &page.shows[show_position(page, slideshow)?];
            return print(cli, &json(show)?, &words::show(show));
        }
        SlideshowCommand::New {
            name,
            options,
            slides,
            ..
        } => {
            let mut show = Show {
                id: new_id(),
                name: name.clone().unwrap_or_default(),
                slides: vec![Slide::default(); usize::from(*slides)],
                ..Show::default()
            };
            change(&mut show, options);
            check(page, &show, &session.shape)?;
            take_over(page, &mut show)?;
            let id = show.id.clone();
            page.shows.push(show);
            session.save(profile)?;
            return print_new(cli, &id);
        }
        SlideshowCommand::Set {
            slideshow,
            name,
            options,
            ..
        } => {
            let ix = show_position(page, slideshow)?;
            let mut show = page.shows.remove(ix);
            if let Some(name) = name {
                show.name.clone_from(name);
            }
            change(&mut show, options);
            check(page, &show, &session.shape)?;
            is_in_the_way(page, &show)?;
            slides_fit(&show)?;
            page.shows.insert(ix, show);
        }
        SlideshowCommand::Delete {
            slideshow, keep, ..
        } => {
            let mut show = page.shows.remove(show_position(page, slideshow)?);
            if let Some(keep) = keep {
                let slide = show.slides.remove(number(&show, *keep)?);
                page.keys.extend(slide.keys);
                page.strip.extend(slide.strip);
                page.strip.sort_by_key(|widget| widget.x);
            }
        }
    }
    session.save(profile)?;
    print(cli, &Value::Null, "")
}

fn change(show: &mut Show, options: &ShowOptions) {
    if let Some(keys) = &options.keys {
        show.keys.clone_from(&keys.0);
    }
    if let Some([x, width]) = options.strip.as_deref() {
        let (x, width) = (*x, *width);
        show.strip = (width > 0).then_some(Stretch { x, width });
    }
    if let Some(every) = options.every {
        show.every = (every > 0).then_some(every);
    }
    if let Some(on) = &options.on {
        let gestures = [
            (ShowGesture::Press, Gesture::Press),
            (ShowGesture::Tap, Gesture::Tap),
        ];
        let wanted = gestures.into_iter().filter(|(name, _)| on.contains(name));
        show.changes_on = wanted.map(|(_, gesture)| gesture).collect();
    }
    if let Some(run) = options.run {
        show.runs = run.into();
    }
    if let Some(change) = options.change {
        show.change.kind = change.0;
    }
    if let Some(ms) = options.ms {
        show.change.ms = ms;
    }
}

const NO_BLOCKS: &str = "depends on conditions, and those do not work on the slides of a slideshow";

/// Whether the deck has these places and no other slideshow does. `show` is not on the page.
fn check(page: &Page, show: &Show, shape: &Shape) -> Result<(), String> {
    if show.keys.is_empty() && show.strip.is_none() {
        return Err("a slideshow needs --keys or --strip".into());
    }
    for key in &show.keys {
        let number = u32::from(*key) + 1;
        if *key >= shape.keys {
            return Err(format!("{} has only {} keys", shape.name, shape.keys));
        }
        if let Some(other) = page.show_on_key(*key) {
            let name = name_of(other);
            return Err(format!("key{number} belongs to the slideshow {name}"));
        }
        if page.block_on_key(*key).is_some() {
            return Err(format!("key{number} {NO_BLOCKS}"));
        }
    }
    if let Some(strip) = show.strip {
        let range = strip.range();
        if range.end > shape.strip {
            return Err(format!("the strip is only {} pixels wide", shape.strip));
        }
        if strip.width < MIN_WIDTH {
            return Err(format!("it needs at least {MIN_WIDTH} pixels of the strip"));
        }
        let parts = page
            .shows
            .iter()
            .filter_map(|other| Some((other, other.strip?)));
        for (other, own) in parts {
            if range.start < own.range().end && own.range().start < range.end {
                let name = name_of(other);
                return Err(format!("this part of the strip belongs to {name}"));
            }
        }
        if range.clone().any(|x| page.block_at(x).is_some()) {
            return Err(format!("this part of the strip {NO_BLOCKS}"));
        }
    }
    Ok(())
}

fn is_inside(show: &Show, widget: &Widget) -> bool {
    let own = range_of(widget);
    show.strip.is_some_and(|strip| {
        let range = strip.range();
        range.start <= own.start && own.end <= range.end
    })
}

fn is_cut(show: &Show, widget: &Widget) -> bool {
    let own = range_of(widget);
    show.strip.is_some_and(|strip| {
        let range = strip.range();
        own.start < range.end && range.start < own.end
    }) && !is_inside(show, widget)
}

/// What the page has in the new places goes on the first slide.
fn take_over(page: &mut Page, show: &mut Show) -> Result<(), String> {
    if let Some(widget) = page.strip.iter().find(|widget| is_cut(show, widget)) {
        return Err(format!(
            "the widget at strip{} is only partly in it",
            widget.x
        ));
    }
    let Some(first) = show.slides.first_mut() else {
        return Ok(());
    };
    for key in &show.keys {
        if let Some(item) = page.keys.remove(key) {
            first.keys.insert(*key, item);
        }
    }
    let range = show.strip.map_or(0..0, Stretch::range);
    let (inside, left) = std::mem::take(&mut page.strip)
        .into_iter()
        .partition(|widget| range.contains(&widget.x));
    (first.strip, page.strip) = (inside, left);
    Ok(())
}

/// An existing slideshow does not take items of the page away.
fn is_in_the_way(page: &Page, show: &Show) -> Result<(), String> {
    if let Some(key) = show.keys.iter().find(|key| page.keys.contains_key(key)) {
        let number = u32::from(*key) + 1;
        return Err(format!("there is something on key{number} already"));
    }
    let mut widgets = page.strip.iter();
    match widgets.find(|widget| is_inside(show, widget) || is_cut(show, widget)) {
        Some(widget) => Err(format!("there is something on strip{} already", widget.x)),
        None => Ok(()),
    }
}

/// Items must not end up outside, where nobody sees them.
fn slides_fit(show: &Show) -> Result<(), String> {
    for (ix, slide) in show.slides.iter().enumerate() {
        let key = slide.keys.keys().find(|key| !show.keys.contains(key));
        let widget = slide.strip.iter().find(|widget| !is_inside(show, widget));
        let place = match (key, widget) {
            (Some(key), _) => format!("key{}", u32::from(*key) + 1),
            (None, Some(widget)) => format!("strip{}", widget.x),
            (None, None) => continue,
        };
        return Err(format!(
            "slide {} has something on {place}, move or remove it first",
            ix + 1
        ));
    }
    Ok(())
}

/// The place in the list of a slide that is counted from 1.
fn number(show: &Show, slide: u16) -> Result<usize, String> {
    let count = show.slides.len();
    let ix = usize::from(slide).saturating_sub(1);
    if ix < count {
        Ok(ix)
    } else {
        Err(format!("{} has only {count} slides", name_of(show)))
    }
}

pub fn slide(cli: &Cli, client: &mut Client, command: &SlideCommand) -> Result<(), Problem> {
    if let SlideCommand::Next { slideshow }
    | SlideCommand::Previous { slideshow }
    | SlideCommand::Switch { slideshow, .. } = command
    {
        let show = match slideshow {
            Some(wanted) => Some(shown(client, wanted)?),
            None => None,
        };
        let order = match command {
            SlideCommand::Next { .. } => Order::NextSlide { show },
            SlideCommand::Switch { slide, .. } => Order::Slide {
                show,
                index: slide - 1,
            },
            _ => Order::PreviousSlide { show },
        };
        return done(cli, client, Call::Command(order));
    }
    let (SlideCommand::New { slideshow, at, .. }
    | SlideCommand::Duplicate { slideshow, at, .. }
    | SlideCommand::Move { slideshow, at, .. }
    | SlideCommand::Time { slideshow, at, .. }
    | SlideCommand::Picture { slideshow, at, .. }
    | SlideCommand::Delete { slideshow, at, .. }) = command
    else {
        return Ok(());
    };
    let mut session = Session::open(client)?;
    let (mut profile, page_at) = copy(&session, at)?;
    let page = page_mut(&mut profile, page_at);
    let ix = show_position(page, slideshow)?;
    let show = &mut page.shows[ix];
    let picture = |path: &Option<std::path::PathBuf>| {
        let path = path.as_ref().map(|path| picture(&path.to_string_lossy()));
        path.transpose()
    };
    match command {
        SlideCommand::New { picture: path, .. } => show.slides.push(Slide {
            picture: picture(path)?,
            ..Slide::default()
        }),
        SlideCommand::Duplicate { slide, .. } => {
            let ix = number(show, *slide)?;
            let mut slide = show.slides[ix].clone();
            slide.items_mut().for_each(renew);
            show.slides.insert(ix + 1, slide);
        }
        SlideCommand::Move {
            slide, position, ..
        } => {
            let slide = number(show, *slide)?;
            let slide = show.slides.remove(slide);
            let ix = usize::from(position - 1).min(show.slides.len());
            show.slides.insert(ix, slide);
        }
        SlideCommand::Time { slide, seconds, .. } => {
            let ix = number(show, *slide)?;
            show.slides[ix].stay = *seconds;
        }
        SlideCommand::Picture {
            slide,
            picture: path,
            ..
        } => {
            let ix = number(show, *slide)?;
            show.slides[ix].picture = picture(path)?;
        }
        SlideCommand::Delete { slide, .. } => {
            let ix = number(show, *slide)?;
            if show.slides.len() < 2 {
                return Err("the last slide stays".into());
            }
            show.slides.remove(ix);
        }
        _ => {}
    }
    session.save(profile)?;
    print(cli, &Value::Null, "")
}

/// The id of a slideshow that can be on the deck now: on the open page or pinned.
fn shown(client: &mut Client, wanted: &str) -> Result<String, Problem> {
    let session = Session::open(client)?;
    let (profile, page) = session.page(&OnPage::default())?;
    let profile = &session.profiles[profile];
    let on_page = page_of(profile, page);
    if let Ok(ix) = show_position(on_page, wanted) {
        return Ok(on_page.shows[ix].id.clone());
    }
    let ix = show_position(&profile.pinned, wanted)?;
    Ok(profile.pinned.shows[ix].id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    fn page() -> Page {
        let widget = |id: &str, x, width| Widget {
            x,
            width,
            dials: Vec::new(),
            item: item(id),
        };
        Page {
            keys: [(0, item("a")), (1, item("b"))].into(),
            strip: vec![widget("c", 0, 200), widget("d", 200, 200)],
            ..Page::default()
        }
    }

    fn show(keys: &[u8], strip: Option<(u32, u32)>) -> Show {
        Show {
            id: "s".into(),
            keys: keys.into(),
            strip: strip.map(|(x, width)| Stretch { x, width }),
            slides: vec![Slide::default(); 2],
            ..Show::default()
        }
    }

    #[test]
    fn items_go_on_the_first_slide() {
        let (mut page, mut show) = (page(), show(&[1, 2], Some((200, 300))));
        check(&page, &show, &Shape::of(None)).unwrap();
        take_over(&mut page, &mut show).unwrap();
        assert_eq!(page.items().count(), 2);
        let ids: Vec<_> = show.slides[0].items().map(|item| &item.id).collect();
        assert_eq!(ids, ["b", "d"]);
        assert!(slides_fit(&show).is_ok());
        show.keys = vec![2];
        let error = slides_fit(&show).unwrap_err();
        assert!(error.contains("slide 1 has something on key2"), "{error}");
    }

    #[test]
    fn places_are_checked() {
        let shape = Shape::of(None);
        let mut page = page();
        assert!(check(&page, &show(&[], None), &shape).is_err());
        assert!(check(&page, &show(&[8], None), &shape).is_err());
        assert!(check(&page, &show(&[], Some((700, 200))), &shape).is_err());
        assert!(take_over(&mut page, &mut show(&[], Some((100, 300)))).is_err());
        assert!(is_in_the_way(&page, &show(&[0], None)).is_err());
        assert!(is_in_the_way(&page, &show(&[3], Some((300, 200)))).is_err());
        assert!(is_in_the_way(&page, &show(&[3], Some((400, 200)))).is_ok());
        page.shows.push(show(&[4], Some((400, 200))));
        assert!(check(&page, &show(&[4], None), &shape).is_err());
        assert!(check(&page, &show(&[5], Some((500, 200))), &shape).is_err());
        assert!(check(&page, &show(&[5], Some((600, 200))), &shape).is_ok());
    }
}
