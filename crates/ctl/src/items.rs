// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What is on the keys, the dials and the strip.

use serde_json::Value;
use usrdeck_core::action::{ActionInfo, Place};
use usrdeck_core::ipc::Call;
use usrdeck_core::model::{Item, Link, Page, Profile, Widget};
use usrdeck_core::provider::Command as Order;
use usrdeck_core::show::{Runs, Show, Slide};
use usrdeck_core::span::KeySize;

use crate::cli::{Cli, ItemCommand, New, Numbers, OnPage, Pair, Size, Target, Where};
use crate::client::Client;
use crate::pages::print_new;
use crate::parts;
use crate::search::look_up_for;
use crate::session::{
    Found, PageAt, Session, Site, board, find, items, page_mut, page_of, page_position, site_name,
    spread,
};
use crate::settings::font_name;
use crate::spot::{Board, Shape, Spot, Width, new_id, range_of, renew};
use crate::values::{change_look, change_settings, new_item, suggested};
use crate::{Problem, done, json, notes, print, share, words};

pub fn item(cli: &Cli, client: &mut Client, command: &ItemCommand) -> Result<(), Problem> {
    let mut session = Session::open(client)?;
    let session = &mut session;
    match command {
        ItemCommand::List { at } => {
            let (profile, site) = session.site(at)?;
            let all = items(&session.profiles[profile], site);
            let short = all.iter().map(|(spot, item)| {
                json!({
                    "place": spot.to_string(),
                    "id": item.id,
                    "action": item.action,
                    "title": item.look.title,
                })
            });
            return print(cli, &short.collect(), &words::items(&all));
        }
        ItemCommand::Show { place, at } => return show(cli, session, place, at),
        ItemCommand::Add {
            place,
            action,
            new,
            width,
            size,
            dials,
            replace,
            at,
        } => {
            let size = (*width, dials.as_ref(), size);
            let id = add(session, place, action, new, size, *replace, at)?;
            return print_new(cli, &id);
        }
        ItemCommand::Copy {
            from,
            to,
            replace,
            target,
            at,
        } => {
            let id = copy_item(session, from, to, *replace, target, at)?;
            return print_new(cli, &id);
        }
        ItemCommand::Move {
            from,
            to,
            target,
            at,
        } => move_item(session, from, to, target, at)?,
        ItemCommand::Export {
            places,
            file,
            name,
            at,
        } => return share::export(cli, session, places, file, name.as_deref(), at),
        ItemCommand::Import {
            file,
            place,
            replace,
            at,
        } => return share::import(cli, session, file, place, *replace, at),
        ItemCommand::Remove { places, at } => remove(session, places, at)?,
        ItemCommand::Set {
            place,
            settings,
            reset,
            unchecked,
            at,
        } => {
            needs_one(settings, reset)?;
            let found = session.locate(place, at)?;
            let actions = session.actions()?;
            let item = item_at(&session.profiles[found.profile], &found)?;
            let info = actions.iter().find(|info| info.id == item.action);
            let (info, settings) = match unchecked {
                true => (info.cloned(), settings.clone()),
                false => look_up_for(session.client, info, settings)?,
            };
            session.change_item(&found, |item| {
                change_settings(item, info.as_ref(), &settings, reset, *unchecked)
            })?;
        }
        ItemCommand::Look {
            place,
            looks,
            reset,
            at,
        } => {
            needs_one(looks, reset)?;
            let looks = &with_font(session, looks)?;
            let found = session.locate(place, at)?;
            session.change_item(&found, |item| change_look(&mut item.look, looks, reset))?;
        }
        ItemCommand::Resize {
            place,
            x,
            width,
            dials,
            size,
            at,
        } => {
            let is_for_strip = x.is_some() || width.is_some() || dials.is_some();
            let is_for_keys = *size != Size::default();
            if !is_for_strip && !is_for_keys {
                return Err(
                    "say what to change: --x, --width or --dials of a widget, or --columns or \
                     --rows of an item on a key"
                        .into(),
                );
            }
            let found = session.locate_whole(place, at)?;
            let is_key = matches!(found.spot, Spot::Key(_));
            if is_key && is_for_strip {
                return Err(ONLY_STRIP.into());
            }
            if is_for_keys {
                let actions = session.actions()?;
                let mut profile = session.profiles[found.profile].clone();
                let mut board = board(&mut profile, found.site, &session.shape)?;
                cover(&mut board, &found.spot, size, &actions)?;
                session.save(profile)?;
                return print(cli, &Value::Null, "");
            }
            let mut profile = session.profiles[found.profile].clone();
            let mut board = board(&mut profile, found.site, &session.shape)?;
            let old = board.find_widget(&found.spot)?.x;
            board.resize(&found.spot, *x, *width)?;
            if let Some(Numbers(dials)) = dials {
                board.link(&Spot::Strip(x.unwrap_or(old)), dials)?;
            }
            session.save(profile)?;
        }
        ItemCommand::Link { place, to, at } => link(cli, session, place, to, at)?,
        ItemCommand::Unlink { place, at } => {
            let found = session.locate_whole(place, at)?;
            session.change_item(&found, |item| {
                item.links.clear();
                Ok(())
            })?;
        }
        ItemCommand::Toggle { place, held, at } => return toggle(cli, session, place, *held, at),
        ItemCommand::Flip { place } => {
            let (profile, page) = session.page(&OnPage::default())?;
            let profile = &session.profiles[profile];
            let show = toggle_on(page_of(profile, page), place);
            let show = show.or_else(|| toggle_on(&profile.pinned, place));
            let show = show.ok_or_else(|| format!("there is no toggle on {place}"))?;
            let show = Some(show.id.clone());
            let next = Order::NextSlide { show };
            return done(cli, session.client, Call::Command(next));
        }
        ItemCommand::Extra(command) => return parts::extra(cli, session, command),
        ItemCommand::Menu(command) => return parts::menu(cli, session, command),
    }
    print(cli, &Value::Null, "")
}

