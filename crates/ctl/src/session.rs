// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The profiles as the daemon has them now, where things are in them, and saving a change.

use usrdeck_core::action::ActionInfo;
use usrdeck_core::ipc::{Call, Status};
use usrdeck_core::model::{Item, Page, Profile};
use usrdeck_core::show::Show;
use usrdeck_core::span::{Grid, Spread};

use crate::Problem;
use crate::cli::{OnPage, Where};
use crate::client::Client;
use crate::conditions::has_item;
use crate::spot::{Board, Shape, Spot, name_of, no_item};

pub struct Session<'a> {
    pub client: &'a mut Client,
    pub status: Status,
    pub profiles: Vec<Profile>,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageAt {
    Page(usize),
    Pinned,
}

/// Somewhere in a profile where items can be. The numbers are places in the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub page: PageAt,
    /// The slideshow and the slide.
    pub slide: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub profile: usize,
    pub site: Site,
    /// Never an id.
    pub spot: Spot,
    /// The id of an extra action or menu button of the item there.
    pub part: Option<String>,
}

/// The id wins, then the exact name, then the name in any case.
pub fn find<'a, T>(
    entries: &'a [T],
    wanted: &str,
    what: &str,
    keys: impl Fn(&T) -> (&str, &str),
) -> Result<&'a T, Problem> {
    let lower = wanted.to_lowercase();
    let by_id = entries.iter().find(|entry| keys(entry).0 == wanted);
    let by_name = || {
        let exact: Vec<_> = entries.iter().filter(|e| keys(e).1 == wanted).collect();
        if exact.is_empty() {
            let is_like = |entry: &&T| keys(entry).1.to_lowercase() == lower;
            entries.iter().filter(is_like).collect()
        } else {
            exact
        }
    };
    let found = by_id.map_or_else(by_name, |entry| vec![entry]);
    match found[..] {
        [entry] => Ok(entry),
        [] => Err(Problem::Failed(format!("there is no {what} {wanted}"))),
        _ => Err(Problem::Failed(format!(
            "there are several called {wanted}, use the id"
        ))),
    }
}

/// Like `find`, with the place in the list.
fn position<T>(
    entries: &[T],
    wanted: &str,
    what: &str,
    keys: impl Fn(&T) -> (&str, &str),
) -> Result<usize, Problem> {
    let found = find(entries, wanted, what, &keys)?;
    let mut all = entries.iter();
    Ok(all
        .position(|entry| std::ptr::eq(entry, found))
        .unwrap_or_default())
}

pub fn page_position(profile: &Profile, wanted: &str) -> Result<usize, Problem> {
    position(&profile.pages, wanted, "page", |page| {
        (&page.id, &page.name)
    })
}

pub fn show_position(page: &Page, wanted: &str) -> Result<usize, Problem> {
    position(&page.shows, wanted, "slideshow", |show| {
        (&show.id, &show.name)
    })
}

pub fn page_of(profile: &Profile, at: PageAt) -> &Page {
    match at {
        PageAt::Page(ix) => &profile.pages[ix],
        PageAt::Pinned => &profile.pinned,
    }
}

pub fn page_mut(profile: &mut Profile, at: PageAt) -> &mut Page {
    match at {
        PageAt::Page(ix) => &mut profile.pages[ix],
        PageAt::Pinned => &mut profile.pinned,
    }
}

/// Everything on a page or slide, with its place. Dials of a slide do not exist.
pub fn items(profile: &Profile, site: Site) -> Vec<(Spot, &Item)> {
    let page = page_of(profile, site.page);
    let (keys, dials, strip, background) = match site.slide {
        None => (
            &page.keys,
            Some(&page.dials),
            &page.strip,
            page.strip_background.as_ref(),
        ),
        Some((show, slide)) => {
            let slides = page.shows.get(show).map(|show| &show.slides);
            let Some(slide) = slides.and_then(|slides| slides.get(slide)) else {
                return Vec::new();
            };
            (&slide.keys, None, &slide.strip, None)
        }
    };
    let keys = keys.iter().map(|(key, item)| (Spot::Key(*key), item));
    let dials = dials.into_iter().flatten();
    let dials = dials.map(|(dial, item)| (Spot::Dial(*dial), item));
    let widgets = strip.iter();
    let widgets = widgets.map(|widget| (Spot::Strip(widget.x), &widget.item));
    let background = background.map(|item| (Spot::Background, item));
    keys.chain(dials).chain(widgets).chain(background).collect()
}

