// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Puts sounds on keys and pages. Every function changes a profile in memory only, so a program
//! can show the result first, and save all of it in one step.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};
use usrdeck_core::model::{DeckInfo, FORMAT, Item, Look, Page, Profile, Widget};
use usrdeck_core::soundboard::{
    Colors, Control, Made, MadePage, Names, Options, Order, Paging, Placed, Role, Sound,
};
use usrdeck_core::span::{KeySize, Spread};

/// Behind the sounds of one folder. All of them are dark enough for white letters.
const PALETTE: [&str; 10] = [
    "#7a2e3a", "#2e5a7a", "#3f6b35", "#6b4a1f", "#5a3a7a", "#1f6b66", "#7a3a62", "#4a5568",
    "#6b5f1f", "#34437a",
];

/// Where a new soundboard goes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// On new pages of the profile, after the others. For a new profile, see `new_profile`.
    Pages,
    /// On pages inside of a page. This key of it opens them.
    Folder { page: String, key: u8 },
    /// On the free keys of a page, without pages of its own.
    Free { page: String },
}

/// What was done, for people.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The id in `Profile::soundboards`.
    pub id: String,
    pub sounds: usize,
    pub new_pages: usize,
    /// The first page with a new sound.
    pub first: Option<String>,
    /// Sounds without a place, because `Place::Free` has only the keys of one page.
    pub left_over: usize,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A profile with nothing but this soundboard.
pub fn new_profile(
    name: &str,
    deck: &DeckInfo,
    options: Options,
    sounds: Vec<Sound>,
) -> Result<(Profile, Report), String> {
    let empty = Profile {
        format: FORMAT,
        id: new_id(),
        name: name.into(),
        pages: Vec::new(),
        pinned: Page::default(),
        soundboards: Vec::new(),
    };
    create(&empty, name, deck, options, sounds, Place::Pages)
}

/// The profile with a new soundboard in it.
pub fn create(
    profile: &Profile,
    name: &str,
    deck: &DeckInfo,
    options: Options,
    sounds: Vec<Sound>,
    place: Place,
) -> Result<(Profile, Report), String> {
    if sounds.is_empty() {
        return Err("there are no sounds".into());
    }
    let mut profile = profile.clone();
    let mut made = Made {
        id: new_id(),
        name: name.into(),
        options,
        ..Made::default()
    };
    if let Some(paging) = &mut made.options.paging
        && !matches!(place, Place::Folder { .. })
    {
        paging.back = None;
    }
    let home = match place {
        Place::Pages => Home::Level(None),
        Place::Free { page } => {
            made.options.paging = None;
            Home::Page(page)
        }
        Place::Folder { page, key } => {
            let on = profile.pages.iter_mut().find(|one| one.id == page);
            let on = on.ok_or("this page does not exist")?;
            if !is_open(on, &on.spread(deck.grid()), key) || key >= deck.keys() {
                return Err(format!("key {} is not free", u16::from(key) + 1));
            }
            let first = new_id();
            let item = Item {
                look: Look {
                    title: Some(name.into()),
                    ..Look::default()
                },
                ..item("builtin/folder", json!({"page": first}))
            };
            made.controls.push(Control {
                page: page.clone(),
                role: Role::Open,
                item: item.id.clone(),
            });
            on.keys.insert(key, item);
            made.pages.push(MadePage {
                id: first.clone(),
                group: String::new(),
            });
            profile.pages.push(Page {
                id: first,
                name: name.into(),
                parent: Some(page.clone()),
                ..Page::default()
            });
            Home::Level(Some(page))
        }
    };
    let mut kept = Kept::default();
    let mut report = fill(&mut profile, &mut made, deck, sounds, &home, &mut kept)?;
    report.new_pages = made.pages.len();
    profile.soundboards.push(made);
    Ok((profile, report))
}

/// Puts more sounds on the next free places of a soundboard. Those that it has already are left
/// out.
pub fn add(
    profile: &Profile,
    id: &str,
    deck: &DeckInfo,
    mut sounds: Vec<Sound>,
) -> Result<(Profile, Report), String> {
    let (mut profile, mut made) = take(profile, id)?;
    let has: HashSet<_> = made.sounds.iter().map(|it| source(&it.sound)).collect();
    sounds.retain(|sound| !has.contains(&source(sound)));
    let home = home(&profile, &made)?;
    let mut kept = Kept {
        controls: controls_now(&profile, &made, &home),
        ..Kept::default()
    };
    let report = fill(&mut profile, &mut made, deck, sounds, &home, &mut kept)?;
    profile.soundboards.push(made);
    Ok((profile, report))
}