fn toggle_on<'a>(page: &'a Page, place: &Spot) -> Option<&'a Show> {
    let show = match place {
        Spot::Key(key) => page.show_on_key(*key),
        Spot::Strip(x) => page.show_at(*x),
        _ => None,
    };
    show.filter(|show| !show.runs.is_no())
}

fn toggle(
    cli: &Cli,
    session: &mut Session,
    place: &Spot,
    held: bool,
    at: &OnPage,
) -> Result<(), Problem> {
    let (profile, page) = session.page(at)?;
    let mut profile = session.profiles[profile].clone();
    let page = page_mut(&mut profile, page);
    let spread = page.spread(session.shape.grid);
    // Every key that an item covers is the item, and becomes part of the toggle.
    let place = &match place {
        Spot::Key(key) => Spot::Key(spread.owner(*key)),
        other => other.clone(),
    };
    let mut slide = Slide::default();
    match place {
        Spot::Key(key) => slide.keys.extend(page.keys.remove_entry(key)),
        Spot::Strip(x) => {
            let mut widgets = page.strip.iter();
            let there = widgets.position(|widget| (widget.x..widget.x + widget.width).contains(x));
            slide.strip.extend(there.map(|ix| page.strip.remove(ix)));
        }
        _ => return Err("a toggle is on a key or the strip, such as key3 or strip200".into()),
    }
    if slide.items().next().is_none() {
        return Err(format!("there is nothing on {place} to make a toggle of").into());
    }
    let mut show = Show::toggle(slide, new_id);
    if let Spot::Key(key) = place {
        show.keys = session.shape.grid.keys(*key, spread.size(*key));
    }
    if held {
        show.runs = Runs::Held;
    }
    let id = show.id.clone();
    page.shows.push(show);
    session.save(profile)?;
    print_new(cli, &id)
}

pub fn settings_page(
    cli: &Cli,
    client: &mut Client,
    place: &Spot,
    at: &Where,
) -> Result<(), Problem> {
    let session = Session::open(client)?;
    let found = session.locate(place, at)?;
    let item = item_at(&session.profiles[found.profile], &found)?
        .id
        .clone();
    done(cli, session.client, Call::OpenSettingsPage { item })
}

fn with_font(session: &mut Session, looks: &[Pair]) -> Result<Vec<Pair>, Problem> {
    let mut looks = looks.to_vec();
    for (_, font) in looks.iter_mut().filter(|(name, _)| name == "font") {
        *font = font_name(session.client, font)?;
    }
    Ok(looks)
}