fn sites(profile: &Profile) -> Vec<Site> {
    let pages = (0..profile.pages.len()).map(PageAt::Page);
    let mut all = Vec::new();
    for page in pages.chain([PageAt::Pinned]) {
        all.push(Site { page, slide: None });
        for (ix, Show { slides, .. }) in page_of(profile, page).shows.iter().enumerate() {
            let slides = 0..slides.len();
            all.extend(slides.map(|slide| Site {
                page,
                slide: Some((ix, slide)),
            }));
        }
    }
    all
}

/// Which items cover more than their own key there.
pub fn spread(profile: &Profile, site: Site, grid: Grid) -> Spread {
    let page = page_of(profile, site.page);
    let Some((show, slide)) = site.slide else {
        return page.spread(grid);
    };
    let show = &page.shows[show];
    let slide = show.slides.get(slide);
    slide.map_or_else(Spread::default, |slide| {
        Spread::new(&slide.keys, [show.keys.as_slice()].into_iter(), grid)
    })
}

pub fn board<'a>(
    profile: &'a mut Profile,
    site: Site,
    shape: &'a Shape,
) -> Result<Board<'a>, Problem> {
    let page = page_mut(profile, site.page);
    Ok(match site.slide {
        None => Board::of_page(page, shape),
        Some((show, slide)) => Board::of_slide(&mut page.shows[show], slide, shape)?,
    })
}

/// In words, for messages.
pub fn site_name(profile: &Profile, site: Site) -> String {
    let page = page_of(profile, site.page);
    let name = match site.page {
        PageAt::Page(_) => format!("the page {}", page.name),
        PageAt::Pinned => "all pages".into(),
    };
    match site.slide {
        None => name,
        Some((show, slide)) => format!(
            "slide {} of {} on {name}",
            slide + 1,
            name_of(&page.shows[show])
        ),
    }
}

impl<'a> Session<'a> {
    pub fn open(client: &'a mut Client) -> Result<Self, Problem> {
        let status: Status = client.get(Call::Status)?;
        let profiles = client.get(Call::Profiles)?;
        let shape = Shape::of(status.layout());
        Ok(Self {
            client,
            status,
            profiles,
            shape,
        })
    }

    pub fn actions(&mut self) -> Result<Vec<ActionInfo>, Problem> {
        self.client.get(Call::Actions)
    }

    /// Without a name the open one.
    pub fn profile(&self, wanted: Option<&str>) -> Result<usize, Problem> {
        let wanted = wanted.unwrap_or(&self.status.profile);
        position(&self.profiles, wanted, "profile", |profile| {
            (&profile.id, &profile.name)
        })
    }

    /// The profile and the page. Without names the open ones. In another profile it is the first
    /// page.
    pub fn page(&self, at: &OnPage) -> Result<(usize, PageAt), Problem> {
        let ix = self.profile(at.profile.as_deref())?;
        let profile = &self.profiles[ix];
        let page = match &at.page {
            _ if at.pinned => PageAt::Pinned,
            Some(wanted) => PageAt::Page(page_position(profile, wanted)?),
            None => {
                let mut pages = profile.pages.iter();
                let is_open = profile.id == self.status.profile;
                let open = pages.position(|page| is_open && page.id == self.status.page);
                PageAt::Page(open.unwrap_or_default())
            }
        };
        Ok((ix, page))
    }

    pub fn site(&self, at: &Where) -> Result<(usize, Site), Problem> {
        let (profile, page) = self.page(&at.page)?;
        let slide = self.slide(profile, page, at.slideshow.as_deref(), at.slide)?;
        Ok((profile, Site { page, slide }))
    }

