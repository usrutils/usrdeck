// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Profiles and pages.

use serde_json::Value;
use usrdeck_core::block::Block;
use usrdeck_core::ipc::Call;
use usrdeck_core::model::{FORMAT, Page, Profile};
use usrdeck_core::provider::Command as Order;

use crate::cli::{Cli, InProfile, PageCommand, ProfileCommand};
use crate::client::Client;
use crate::session::{Session, page_position};
use crate::spot::{new_id, renew};
use crate::{Problem, done, json, print, words};

fn name(text: &str) -> Result<String, Problem> {
    let text = text.trim();
    if text.is_empty() {
        return Err("a name cannot be empty".into());
    }
    Ok(text.into())
}

/// For something new. The id alone, so that a script can go on with it.
pub fn print_new(cli: &Cli, id: &str) -> Result<(), Problem> {
    print(cli, &json!({ "id": id }), id)
}

pub fn profile(cli: &Cli, client: &mut Client, command: &ProfileCommand) -> Result<(), Problem> {
    let mut session = Session::open(client)?;
    let copy = |wanted: &str| -> Result<Profile, Problem> {
        Ok(session.profiles[session.profile(Some(wanted))?].clone())
    };
    match command {
        ProfileCommand::List => {
            let open = &session.status.profile;
            let short = session.profiles.iter().map(|profile| {
                json!({
                    "id": profile.id,
                    "name": profile.name,
                    "pages": profile.pages.len(),
                    "open": profile.id == *open,
                })
            });
            let names = session.profiles.iter();
            let names = names.map(|p| (p.id.as_str(), p.name.clone()));
            print(cli, &short.collect(), &words::list(names, open))
        }
        ProfileCommand::Show { profile } => {
            let profile = &session.profiles[session.profile(profile.as_deref())?];
            print(cli, &json(profile)?, &words::profile(profile))
        }
        ProfileCommand::Switch { profile } => {
            let id = copy(profile)?.id;
            done(cli, session.client, Call::Command(Order::Profile { id }))
        }
        ProfileCommand::New { name: text } => {
            let profile = Profile {
                format: FORMAT,
                id: new_id(),
                name: name(text)?,
                pages: vec![new_page("Page 1".into(), None)],
                pinned: Page::default(),
                soundboards: Vec::new(),
            };
            add(cli, &mut session, profile)
        }
        ProfileCommand::Rename {
            profile,
            name: text,
        } => {
            let mut profile = copy(profile)?;
            profile.name = name(text)?;
            session.save(profile)?;
            print(cli, &Value::Null, "")
        }
        ProfileCommand::Duplicate {
            profile,
            name: text,
        } => {
            let mut profile = copy(profile)?;
            profile.id = new_id();
            profile.name = match text {
                Some(text) => name(text)?,
                None => format!("{} copy", profile.name),
            };
            // Pages keep their ids, since they need to be unique only in here. So actions that
            // open a page still find it, and folders their page.
            let before = profile.ids();
            for item in profile.all_pages_mut().flat_map(Page::items_mut) {
                renew(item);
            }
            profile.follow_ids(&before);
            // What one condition may do, its copy may not.
            for page in profile.all_pages_mut() {
                let tests = page.blocks.iter_mut().flat_map(Block::tests_mut);
                tests.for_each(|test| test.id = new_id());
            }
            add(cli, &mut session, profile)
        }
        ProfileCommand::Delete { profile } => {
            let id = copy(profile)?.id;
            if session.profiles.len() < 2 {
                return Err("the last profile stays".into());
            }
            done(cli, session.client, Call::DeleteProfile { id })
        }
    }
}

fn add(cli: &Cli, session: &mut Session, profile: Profile) -> Result<(), Problem> {
    let id = profile.id.clone();
    session.client.call(Call::SaveProfile(profile))?;
    print_new(cli, &id)
}

fn new_page(name: String, parent: Option<String>) -> Page {
    Page {
        id: new_id(),
        name,
        parent,
        ..Page::default()
    }
}