/// Gives a soundboard other options. What the user has changed by hand on a key stays, and sounds
/// that the user has deleted do not come back.
pub fn change(
    profile: &Profile,
    id: &str,
    deck: &DeckInfo,
    options: Options,
) -> Result<(Profile, Report), String> {
    let (mut profile, mut made) = take(profile, id)?;
    let home = home(&profile, &made)?;
    let mut kept = Kept {
        controls: controls_now(&profile, &made, &home),
        ..Kept::default()
    };
    let looks = |made: &Made| -> HashMap<String, Value> {
        let groups = groups(made);
        let sounds = made.sounds.iter();
        let look = |it: &Placed| {
            (
                it.item.clone(),
                value(&sound_item(&it.sound, made, &groups)),
            )
        };
        sounds.map(look).collect()
    };
    let old = looks(&made);
    let mut options = options;
    if matches!(home, Home::Page(_)) {
        options.paging = None;
    }
    let before = std::mem::replace(&mut made.options, options);
    let new = looks(&made);
    let ids: HashSet<&String> = made.sounds.iter().map(|it| &it.item).collect();
    for page in profile.all_pages_mut() {
        for item in page.items_mut().filter(|item| ids.contains(&item.id)) {
            merge_item(item, &old[&item.id], &new[&item.id]);
        }
    }
    if is_same_layout(&before, &made.options) {
        let report = Report {
            id: made.id.clone(),
            sounds: made.sounds.len(),
            ..Report::default()
        };
        profile.soundboards.push(made);
        return Ok((profile, report));
    }

    if before.paging != made.options.paging {
        // Whoever changes the controls wants to see them.
        kept.controls.retain(|_, control| control.is_some());
    }
    // Everything is taken off and put down again. A sound that somebody has put somewhere else
    // stays there.
    let on: HashSet<String> = match &home {
        Home::Page(page) => HashSet::from([page.clone()]),
        Home::Level(_) => made.pages.iter().map(|page| page.id.clone()).collect(),
    };
    let mut items = HashMap::new();
    for page in profile
        .pages
        .iter_mut()
        .filter(|page| on.contains(&page.id))
    {
        let own = page.keys.iter().filter(|(_, item)| ids.contains(&item.id));
        for key in own.map(|(key, _)| *key).collect::<Vec<_>>() {
            let item = page.keys.remove(&key).expect("it was just there");
            items.insert(item.id.clone(), item);
        }
    }
    let (moving, staying): (Vec<_>, Vec<_>) = std::mem::take(&mut made.sounds)
        .into_iter()
        .partition(|it| items.contains_key(&it.item));
    made.sounds = staying;
    remove_controls(&mut profile, &mut made);
    let mut sounds = Vec::new();
    for placed in moving {
        let item = items.remove(&placed.item);
        kept.sounds
            .extend(item.map(|item| (source(&placed.sound), item)));
        sounds.push(placed.sound);
    }
    // Pages that are empty now can have any group, and the name that goes with it.
    let old = made.pages.iter_mut();
    let old = old.map(|page| (page.id.clone(), std::mem::take(&mut page.group)));
    let old: HashMap<String, String> = old.collect();
    for page in &mut profile.pages {
        if let Some(group) = old.get(&page.id)
            && (page.name == made.name || page.name == *group)
        {
            page.name = String::new();
        }
    }
    let count = sounds.len();
    let mut report = fill(&mut profile, &mut made, deck, sounds, &home, &mut kept)?;
    report.sounds = count - report.left_over;
    // Fewer pages are needed now.
    let spare = made.pages.iter().skip(1).map(|page| page.id.clone());
    let own: HashSet<&String> = made.controls.iter().map(|it| &it.item).collect();
    let spare: HashSet<String> = spare
        .filter(|id| {
            let page = profile.page(id);
            page.is_some_and(|page| page.items().all(|item| own.contains(&item.id)))
        })
        .collect();
    if !spare.is_empty() {
        remove_controls(&mut profile, &mut made);
        profile.pages.retain(|page| !spare.contains(&page.id));
        made.pages.retain(|page| !spare.contains(&page.id));
        put_controls(&mut profile, &mut made, deck, &home, &kept);
    }
    profile.soundboards.push(made);
    Ok((profile, report))
}