fn needs_one(pairs: &[Pair], reset: &[String]) -> Result<(), Problem> {
    if pairs.is_empty() && reset.is_empty() {
        return Err("say what to change, as NAME=VALUE or --reset NAME".into());
    }
    Ok(())
}

fn widget_at(profile: &Profile, site: Site, spot: &Spot) -> Option<Widget> {
    let Spot::Strip(x) = spot else { return None };
    let page = page_of(profile, site.page);
    let strip = match site.slide {
        None => &page.strip,
        Some((show, slide)) => &page.shows[show].slides[slide].strip,
    };
    let mut strip = strip.iter();
    strip.find(|widget| range_of(widget).contains(x)).cloned()
}

fn item_at<'a>(profile: &'a Profile, found: &Found) -> Result<&'a Item, Problem> {
    // A widget is found at any of its pixels.
    let widget = widget_at(profile, found.site, &found.spot);
    let spot = widget.map_or_else(|| found.spot.clone(), |widget| Spot::Strip(widget.x));
    let mut all = items(profile, found.site).into_iter();
    let item = all.find(|(own, _)| *own == spot);
    let (_, item) = item.ok_or_else(|| format!("there is nothing on {}", found.spot))?;
    Ok(match &found.part {
        None => item,
        Some(id) => item.parts().find(|part| part.id == *id).unwrap_or(item),
    })
}

fn show(cli: &Cli, session: &mut Session, place: &Spot, at: &Where) -> Result<(), Problem> {
    let found = session.locate(place, at)?;
    let actions = session.actions()?;
    let profile = &session.profiles[found.profile];
    let item = item_at(profile, &found)?;
    let widget = widget_at(profile, found.site, &found.spot).filter(|_| found.part.is_none());
    let size = match found.spot {
        Spot::Key(key) => spread(profile, found.site, session.shape.grid).size(key),
        _ => KeySize::default(),
    };
    let page = match found.site.page {
        PageAt::Page(ix) => Some(&profile.pages[ix].id),
        PageAt::Pinned => None,
    };
    let mut value = json!({
        "profile": profile.id,
        "page": page,
        "place": found.spot.to_string(),
        "item": json(item)?,
    });
    if let Some(widget) = &widget {
        value["x"] = widget.x.into();
        value["width"] = widget.width.into();
        value["dials"] = words::counted(&widget.dials).into();
    }
    if !size.is_one() {
        // Those that it covers on this deck, and in "item" what somebody wants.
        value["covers"] = json(size)?;
    }
    let site = site_name(profile, found.site);
    let heading = format!("{} on {site} of {}", found.spot, profile.name);
    let text = words::item(&heading, item, widget.as_ref(), size, &actions);
    print(cli, &value, &text)
}

/// By id or name. With `--unchecked` it can be one that nobody knows.
pub fn action<'a>(
    actions: &'a [ActionInfo],
    wanted: &str,
    new: &New,
) -> Result<Option<&'a ActionInfo>, Problem> {
    match find(actions, wanted, "action", |info| (&info.id, &info.name)) {
        Ok(info) => Ok(Some(info)),
        Err(_) if new.unchecked && wanted.contains('/') => Ok(None),
        Err(problem) => Err(problem),
    }
}

pub fn fits(info: Option<&ActionInfo>, place: Place) -> Result<(), String> {
    let Some(info) = info.filter(|info| !info.places.contains(&place)) else {
        return Ok(());
    };
    let places = info.places.iter().map(|place| words::place(*place));
    Err(format!(
        "{} does not fit on {}, only on {}",
        info.name,
        words::place(place),
        places.collect::<Vec<_>>().join(" and ")
    ))
}

fn taken(spot: &Spot) -> Problem {
    format!("there is something on {spot} already, --replace takes it away").into()
}

/// A new item, after a search for the settings that need one.
pub fn found_item(
    session: &mut Session,
    info: Option<&ActionInfo>,
    wanted: &str,
    new: &New,
) -> Result<Item, Problem> {
    if new.unchecked {
        return Ok(new_item(info, wanted, new)?);
    }
    let (info, settings) = look_up_for(session.client, info, &new.settings)?;
    let new = New {
        settings,
        ..new.clone()
    };
    Ok(new_item(info.as_ref(), wanted, &new)?)
}