/// `Page 3`, or the next number that no page has.
fn free_name(profile: &Profile) -> String {
    let is_free = |name: &String| profile.pages.iter().all(|page| page.name != *name);
    let mut names = (profile.pages.len() + 1..).map(|number| format!("Page {number}"));
    names.find(is_free).unwrap_or_default()
}

pub fn page(cli: &Cli, client: &mut Client, command: &PageCommand) -> Result<(), Problem> {
    let order = match command {
        PageCommand::Next => Some(Order::NextPage),
        PageCommand::Previous => Some(Order::PreviousPage),
        PageCommand::Parent => Some(Order::ParentPage),
        _ => None,
    };
    if let Some(order) = order {
        return done(cli, client, Call::Command(order));
    }
    let mut session = Session::open(client)?;
    let copy = |at: &InProfile| -> Result<Profile, Problem> {
        Ok(session.profiles[session.profile(at.profile.as_deref())?].clone())
    };
    let id_of = |profile: &Profile, wanted: &str| -> Result<String, Problem> {
        Ok(profile.pages[page_position(profile, wanted)?].id.clone())
    };
    match command {
        PageCommand::List { at } => {
            let profile = copy(at)?;
            let is_open = profile.id == session.status.profile;
            let open = if is_open { &session.status.page } else { "" };
            let short = profile.pages.iter().map(|page| {
                json!({
                    "id": page.id,
                    "name": page.name,
                    "parent": page.parent,
                    "open": page.id == open,
                })
            });
            let names = profile.pages.iter().map(|page| {
                let path = profile.path(&page.id);
                let names: Vec<_> = path.iter().map(|page| page.name.as_str()).collect();
                (page.id.as_str(), names.join(" / "))
            });
            print(cli, &short.collect(), &words::list(names, open))
        }
        PageCommand::Switch { page } => {
            let id = id_of(&copy(&InProfile::default())?, page)?;
            done(cli, session.client, Call::Command(Order::Page { id }))
        }
        PageCommand::New {
            name: text,
            inside,
            at,
        } => {
            let mut profile = copy(at)?;
            let parent = inside.as_ref().map(|page| id_of(&profile, page));
            let text = match text {
                Some(text) => name(text)?,
                None => free_name(&profile),
            };
            let page = new_page(text, parent.transpose()?);
            let id = page.id.clone();
            profile.pages.push(page);
            session.save(profile)?;
            print_new(cli, &id)
        }
        PageCommand::Rename {
            page,
            name: text,
            at,
        } => {
            let mut profile = copy(at)?;
            let ix = page_position(&profile, page)?;
            profile.pages[ix].name = name(text)?;
            session.save(profile)?;
            print(cli, &Value::Null, "")
        }
        PageCommand::Duplicate {
            page,
            name: text,
            at,
        } => {
            let mut profile = copy(at)?;
            let ix = page_position(&profile, page)?;
            let mut page = profile.pages[ix].clone();
            page.id = new_id();
            page.name = match text {
                Some(text) => name(text)?,
                None => format!("{} copy", page.name),
            };
            for item in page.items_mut() {
                renew(item);
            }
            for show in &mut page.shows {
                show.id = new_id();
            }
            for block in &mut page.blocks {
                block.id = new_id();
                block.tests_mut().for_each(|test| test.id = new_id());
            }
            let id = page.id.clone();
            profile.pages.insert(ix + 1, page);
            session.save(profile)?;
            print_new(cli, &id)
        }
        PageCommand::Move {
            page,
            position,
            inside,
            out,
            at,
        } => {
            let mut profile = copy(at)?;
            let id = id_of(&profile, page)?;
            let folder = inside.as_ref().map(|page| id_of(&profile, page));
            let folder = match folder.transpose()? {
                Some(folder) => Some(Some(folder)),
                None => out.then_some(None),
            };
            move_page(&mut profile, &id, position.map(usize::from), folder)?;
            session.save(profile)?;
            print(cli, &Value::Null, "")
        }
        PageCommand::Delete {
            page,
            with_folders,
            at,
        } => {
            let mut profile = copy(at)?;
            let id = id_of(&profile, page)?;
            delete_page(&mut profile, &id, *with_folders)?;
            session.save(profile)?;
            print(cli, &Value::Null, "")
        }
        PageCommand::Next | PageCommand::Previous | PageCommand::Parent => Ok(()),
    }
}