/// Where the sounds of a soundboard are.
enum Home {
    /// On pages of its own inside of this page, or outside of all folders.
    Level(Option<String>),
    /// On the keys of a page of somebody else.
    Page(String),
}

fn home(profile: &Profile, made: &Made) -> Result<Home, String> {
    if let Some(page) = made.pages.first() {
        let page = profile.page(&page.id);
        return Ok(Home::Level(page.and_then(|page| page.parent.clone())));
    }
    let ids: HashSet<&String> = made.sounds.iter().map(|it| &it.item).collect();
    let mut pages = profile.pages.iter();
    let page = pages.find(|page| page.keys.values().any(|item| ids.contains(&item.id)));
    let page = page.ok_or("all pages of this soundboard are gone")?;
    Ok(Home::Page(page.id.clone()))
}

/// The profile without the record, which goes back in at the end. Things that the user has
/// deleted are gone from the record.
fn take(profile: &Profile, id: &str) -> Result<(Profile, Made), String> {
    let mut profile = profile.clone();
    let mut boards = profile.soundboards.iter();
    let at = boards.position(|made| made.id == id);
    let mut made = profile
        .soundboards
        .remove(at.ok_or("there is no such soundboard")?);
    let there: HashSet<&String> = profile
        .all_pages()
        .flat_map(Page::items)
        .map(|item| &item.id)
        .collect();
    made.sounds.retain(|it| there.contains(&it.item));
    made.pages.retain(|page| profile.page(&page.id).is_some());
    Ok((profile, made))
}

fn source(sound: &Sound) -> (String, String) {
    (sound.board.clone(), sound.source.clone())
}

fn is_same_layout(old: &Options, new: &Options) -> bool {
    old.order == new.order
        && old.pages_by_group == new.pages_by_group
        && old.keys == new.keys
        && old.paging == new.paging
        && (old.names == new.names || new.order != Order::Name)
}

/// Nothing at all is on this key, and no larger item covers it.
fn is_open(page: &Page, spread: &Spread, key: u8) -> bool {
    page.is_key_free(key) && !spread.is_covered(key)
}

fn item(action: &str, settings: Value) -> Item {
    Item {
        id: new_id(),
        action: action.into(),
        settings,
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: KeySize::default(),
    }
}

/// All folders of the sounds, in the order of their names, for their colors.
fn groups(made: &Made) -> BTreeMap<String, usize> {
    let mut names: Vec<_> = made
        .sounds
        .iter()
        .map(|it| it.sound.group.clone())
        .collect();
    names.sort();
    names.dedup();
    let numbered = names.into_iter().enumerate();
    numbered.map(|(at, name)| (name, at)).collect()
}

/// What the sound is called with these options.
pub fn title<'a>(sound: &'a Sound, options: &Options) -> &'a str {
    match (options.names, &sound.tag) {
        (Names::Tags, Some(tag)) => tag,
        _ => &sound.name,
    }
}

fn sound_item(sound: &Sound, made: &Made, groups: &BTreeMap<String, usize>) -> Item {
    let options = &made.options;
    let mut settings = options.settings.clone();
    if sound.board.is_empty() {
        settings.insert("file".into(), json!(sound.source));
        if let Some(boost) = sound.boost.filter(|_| options.evens_out) {
            settings.insert("boost".into(), json!(boost));
        }
    } else {
        settings.insert("board".into(), json!(sound.board));
        settings.insert(format!("sound_{}", sound.board), json!(sound.source));
    }
    let cover = sound.picture.clone().filter(|_| options.covers);
    if cover.is_some() {
        settings.insert("cover".into(), json!(true));
    }
    let background = match &options.colors {
        Colors::None => None,
        Colors::One(color) => Some(color.clone()),
        Colors::ByGroup => {
            let at = groups.get(&sound.group).copied().unwrap_or_default();
            Some(PALETTE[at % PALETTE.len()].into())
        }
    };
    Item {
        look: Look {
            title: Some(title(sound, options).into()),
            icon: cover.or_else(|| options.icon.clone()),
            background,
            hide_title: options.hide_title,
            ..Look::default()
        },
        ..item("soundboard/play", Value::Object(settings))
    }
}