const ONLY_STRIP: &str = "only widgets on the strip have a width and dials";

fn cover(
    board: &mut Board,
    spot: &Spot,
    size: &Size,
    actions: &[ActionInfo],
) -> Result<(), String> {
    if *size == Size::default() {
        return Ok(());
    }
    let item = board.find(spot)?;
    let info = actions.iter().find(|info| info.id == item.action);
    let new = KeySize {
        columns: size.columns.unwrap_or(item.size.columns),
        rows: size.rows.unwrap_or(item.size.rows),
    };
    if !new.is_one() && !info.is_some_and(|info| info.spans_keys) {
        let name = info.map_or(&item.action, |info| &info.name);
        return Err(format!("{name} cannot cover several keys"));
    }
    board.cover(spot, new)
}

fn add(
    session: &mut Session,
    place: &Spot,
    wanted: &str,
    new: &New,
    (width, dials, size): (Option<u32>, Option<&Numbers>, &Size),
    replace: bool,
    at: &Where,
) -> Result<String, Problem> {
    let found = session.locate_whole(place, at)?;
    let spot = &found.spot;
    let is_strip = matches!(spot, Spot::Strip(_));
    if !is_strip && (width.is_some() || dials.is_some()) {
        return Err(ONLY_STRIP.into());
    }
    let actions = session.actions()?;
    let info = action(&actions, wanted, new)?;
    if let Some(place) = spot.kind() {
        fits(info, place)?;
    }
    let mut item = found_item(session, info, wanted, new)?;
    if let Some(font) = &item.look.font {
        item.look.font = Some(font_name(session.client, font)?);
    }
    let hint = info.and_then(|info| info.menu.as_ref());
    if let Some(hint) = hint.filter(|hint| is_strip && hint.is_on) {
        item.menu = Some(suggested(hint, &actions));
    }
    let id = item.id.clone();
    let mut profile = session.profiles[found.profile].clone();
    let mut board = board(&mut profile, found.site, &session.shape)?;
    if board.is_empty(spot) {
        let usual = info.map_or(200, |info| info.width);
        board.put(
            spot,
            item,
            width.map_or(Width::About(usual), Width::Exactly),
        )?;
    } else if replace {
        // A new widget gets the size and the dials of the old one.
        *board.find(spot)? = item;
        if width.is_some() {
            board.resize(spot, None, width)?;
        }
    } else {
        return Err(taken(spot));
    }
    if let Some(Numbers(dials)) = dials {
        board.link(spot, dials)?;
    }
    cover(&mut board, spot, size, &actions)?;
    session.save(profile)?;
    Ok(id)
}

/// Where the moved or copied item goes. It is always in the same profile.
fn goal(session: &Session, from: &Found, to: &Spot, target: &Target) -> Result<Found, Problem> {
    if matches!(to, Spot::Id(_)) {
        return Err(format!("{to} is not a place such as key3, dial2 or strip200").into());
    }
    let profile = &session.profiles[from.profile];
    let page = match &target.to_page {
        _ if target.to_pinned => PageAt::Pinned,
        Some(page) => PageAt::Page(page_position(profile, page)?),
        None => from.site.page,
    };
    let named = target.to_slideshow.as_deref();
    let slide = session.slide(from.profile, page, named, target.to_slide)?;
    let is_same_page = target.to_page.is_none() && !target.to_pinned;
    let site = Site {
        page,
        slide: slide.or(from.site.slide.filter(|_| is_same_page)),
    };
    // An item can go to a key that only it covers.
    let owner = session.owner(from.profile, site, to);
    let is_own = site == from.site && owner == from.spot;
    Ok(Found {
        profile: from.profile,
        site,
        spot: if is_own { to.clone() } else { owner },
        part: None,
    })
}

/// Somewhere on the same kind of place an item always fits.
fn check_kind(actions: &[ActionInfo], item: &Item, from: &Spot, to: &Spot) -> Result<(), Problem> {
    let info = actions.iter().find(|info| info.id == item.action);
    if let Some(place) = to.kind().filter(|_| from.kind() != to.kind()) {
        fits(info, place)?;
    }
    Ok(())
}