/// `position` counts from 1 among the pages of the same folder. `folder` is None when it stays the
/// same.
fn move_page(
    profile: &mut Profile,
    id: &str,
    position: Option<usize>,
    folder: Option<Option<String>>,
) -> Result<(), String> {
    let ix = profile.pages.iter().position(|page| page.id == id);
    let mut page = profile.pages[ix.unwrap_or_default()].clone();
    if let Some(folder) = folder {
        if let Some(folder) = &folder
            && (folder == id || profile.inside(id).contains(folder.as_str()))
        {
            return Err("a page cannot be a folder on itself".into());
        }
        page.parent = folder;
    }
    let mut others = profile.pages.iter().filter(|page| page.id != id);
    if page.parent.is_some() && !others.any(|page| page.parent.is_none()) {
        return Err("the last page outside of all folders stays there".into());
    }
    profile.pages.retain(|page| page.id != id);
    let level = profile.pages.iter().enumerate();
    let mut level = level.filter(|(_, other)| other.parent == page.parent);
    let next = position.and_then(|position| level.nth(position.saturating_sub(1)));
    let ix = next.map_or(profile.pages.len(), |(ix, _)| ix);
    profile.pages.insert(ix, page);
    Ok(())
}

fn delete_page(profile: &mut Profile, id: &str, with_folders: bool) -> Result<(), String> {
    let inside: Vec<String> = profile.inside(id).into_iter().map(Into::into).collect();
    if !inside.is_empty() && !with_folders {
        return Err(format!(
            "there are {} more pages inside of it, --with-folders deletes them too",
            inside.len()
        ));
    }
    let is_gone = |page: &Page| page.id == id || inside.contains(&page.id);
    let mut left = profile.pages.iter().filter(|page| !is_gone(page));
    if !left.any(|page| page.parent.is_none()) {
        return Err("the last page stays".into());
    }
    profile.pages.retain(|page| !is_gone(page));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(pages: &[(&str, Option<&str>)]) -> Profile {
        let page = |(id, parent): &(&str, Option<&str>)| Page {
            id: (*id).into(),
            parent: parent.map(Into::into),
            ..Page::default()
        };
        Profile {
            format: FORMAT,
            id: "p".into(),
            name: "P".into(),
            pages: pages.iter().map(page).collect(),
            pinned: Page::default(),
            soundboards: Vec::new(),
        }
    }

    fn ids(profile: &Profile) -> String {
        profile.pages.iter().map(|page| page.id.as_str()).collect()
    }

    #[test]
    fn positions_count_in_the_folder() {
        let mut all = profile(&[("a", None), ("x", Some("a")), ("b", None), ("c", None)]);
        move_page(&mut all, "c", Some(2), None).unwrap();
        assert_eq!(ids(&all), "axcb");
        move_page(&mut all, "a", None, None).unwrap();
        assert_eq!(ids(&all), "xcba");
        move_page(&mut all, "b", Some(1), Some(Some("a".into()))).unwrap();
        assert_eq!(ids(&all), "bxca");
        assert_eq!(all.pages[0].parent.as_deref(), Some("a"));
        assert!(move_page(&mut all, "a", None, Some(Some("b".into()))).is_err());
        move_page(&mut all, "b", Some(9), Some(None)).unwrap();
        assert_eq!(ids(&all), "xcab");
    }

    #[test]
    fn a_page_outside_of_folders_stays() {
        let mut all = profile(&[("a", None), ("x", Some("a")), ("b", None)]);
        assert!(delete_page(&mut all, "a", false).is_err());
        delete_page(&mut all, "a", true).unwrap();
        assert_eq!(ids(&all), "b");
        assert!(delete_page(&mut all, "b", true).is_err());
    }
}