fn value(item: &Item) -> Value {
    let mut value = serde_json::to_value(item).unwrap_or_default();
    if let Some(fields) = value.as_object_mut() {
        fields.remove("id");
    }
    value
}

/// Only what is still as it was made gets the new value.
fn merge(mine: Option<&Value>, old: Option<&Value>, new: Option<&Value>) -> Option<Value> {
    if let (Some(Value::Object(mine)), Some(Value::Object(new))) = (mine, new) {
        let empty = serde_json::Map::new();
        let old = old.and_then(Value::as_object).unwrap_or(&empty);
        let mut keys: Vec<&String> = mine.keys().chain(new.keys()).collect();
        keys.sort();
        keys.dedup();
        let merged = keys.into_iter().filter_map(|key| {
            let value = merge(mine.get(key), old.get(key), new.get(key));
            value.map(|value| (key.clone(), value))
        });
        return Some(Value::Object(merged.collect()));
    }
    if mine == old { new } else { mine }.cloned()
}

fn merge_item(item: &mut Item, old: &Value, new: &Value) {
    let merged = merge(Some(&value(item)), Some(old), Some(new));
    let Some(Value::Object(mut fields)) = merged else {
        return;
    };
    fields.insert("id".into(), json!(item.id));
    if let Ok(merged) = serde_json::from_value(Value::Object(fields)) {
        *item = merged;
    }
}

fn sort(sounds: &mut [Sound], options: &Options) {
    let name = |sound: &Sound| natural(title(sound, options));
    match options.order {
        Order::Added => {}
        Order::Name => sounds.sort_by_cached_key(name),
        Order::Folder => {
            sounds.sort_by_cached_key(|sound| (natural(&sound.group), name(sound)));
        }
        Order::Date => sounds.sort_by_cached_key(|sound| (Reverse(sound.date), name(sound))),
    }
    if options.pages_by_group {
        // The order inside of each folder stays.
        sounds.sort_by_cached_key(|sound| natural(&sound.group));
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u64),
    Text(String),
}

/// So that `take 2` comes before `take 10`.
fn natural(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let text = text.to_lowercase();
    let mut rest = text.as_str();
    while let Some(first) = rest.chars().next() {
        let is_number = first.is_ascii_digit();
        let end = rest.find(|it: char| it.is_ascii_digit() != is_number);
        let (part, after) = rest.split_at(end.unwrap_or(rest.len()));
        parts.push(match part.parse() {
            Ok(number) if is_number => Part::Number(number),
            _ => Part::Text(part.into()),
        });
        rest = after;
    }
    parts
}