    pub fn slide(
        &self,
        profile: usize,
        page: PageAt,
        show: Option<&str>,
        slide: Option<u16>,
    ) -> Result<Option<(usize, usize)>, Problem> {
        let (Some(show), Some(slide)) = (show, slide) else {
            return Ok(None);
        };
        let page = page_of(&self.profiles[profile], page);
        let show = show_position(page, show)?;
        let (slide, count) = (usize::from(slide) - 1, page.shows[show].slides.len());
        if slide >= count {
            let name = name_of(&page.shows[show]);
            return Err(format!("{name} has only {count} slides").into());
        }
        Ok(Some((show, slide)))
    }

    /// Every key that an item covers means the item.
    pub fn owner(&self, profile: usize, site: Site, spot: &Spot) -> Spot {
        let Spot::Key(key) = spot else {
            return spot.clone();
        };
        Spot::Key(spread(&self.profiles[profile], site, self.shape.grid).owner(*key))
    }

    /// Finds the place that is meant. An id is looked for everywhere.
    pub fn locate(&self, spot: &Spot, at: &Where) -> Result<Found, Problem> {
        let Spot::Id(id) = spot else {
            let (profile, site) = self.site(at)?;
            return Ok(Found {
                profile,
                site,
                spot: self.owner(profile, site, spot),
                part: None,
            });
        };
        for (ix, profile) in self.profiles.iter().enumerate() {
            for site in sites(profile) {
                for (spot, item) in items(profile, site) {
                    if item.with_extras().any(|part| part.id == *id) {
                        return Ok(Found {
                            profile: ix,
                            site,
                            spot,
                            part: (item.id != *id).then(|| id.clone()),
                        });
                    }
                }
            }
        }
        let pages = |profile: &'_ Profile| {
            let mut pages = profile.pages.iter().chain([&profile.pinned]);
            pages.any(|page| has_item(page, id))
        };
        if self.profiles.iter().any(pages) {
            return Err(format!(
                "{id} is shown under a condition, and is changed in the window of usrdeck"
            )
            .into());
        }
        Err(no_item(id).into())
    }

    /// Like `locate`, for commands that need a place of its own.
    pub fn locate_whole(&self, spot: &Spot, at: &Where) -> Result<Found, Problem> {
        let found = self.locate(spot, at)?;
        if found.part.is_some() {
            return Err(format!("{spot} is a part of the item on {}", found.spot).into());
        }
        Ok(found)
    }

    /// Changes one item, and saves it.
    pub fn change_item<T>(
        &mut self,
        found: &Found,
        change: impl FnOnce(&mut Item) -> Result<T, String>,
    ) -> Result<T, Problem> {
        let mut profile = self.profiles[found.profile].clone();
        let mut board = board(&mut profile, found.site, &self.shape)?;
        let item = board.find(&found.spot)?;
        let item = match &found.part {
            None => item,
            Some(id) => {
                let part = item.parts_mut().find(|part| part.id == *id);
                part.ok_or_else(|| no_item(id))?
            }
        };
        let result = change(item)?;
        self.save(profile)?;
        Ok(result)
    }

    /// Saves a changed copy of one of the profiles. When somebody else has changed it in the
    /// meantime, nothing is saved and the whole command starts again with the new one.
    pub fn save(&mut self, profile: Profile) -> Result<(), Problem> {
        let before = self.profiles.iter().find(|p| p.id == profile.id);
        let now: Vec<Profile> = self.client.get(Call::Profiles)?;
        if before != now.iter().find(|p| p.id == profile.id) {
            return Err(Problem::Changed);
        }
        self.client.call(Call::SaveProfile(profile))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_id_or_name() {
        let entries = [("a", "Games"), ("b", "games"), ("c", "OBS"), ("Games", "x")];
        let get = |wanted| find(&entries, wanted, "profile", |entry| *entry).map(|entry| entry.0);
        assert_eq!(get("Games").unwrap(), "Games");
        assert_eq!(get("games").unwrap(), "b");
        assert_eq!(get("obs").unwrap(), "c");
        assert!(get("GAMES").is_err());
        assert!(get("nothing").is_err());
    }
}