/// The width that it had, or the one that the action wants.
fn width_of(actions: &[ActionInfo], item: &Item, old: Option<u32>) -> Width {
    let info = actions.iter().find(|info| info.id == item.action);
    Width::About(old.unwrap_or_else(|| info.map_or(200, |info| info.width)))
}

/// A key takes a dial, and a widget takes a key.
fn wanted_link(shape: &Shape, from: &Spot, to: &Spot) -> Result<Link, String> {
    match (from, to) {
        (Spot::Key(_), Spot::Dial(dial)) if *dial < shape.dials => Ok(Link::Dial(*dial)),
        (Spot::Strip(_), Spot::Key(key)) if *key < shape.keys => Ok(Link::Key(*key)),
        (Spot::Key(_), Spot::Dial(_)) | (Spot::Strip(_), Spot::Key(_)) => {
            Err(format!("{} has no {to}", shape.name))
        }
        (Spot::Key(_), _) => Err("an item on a key takes a dial, such as dial2".into()),
        (Spot::Strip(_), _) => Err("a widget takes a key, such as key5".into()),
        _ => Err("only items on keys and widgets can be linked".into()),
    }
}

/// Why the item does not get anything from there now. The link is good anyway, because it works
/// as soon as the place is free.
fn in_the_way(page: &Page, link: Link, id: &str, actions: &[ActionInfo]) -> Option<String> {
    let only_shows = |item: &Item| {
        let mut actions = actions.iter();
        actions.any(|info| info.id == item.action && info.ignores_press)
    };
    let is_taken = match link {
        Link::Dial(dial) => page.dial(dial).is_some(),
        Link::Key(key) => {
            page.show_on_key(key).is_some()
                || page.keys.get(&key).is_some_and(|item| !only_shows(item))
        }
    };
    let place = words::linked_to(link);
    if is_taken {
        return Some(format!(
            "{place} is in use on this page, so the link does nothing until it is free"
        ));
    }
    let first = page.linked(link).next().filter(|item| item.id != id)?;
    let title = words::title(first);
    Some(format!("{place} is linked to {title} too, which gets it"))
}

fn link(
    cli: &Cli,
    session: &mut Session,
    place: &Spot,
    to: &Spot,
    at: &Where,
) -> Result<(), Problem> {
    let found = session.locate_whole(place, at)?;
    let link = wanted_link(&session.shape, &found.spot, to)?;
    let id = session.change_item(&found, |item| {
        item.links = vec![link];
        Ok(item.id.clone())
    })?;
    let actions = session.actions()?;
    let profiles: Vec<Profile> = session.client.get(Call::Profiles)?;
    let own = &session.profiles[found.profile].id;
    let profile = profiles.iter().find(|profile| profile.id == *own);
    let page = profile.map(|profile| page_of(profile, found.site.page));
    let note = page.and_then(|page| in_the_way(page, link, &id, &actions));
    notes(cli, note.as_slice());
    Ok(())
}

fn move_item(
    session: &mut Session,
    from: &Spot,
    to: &Spot,
    target: &Target,
    at: &Where,
) -> Result<(), Problem> {
    let from = session.locate_whole(from, at)?;
    let to = goal(session, &from, to, target)?;
    let actions = session.actions()?;
    let mut profile = session.profiles[from.profile].clone();
    let shape = &session.shape;
    let mut moved = board(&mut profile, from.site, shape)?
        .find(&from.spot)?
        .clone();
    check_kind(&actions, &moved, &from.spot, &to.spot)?;
    // A key is linked to a dial, and a widget to a key.
    let changes_kind = from.spot.kind() != to.spot.kind();
    if changes_kind {
        moved.links.clear();
    }
    let mut goal = board(&mut profile, to.site, shape)?;
    let is_free = goal.is_empty(&to.spot);
    if let (Spot::Strip(_), Spot::Strip(x)) = (&from.spot, &to.spot)
        && from.site == to.site
        && (is_free || goal.find(&to.spot)?.id == moved.id)
    {
        // A widget that only goes along the strip keeps its width and its own dials.
        goal.resize(&from.spot, Some(*x), None)?;
    } else if is_free {
        let taken = board(&mut profile, from.site, shape)?.take(&from.spot)?;
        let width = width_of(&actions, &taken.item, taken.width);
        board(&mut profile, to.site, shape)?.put(&to.spot, moved, width)?;
    } else {
        // Both get the size of the place where they go, so this always fits.
        let place = goal.find(&to.spot)?;
        check_kind(&actions, place, &to.spot, &from.spot)?;
        let mut other = std::mem::replace(place, moved);
        if changes_kind {
            other.links.clear();
        }
        *board(&mut profile, from.site, shape)?.find(&from.spot)? = other;
    }
    session.save(profile)
}