fn fill(
    profile: &mut Profile,
    made: &mut Made,
    deck: &DeckInfo,
    mut sounds: Vec<Sound>,
    home: &Home,
    kept: &mut Kept,
) -> Result<Report, String> {
    sort(&mut sounds, &made.options);
    let options = made.options.clone();
    let keys = sound_keys(&options, deck)?;
    let mut report = Report {
        id: made.id.clone(),
        ..Report::default()
    };
    // The colors of folders need all of them.
    let first_new = made.sounds.len();
    made.sounds.extend(sounds.into_iter().map(|sound| Placed {
        item: String::new(),
        sound,
    }));
    let groups = groups(made);
    let mut places: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    let mut has_sounds: HashSet<String> = HashSet::new();
    let own: Vec<MadePage> = match home {
        Home::Page(id) => vec![MadePage {
            id: id.clone(),
            group: String::new(),
        }],
        Home::Level(_) => made.pages.clone(),
    };
    let by_group = options.pages_by_group && matches!(home, Home::Level(_));
    let ids: HashSet<&String> = made.sounds[..first_new].iter().map(|it| &it.item).collect();
    let mut blank = Vec::new();
    for page in &own {
        let Some(on) = profile.page(&page.id) else {
            continue;
        };
        let spread = on.spread(deck.grid());
        let open = keys.iter().filter(|key| is_open(on, &spread, **key));
        let open: Vec<(String, u8)> = open.map(|key| (page.id.clone(), *key)).collect();
        if on.keys.values().any(|item| ids.contains(&item.id)) {
            has_sounds.insert(page.id.clone());
        }
        if by_group && !has_sounds.contains(&page.id) {
            blank.push((page.id.clone(), open));
            continue;
        }
        let group = if by_group {
            page.group.clone()
        } else {
            String::new()
        };
        places.entry(group).or_default().extend(open);
    }
    // The first free place is at the end, where it is quick to take.
    places.values_mut().for_each(|places| places.reverse());
    blank.reverse();

    let level = match home {
        Home::Level(parent) => Some(parent.clone()),
        Home::Page(_) => None,
    };
    let mut at: HashMap<String, usize> = HashMap::new();
    for (ix, page) in profile.pages.iter().enumerate() {
        at.insert(page.id.clone(), ix);
    }
    let mut left_over = HashSet::new();
    for number in first_new..made.sounds.len() {
        let sound = made.sounds[number].sound.clone();
        let group = if by_group {
            sound.group.clone()
        } else {
            String::new()
        };
        let places = places.entry(group.clone()).or_default();
        if places.is_empty()
            && let Some(parent) = &level
        {
            if let Some((id, mut open)) = blank.pop() {
                let page = made.pages.iter_mut().find(|page| page.id == id);
                if let Some(page) = page {
                    page.group.clone_from(&group);
                }
                open.reverse();
                *places = open;
            }
            if places.is_empty() {
                let id = new_id();
                at.insert(id.clone(), profile.pages.len());
                profile.pages.push(Page {
                    id: id.clone(),
                    parent: parent.clone(),
                    ..Page::default()
                });
                made.pages.push(MadePage {
                    id: id.clone(),
                    group: group.clone(),
                });
                report.new_pages += 1;
                *places = keys.iter().rev().map(|key| (id.clone(), *key)).collect();
            }
        }
        let Some((page, key)) = places.pop() else {
            left_over.insert(number);
            continue;
        };
        let old = kept.sounds.remove(&source(&sound));
        let item = old.unwrap_or_else(|| sound_item(&sound, made, &groups));
        made.sounds[number].item.clone_from(&item.id);
        report.first.get_or_insert_with(|| page.clone());
        report.sounds += 1;
        profile.pages[at[&page]].keys.insert(key, item);
    }
    report.left_over = left_over.len();
    let mut number = 0;
    made.sounds.retain(|_| {
        number += 1;
        !left_over.contains(&(number - 1))
    });
    order_pages(profile, made, by_group);
    name_pages(profile, made);
    remove_controls(profile, made);
    put_controls(profile, made, deck, home, kept);
    Ok(report)
}

/// The keys for sounds on a page, without those of the controls.
fn sound_keys(options: &Options, deck: &DeckInfo) -> Result<Vec<u8>, String> {
    // Touch keys have no picture.
    let most = deck.columns.saturating_mul(deck.rows);
    let paging = options.paging.clone().unwrap_or_default();
    let taken = [
        paging.previous,
        paging.next,
        paging.number,
        paging.back,
        paging.stop,
    ];
    let mut keys = match options.keys.is_empty() {
        true => (0..most).collect(),
        false => options.keys.clone(),
    };
    let mut seen = HashSet::new();
    keys.retain(|key| *key < most && !taken.contains(&Some(*key)) && seen.insert(*key));
    match keys.is_empty() {
        true => Err("no key is left for the sounds".into()),
        false => Ok(keys),
    }
}

/// New pages of a folder come after its others, and all pages of the soundboard follow each other.
fn order_pages(profile: &mut Profile, made: &mut Made, by_group: bool) {
    if by_group {
        made.pages.sort_by_cached_key(|page| natural(&page.group));
    }
    let own: HashMap<&String, usize> = made.pages.iter().map(|page| &page.id).zip(0..).collect();
    let Some(first) = profile
        .pages
        .iter()
        .position(|page| own.contains_key(&page.id))
    else {
        return;
    };
    let all = std::mem::take(&mut profile.pages);
    let (mut mine, others): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|page| own.contains_key(&page.id));
    mine.sort_by_key(|page| own[&page.id]);
    profile.pages = others;
    let first = first.min(profile.pages.len());
    profile.pages.splice(first..first, mine);
}

