// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Single keys, dials, widgets and slideshows as files. What is in such a file is shown before it
//! is saved, and before it comes in.

use std::path::Path;

use gpui::{AnyElement, Div, PathPromptOptions, div};
use usrdeck_convert::share::{
    self, At, Content, ContentKind, EXTENSION, Inside, Known, Missing, Placed, Refused, Shared,
};
use usrdeck_core::model::DeckInfo;

use super::inspector::row;
use super::*;
use crate::theme::Theme;
use crate::widgets::{button, heading, keyboard};

pub(super) enum Sharing {
    Export {
        shared: Box<Shared>,
        contents: Vec<Content>,
        /// The question is only about these places.
        spots: Vec<Spot>,
    },
    Reading,
    Import {
        shared: Box<Shared>,
        contents: Vec<Content>,
        missing: Vec<Missing>,
        notes: Vec<String>,
        /// Here is something already, and the question is whether it may go.
        taken: Option<Vec<Spot>>,
    },
}

pub(super) fn is_item_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

impl Editor {
    fn known(&self) -> Known<'_> {
        Known {
            actions: &self.actions,
            conditions: &self.conditions,
        }
    }

    /// The connected deck, or one in the shape that the window shows.
    pub(super) fn deck_for_files(&self) -> DeckInfo {
        let deck = self.status.as_ref().and_then(|status| status.deck.clone());
        deck.unwrap_or_else(|| DeckInfo {
            id: String::new(),
            name: String::new(),
            columns: self.shape.columns,
            rows: self.shape.rows,
            key_size: 120,
            dials: self.shape.dials,
            touch_keys: 0,
            strip: self
                .shape
                .strip
                .map(|strip| (strip.width, self.shape.strip_height)),
            simulated: true,
        })
    }

    fn file_spot(&self, spot: &Spot) -> Option<share::Spot> {
        Some(match spot {
            Spot::Key(key) => share::Spot::Key(*key),
            Spot::Dial(dial) => share::Spot::Dial(*dial),
            Spot::Gap(x) => share::Spot::Strip(*x),
            Spot::Widget(id) => {
                let mut widgets = self.document.page()?.strip.iter();
                share::Spot::Strip(widgets.find(|widget| widget.item.id == *id)?.x)
            }
            Spot::Background => share::Spot::Background,
        })
    }

    /// The open slide or branch, if the places are in one.
    fn inside(&self) -> Option<Inside> {
        if let Some(show) = self.chosen_show() {
            let slide = self.slide_of(show);
            return Some(Inside::Slide {
                show: show.id.clone(),
                slide,
            });
        }
        let block = self.chosen_block()?;
        Some(Inside::Branch {
            block: block.id.clone(),
            branch: self.document.open_branch(block)?,
        })
    }

    /// Shows what the file would have. `whole`: with all slides and conditions of these places.
    pub(super) fn ask_to_export(&mut self, whole: bool, cx: &mut Context<Self>) {
        let (Some(profile), Some(page)) = (self.document.profile(), self.document.page()) else {
            return;
        };
        let spots: Vec<_> = self
            .selected
            .iter()
            .filter(|spot| whole || self.item(spot).is_some())
            .filter_map(|spot| self.file_spot(spot))
            .collect();
        let inside = if whole { None } else { self.inside() };
        let group = self.chosen_show().map(|show| show.id.clone());
        let group = group.or_else(|| self.chosen_block().map(|block| block.id.clone()));
        let is_pinned = match &group {
            Some(id) => {
                let pinned = &profile.pinned;
                pinned.shows.iter().any(|show| show.id == *id)
                    || pinned.blocks.iter().any(|block| block.id == *id)
            }
            None => self.items().all(|item| self.document.is_pinned(&item.id)),
        };
        let at = At {
            page: (!is_pinned).then(|| page.id.clone()),
            inside,
        };
        let name = match (self.chosen_show().filter(|_| whole), self.items().next()) {
            (Some(show), _) if !show.name.is_empty() => show.name.clone(),
            (_, Some(item)) => {
                let title = item.look.title.clone().filter(|title| !title.is_empty());
                title.unwrap_or_else(|| self.name_of(item))
            }
            _ => "Item".into(),
        };
        let deck = self.deck_for_files();
        match share::pick(profile, &at, &spots, &deck, &name, self.known()) {
            Ok(shared) => {
                self.sharing = Some(Sharing::Export {
                    contents: shared.contents(self.known()),
                    shared: Box::new(shared),
                    spots: self.selected.clone(),
                });
                self.inspector_scroll = ScrollHandle::new();
                cx.notify();
            }
            Err(error) => self.tell_problem(format!("Cannot export: {error}."), cx),
        }
    }

    fn save_item(&mut self, cx: &mut Context<Self>) {
        let Some(Sharing::Export { shared, .. }) = &self.sharing else {
            return;
        };
        let shared = shared.clone();
        let told = shared.notes.clone();
        let name = shared.name().replace(['/', '\\', ':'], "-");
        let name = format!("{name}.{EXTENSION}");
        let dir = dirs::document_dir().or_else(dirs::home_dir);
        let asked = cx.prompt_for_new_path(&dir.unwrap_or_default(), Some(&name));
        cx.spawn(async move |this, cx| {
            let path = match asked.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(error)) => {
                    this.update(cx, |this, cx| {
                        this.tell_problem(format!("Cannot open the file dialog: {error}"), cx);
                    })
                    .ok();
                    return;
                }
                _ => return,
            };
            let write = cx.background_spawn(async move { shared.write(&path) });
            let done = write.await;
            this.update(cx, |this, cx| match done {
                Ok(report) => {
                    this.sharing = None;
                    let file = report.files.into_iter().next();
                    let new = report.notes.into_iter().filter(|note| !told.contains(note));
                    let saved = file
                        .as_ref()
                        .map(|file| format!("Saved {}", file.display()));
                    let lines: Vec<_> = saved.into_iter().chain(new).collect();
                    this.tell_saved(lines.join("\n"), file, cx);
                }
                Err(error) => this.tell_problem(format!("Cannot export: {error}."), cx),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn pick_item_file(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.read_item_file(path, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.tell_problem(format!("Cannot open the file dialog: {error}"), cx);
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Nothing gets on the page before the yes.
    pub(super) fn read_item_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.sharing = Some(Sharing::Reading);
        self.inspector_scroll = ScrollHandle::new();
        cx.notify();
        let work = cx.background_spawn(async move { share::read(&path) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                if !matches!(this.sharing, Some(Sharing::Reading)) {
                    return;
                }
                this.sharing = None;
                match result {
                    Ok(read) => {
                        this.sharing = Some(Sharing::Import {
                            contents: read.shared.contents(this.known()),
                            missing: read.shared.missing(this.known()),
                            shared: Box::new(read.shared),
                            notes: read.notes,
                            taken: None,
                        });
                    }
                    Err(error) => this.tell_problem(format!("Cannot import: {error}."), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn import_here(&mut self, replace: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor();
        let (Some(profile), Some(page), Some(spot)) = (
            self.document.profile(),
            self.document.page(),
            self.file_spot(&cursor),
        ) else {
            return;
        };
        let Some(Sharing::Import { shared, .. }) = &self.sharing else {
            return;
        };
        let at = At {
            page: Some(page.id.clone()),
            inside: self.inside(),
        };
        let deck = self.deck_for_files();
        let placed = shared.place(profile, &at, &spot, &deck, self.known(), replace);
        match placed {
            Ok(Placed {
                profile: new,
                spots,
                notes,
            }) => {
                self.document.change_profile(None, |profile| *profile = new);
                self.sharing = None;
                self.changed(cx);
                let page = self.document.page();
                let spots = spots.into_iter().map(|spot| match spot {
                    share::Spot::Key(key) => Spot::Key(key),
                    share::Spot::Dial(dial) => Spot::Dial(dial),
                    share::Spot::Background => Spot::Background,
                    share::Spot::Strip(x) => match page.and_then(|page| page.widget_at(x)) {
                        Some(widget) => Spot::Widget(widget.item.id.clone()),
                        None => Spot::Gap(x),
                    },
                });
                let spots = spots.collect();
                self.select(spots, cx);
                if !notes.is_empty() {
                    self.tell(notes.join("\n"), false, cx);
                }
            }
            Err(Refused::Taken(_)) => {
                let here = self.selected.clone();
                if let Some(Sharing::Import { taken, .. }) = &mut self.sharing {
                    *taken = Some(here);
                }
                cx.notify();
            }
            Err(Refused::Unfit(why)) => self.tell_problem(format!("Cannot import: {why}."), cx),
        }
    }

    /// Returns whether there was a question.
    pub(super) fn end_sharing(&mut self, cx: &mut Context<Self>) -> bool {
        let any = self.sharing.take().is_some();
        if any {
            cx.notify();
        }
        any
    }

    pub(super) fn sharing_panel(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let small = |text: String| {
            div()
                .max_w(px(620.))
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(text)
        };
        let cancel = keyboard(button("Cancel", theme), theme)
            .debug_selector(|| "no sharing".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.end_sharing(cx);
            }));
        let buttons = div().flex().flex_wrap().items_center().gap(px(8.));
        let body = div()
            .debug_selector(|| "sharing".into())
            .flex()
            .flex_col()
            .gap(px(12.));
        let panel = match self.sharing.as_ref()? {
            Sharing::Reading => body.child(small("Reading the file…".into())),
            Sharing::Export { spots, .. } if *spots != self.selected => return None,
            Sharing::Export {
                shared, contents, ..
            } => {
                let save = keyboard(button("Save as…", theme), theme)
                    .debug_selector(|| "save item".into())
                    .on_click(cx.listener(|this, _, _, cx| this.save_item(cx)));
                let text = if contents.is_empty() {
                    "The file has the actions, titles, icons and colors, and nothing else to look at."
                } else {
                    "Whoever gets the file can read all of this. Look for passwords and private \
                     addresses."
                };
                body.child(heading(format!("Export {}", shared.name())))
                    .child(small(text.into()))
                    .children(self.contents(contents, theme))
                    .children(shared.notes.iter().cloned().map(small))
                    .child(buttons.child(save).child(cancel))
            }
            Sharing::Import {
                shared,
                contents,
                missing,
                notes,
                taken,
            } => {
                // Another place was selected since.
                let asks = taken.as_ref().is_some_and(|spots| *spots == self.selected);
                let text = if asks { "Replace" } else { "Import here" };
                let import = keyboard(button(text, theme), theme)
                    .debug_selector(|| "import item".into())
                    .on_click(cx.listener(move |this, _, _, cx| this.import_here(asks, cx)));
                let missing = missing.iter().map(|missing| {
                    small(format!(
                        "The plugin {} is not installed. Without it, this does nothing: {}.",
                        missing.plugin,
                        missing.actions.join(", ")
                    ))
                });
                let has_code = contents
                    .iter()
                    .any(|content| content.kind == ContentKind::Code);
                let code = has_code.then(|| {
                    small("Its code runs only after you have looked at it and allowed it.".into())
                });
                let where_to = if asks {
                    "There is something in this place already."
                } else {
                    "It goes to the selected place. Click another one first if it should go there."
                };
                body.child(heading(format!("Import {}", shared.name())))
                    .child(small(where_to.into()))
                    .children(self.contents(contents, theme))
                    .children(code)
                    .children(missing)
                    .children(notes.iter().cloned().map(small))
                    .child(buttons.child(import).child(cancel))
            }
        };
        Some(panel.into_any_element())
    }

    /// One row for each kind, with everything that is of this kind.
    fn contents(&self, contents: &[Content], theme: Theme) -> Option<Div> {
        if contents.is_empty() {
            return None;
        }
        let groups = contents.chunk_by(|one, other| one.kind == other.kind);
        let rows = groups.map(|group| {
            let lines = group.iter().map(|content| {
                let from = [content.action.as_str(), content.label.as_str()];
                let from: Vec<_> = from.into_iter().filter(|text| !text.is_empty()).collect();
                let value = Some(&content.value).filter(|value| !value.is_empty());
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .children(value.map(|value| div().min_w_0().child(value.clone())))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted)
                            .child(from.join(", ")),
                    )
            });
            row(group[0].kind.text(), "", theme).items_start().child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(lines),
            )
        });
        Some(
            div()
                .debug_selector(|| "contents".into())
                .max_w(px(620.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(rows),
        )
    }
}