fn copy_item(
    session: &mut Session,
    from: &Spot,
    to: &Spot,
    replace: bool,
    target: &Target,
    at: &Where,
) -> Result<String, Problem> {
    let from = session.locate_whole(from, at)?;
    let to = goal(session, &from, to, target)?;
    let actions = session.actions()?;
    let mut profile = session.profiles[from.profile].clone();
    let old = widget_at(&profile, from.site, &from.spot).map(|widget| widget.width);
    let shape = &session.shape;
    let mut item = board(&mut profile, from.site, shape)?
        .find(&from.spot)?
        .clone();
    check_kind(&actions, &item, &from.spot, &to.spot)?;
    renew(&mut item);
    if from.spot.kind() != to.spot.kind() {
        item.links.clear();
    }
    let id = item.id.clone();
    let mut goal = board(&mut profile, to.site, shape)?;
    if goal.is_empty(&to.spot) {
        let width = width_of(&actions, &item, old);
        goal.put(&to.spot, item, width)?;
    } else if replace {
        *goal.find(&to.spot)? = item;
    } else {
        return Err(taken(&to.spot));
    }
    session.save(profile)?;
    Ok(id)
}

fn remove(session: &mut Session, places: &[Spot], at: &Where) -> Result<(), Problem> {
    let found = places.iter().map(|place| session.locate_whole(place, at));
    let found = found.collect::<Result<Vec<_>, _>>()?;
    let mut changed = session.profiles.clone();
    for found in &found {
        let profile = &mut changed[found.profile];
        board(profile, found.site, &session.shape)?.take(&found.spot)?;
    }
    for (ix, profile) in changed.into_iter().enumerate() {
        if profile != session.profiles[ix] {
            session.save(profile)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spot::tests::item;

    #[test]
    fn links_go_from_keys_to_dials_and_from_widgets_to_keys() {
        let link = |from: &str, to: &str| {
            wanted_link(
                &Shape::of(None),
                &from.parse().unwrap(),
                &to.parse().unwrap(),
            )
        };
        assert_eq!(link("key3", "dial2"), Ok(Link::Dial(1)));
        assert_eq!(link("strip0", "key8"), Ok(Link::Key(7)));
        for (from, to) in [
            ("key3", "key4"),
            ("key3", "dial5"),
            ("strip0", "key9"),
            ("strip0", "dial1"),
            ("dial1", "key1"),
            ("background", "key1"),
        ] {
            assert!(link(from, to).is_err(), "{from} {to}");
        }
    }

    #[test]
    fn a_link_that_does_nothing_now_is_told() {
        let mut linked = item("a");
        linked.links = vec![Link::Dial(1)];
        let mut page = Page {
            keys: [(0, linked.clone())].into(),
            ..Page::default()
        };
        assert_eq!(in_the_way(&page, Link::Dial(1), "a", &[]), None);
        linked.id = "b".into();
        page.keys.insert(1, linked);
        let note = in_the_way(&page, Link::Dial(1), "b", &[]).unwrap();
        assert!(note.contains("is linked to"), "{note}");
        page.dials.insert(1, item("c"));
        let note = in_the_way(&page, Link::Dial(1), "a", &[]).unwrap();
        assert!(note.contains("dial2 is in use"), "{note}");
        assert!(in_the_way(&page, Link::Key(0), "w", &[]).is_some());
        assert!(in_the_way(&page, Link::Key(2), "w", &[]).is_none());
    }
}