/// Pages that the user has named keep their name.
fn name_pages(profile: &mut Profile, made: &Made) {
    let name = |page: &MadePage| match page.group.is_empty() {
        true => made.name.clone(),
        false => page.group.clone(),
    };
    let names = made.pages.iter().map(|page| (&page.id, name(page)));
    let names: HashMap<&String, String> = names.collect();
    for page in profile.pages.iter_mut().filter(|page| page.name.is_empty()) {
        if let Some(name) = names.get(&page.id) {
            page.name.clone_from(name);
        }
    }
}

/// What was there before, so nothing that the user has done gets lost.
#[derive(Default)]
struct Kept {
    /// By their `source`.
    sounds: HashMap<(String, String), Item>,
    /// By the page. None: the user has deleted it.
    controls: HashMap<(String, Role), Option<Old>>,
}

struct Old {
    item: Item,
    /// As it was made.
    made: Value,
    /// Where it is, and where it was put.
    at: u8,
    put: u8,
}

fn controls_now(
    profile: &Profile,
    made: &Made,
    home: &Home,
) -> HashMap<(String, Role), Option<Old>> {
    let pages: HashMap<&String, &Page> = profile.pages.iter().map(|it| (&it.id, it)).collect();
    let recorded = made.controls.iter();
    let ids = recorded.map(|it| ((it.page.clone(), it.role), &it.item));
    let ids: HashMap<(String, Role), &String> = ids.collect();
    let mut old = HashMap::new();
    for wanted in controls(profile, made, home) {
        let of = (wanted.page.clone(), wanted.role);
        // Without a record, there was no room for it.
        let Some(id) = ids.get(&of) else { continue };
        let found = pages.get(&wanted.page).and_then(|page| {
            let widgets = page.strip.iter();
            let widgets = widgets.map(|widget| (widget.dials.first(), &widget.item));
            let widgets = widgets.filter_map(|(dial, item)| Some((*dial?, item)));
            let places = page.keys.iter().chain(&page.dials);
            let mut places = places.map(|(at, item)| (*at, item)).chain(widgets);
            places.find(|(_, item)| item.id == **id)
        });
        let found = found.map(|(at, item)| Old {
            item: item.clone(),
            made: value(&wanted.item),
            at,
            put: wanted.at,
        });
        old.insert(of, found);
    }
    old
}

struct Wanted {
    page: String,
    role: Role,
    at: u8,
    item: Item,
}

/// The controls of all pages, as they are made.
fn controls(profile: &Profile, made: &Made, home: &Home) -> Vec<Wanted> {
    let (Some(paging), Home::Level(parent)) = (&made.options.paging, home) else {
        return Vec::new();
    };
    let level = profile.pages.iter().filter(|page| page.parent == *parent);
    // `next` goes through all pages of the level, also those that are not of this soundboard.
    let is_alone = level.count() == made.pages.len();
    let count = made.pages.len();
    let mut all = Vec::new();
    for (at, page) in made.pages.iter().enumerate() {
        let mut want = |role, at: Option<u8>, item: Item| {
            let page = page.id.clone();
            all.extend(at.map(|at| Wanted {
                page,
                role,
                at,
                item,
            }));
        };
        let turn = |to: Option<usize>, name: &str| {
            let to = to?;
            let to = match is_alone && paging.wraps {
                true => json!(name),
                false => json!(made.pages[to].id),
            };
            let icon = match name {
                "next" => "ph-bold:caret-right",
                _ => "ph-bold:caret-left",
            };
            Some(Item {
                look: Look {
                    icon: Some(icon.into()),
                    hide_title: true,
                    ..Look::default()
                },
                ..item("builtin/page", json!({"to": to}))
            })
        };
        let before = at.checked_sub(1).or(paging.wraps.then_some(count - 1));
        let after = Some(at + 1).filter(|at| *at < count);
        let after = after.or(paging.wraps.then_some(0));
        if count > 1 {
            if let Some(item) = turn(before, "previous") {
                want(Role::Previous, paging.previous, item);
            }
            if let Some(item) = turn(after, "next") {
                want(Role::Next, paging.next, item);
            }
        }
        let number = Look {
            title: Some(format!("{}/{count}", at + 1)),
            ..Look::default()
        };
        // Without an action, an item only shows its look.
        let show = Item {
            look: number.clone(),
            ..item("", json!({}))
        };
        want(Role::Number, paging.number, show);
        let turner = Item {
            look: number,
            ..item("builtin/page", json!({"to": "next"}))
        };
        want(Role::Dial, paging.dial, turner);
        if parent.is_some() {
            want(
                Role::Back,
                paging.back,
                item("builtin/folder-back", json!({})),
            );
        }
        want(
            Role::Stop,
            paging.stop,
            item("soundboard/stop", stop_settings(made)),
        );
    }
    all
}

/// It stops the sounds where they play.
fn stop_settings(made: &Made) -> Value {
    let board = made.sounds.first().map(|it| it.sound.board.as_str());
    match board {
        Some(board) if !board.is_empty() => json!({"board": board}),
        _ => json!({}),
    }
}

/// Takes off the controls, to put them down again for other pages.
fn remove_controls(profile: &mut Profile, made: &mut Made) {
    let own = made.controls.iter().filter(|it| it.role != Role::Open);
    let own: HashSet<String> = own.map(|it| it.item.clone()).collect();
    let pages: HashSet<&String> = made.pages.iter().map(|page| &page.id).collect();
    for page in &mut profile.pages {
        if pages.contains(&page.id) {
            page.keys.retain(|_, item| !own.contains(&item.id));
            page.dials.retain(|_, item| !own.contains(&item.id));
            page.strip.retain(|widget| !own.contains(&widget.item.id));
        }
    }
    made.controls.retain(|it| it.role == Role::Open);
}

/// Only on free places: something that the user has put there is worth more.
fn put_controls(profile: &mut Profile, made: &mut Made, deck: &DeckInfo, home: &Home, kept: &Kept) {
    let wanted = controls(profile, made, home);
    let at: HashMap<String, usize> = profile
        .pages
        .iter()
        .enumerate()
        .map(|(ix, page)| (page.id.clone(), ix))
        .collect();
    for Wanted {
        page,
        role,
        at: mut place,
        mut item,
    } in wanted
    {
        let on = &mut profile.pages[at[&page]];
        let spread = on.spread(deck.grid());
        match kept.controls.get(&(page.clone(), role)) {
            None => {}
            Some(None) => continue,
            Some(Some(old)) => {
                let new = value(&item);
                item = old.item.clone();
                merge_item(&mut item, &old.made, &new);
                if old.put == place && role != Role::Dial && is_open(on, &spread, old.at) {
                    place = old.at;
                }
            }
        }
        let id = item.id.clone();
        if role == Role::Dial {
            if place >= deck.dials || on.dial(place).is_some() {
                continue;
            }
            match deck.strip {
                Some((width, _)) => {
                    let part = width / u32::from(deck.dials);
                    let x = part * u32::from(place);
                    if !on.is_free(x, part, None) {
                        continue;
                    }
                    on.strip.push(Widget {
                        x,
                        width: part,
                        dials: vec![place],
                        item,
                    });
                }
                None => {
                    on.dials.insert(place, item);
                }
            }
        } else {
            if place >= deck.keys() || !is_open(on, &spread, place) {
                continue;
            }
            on.keys.insert(place, item);
        }
        made.controls.push(Control {
            page,
            role,
            item: id,
        });
    }
}

/// Controls in the last row, for the start: previous, the page number, next, and "Stop all". On a
/// deck with dials, the last dial turns the pages, and the keys are left for sounds.
pub fn usual_paging(deck: &DeckInfo) -> Paging {
    let keys = deck.columns.saturating_mul(deck.rows);
    let row = keys.saturating_sub(deck.columns);
    let has_dials = deck.dials > 0;
    Paging {
        previous: (!has_dials && keys > 2).then_some(row),
        next: (!has_dials && keys > 2).then_some(keys.saturating_sub(1)),
        number: (!has_dials && deck.columns > 4).then_some(row + 1),
        back: None,
        stop: (keys > 6).then_some(if has_dials { keys - 1 } else { keys - 2 }),
        dial: deck.dials.checked_sub(1),
        wraps: true,
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
