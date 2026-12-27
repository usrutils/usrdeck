// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What the menus offer.

use gpui::{App, PathPromptOptions, point};
use usrdeck_convert::Format;

use super::*;
use crate::icon::Icon;
use crate::menu::Item as Entry;

/// Runs something on the editor from a menu.
fn with(
    this: &Entity<Editor>,
    run: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = this.clone();
    move |window, cx| this.update(cx, |this, cx| run(this, window, cx))
}

impl Editor {
    pub(super) fn item_menu(
        &mut self,
        spot: Spot,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.deck_focus, cx);
        if !self.selected.contains(&spot) {
            self.select(vec![spot.clone()], cx);
        }
        let this = cx.entity();
        let has_item = self.selected.iter().any(|spot| self.item(spot).is_some());
        let is_one = self.only_item().is_some();
        let can_paste = Self::on_clipboard(cx).is_some();
        let mut items = Vec::new();
        if is_one {
            let pressed = spot.clone();
            items.extend([
                Entry::action("Press", with(&this, move |this, _, _| this.press(&pressed)))
                    .icon(Icon::CursorClick)
                    .enabled(self.is_deck_here()),
                Entry::action(
                    "Change icon…",
                    with(&this, |this, window, cx| this.pick_icon(window, cx)),
                )
                .icon(Icon::Image),
                Entry::Separator,
            ]);
        }
        if !has_item {
            items.extend([
                Entry::action(
                    "Find an action…",
                    with(&this, |this, window, cx| {
                        this.find_action(&FindAction, window, cx)
                    }),
                )
                .icon(Icon::MagnifyingGlass)
                .keys("Enter"),
                Entry::Separator,
            ]);
        }
        items.extend([
            Entry::action("Cut", with(&this, |this, w, cx| this.cut(&Cut, w, cx)))
                .icon(Icon::Scissors)
                .keys("Ctrl+X")
                .enabled(has_item),
            Entry::action("Copy", with(&this, |this, w, cx| this.copy(&Copy, w, cx)))
                .icon(Icon::Copy)
                .keys("Ctrl+C")
                .enabled(has_item),
            Entry::action(
                "Paste",
                with(&this, |this, w, cx| this.paste(&Paste, w, cx)),
            )
            .icon(Icon::ClipboardText)
            .keys("Ctrl+V")
            .enabled(can_paste),
            Entry::action(
                "Duplicate",
                with(&this, |this, w, cx| this.duplicate(&Duplicate, w, cx)),
            )
            .icon(Icon::Stack)
            .keys("Ctrl+D")
            .enabled(has_item),
            Entry::Separator,
            Entry::action(
                "Delete",
                with(&this, |this, w, cx| this.delete(&Delete, w, cx)),
            )
            .icon(Icon::Trash)
            .keys("Delete")
            .enabled(has_item),
        ]);
        self.show_menu(items, at, window, cx);
    }

    /// Below the strip, since the place of the cursor is not known here.
    pub(super) fn menu_by_key(
        &mut self,
        _: &OpenItemMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.strip_bounds.get();
        let at = point(bounds.center().x, bounds.top());
        self.item_menu(self.cursor(), at, window, cx);
    }

    pub(super) fn is_deck_here(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|status| status.deck.is_some())
    }

    /// The decks to choose from, and what there is to know about the chosen one.
    pub(super) fn deck_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let mut items = Vec::new();
        for status in &self.decks {
            let (id, name) = (status.deck.id.clone(), &status.deck.name);
            let same = self.decks.iter().filter(|other| other.deck.name == *name);
            // Two of a kind differ only in the serial number.
            let name = if same.count() > 1 {
                let start = id.char_indices().rev().nth(3).map_or(0, |(at, _)| at);
                format!("{name} ({})", &id[start..])
            } else {
                name.clone()
            };
            let choose = with(&this, move |this: &mut Self, _, cx| {
                this.use_deck(id.clone(), cx);
            });
            items.push(Entry::action(name, choose).checked(status.is_chosen));
        }
        let page = |category| {
            with(&this, move |this: &mut Self, _, cx| {
                this.open_settings(category, cx);
            })
        };
        items.extend([
            Entry::Separator,
            Entry::action("About this deck", page(Category::Details)).icon(Icon::Info),
            Entry::action("Deck settings", page(Category::Deck)).icon(Icon::GearSix),
        ]);
        self.show_menu(items, at, window, cx);
    }

    fn use_deck(&mut self, id: String, cx: &mut Context<Self>) {
        for status in &mut self.decks {
            status.is_chosen = status.deck.id == id;
        }
        // The pictures of the other deck do not count here.
        self.strip_picture = None;
        self.details = None;
        self.link.send(Call::UseDeck { deck: Some(id) });
        cx.notify();
    }

    pub(super) fn profile_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let (open, _) = self.open_ids();
        let count = self.document.profiles().len();
        let mut items: Vec<_> = self
            .document
            .profiles()
            .iter()
            .map(|profile| {
                let id = profile.id.clone();
                Entry::action(
                    profile.name.clone(),
                    with(&this, move |this, _, cx| this.open(&id, None, cx)),
                )
                .checked(profile.id == open)
            })
            .collect();
        let formats = Format::ALL.map(|format| {
            Entry::action(
                format.name(),
                with(&this, move |this, _, cx| this.export(format, cx)),
            )
        });
        items.extend([
            Entry::Separator,
            Entry::action("New profile", with(&this, Self::new_profile)).icon(Icon::Plus),
            Entry::action(
                "Rename…",
                with(&this, |this, window, cx| {
                    this.rename(Renaming::Profile, window, cx)
                }),
            )
            .icon(Icon::PencilSimple),
            Entry::action(
                "Duplicate",
                with(&this, |this, _, cx| {
                    this.document.duplicate_profile();
                    this.page_changed(cx);
                }),
            )
            .icon(Icon::Copy),
            Entry::Separator,
            Entry::action("Import…", with(&this, |this, _, cx| this.import(cx)))
                .icon(Icon::DownloadSimple),
            Entry::submenu("Export for", formats.into()).icon(Icon::UploadSimple),
            Entry::Separator,
            Entry::action(
                "Delete profile",
                with(&this, |this, _, cx| {
                    let name = this.document.profile().map(|p| p.name.clone());
                    this.document.delete_profile();
                    this.page_changed(cx);
                    let name = name.unwrap_or_default();
                    this.tell(format!("Deleted {name}. Ctrl+Z brings it back."), false, cx);
                }),
            )
            .icon(Icon::Trash)
            .enabled(count > 1),
        ]);
        self.show_menu(items, at, window, cx);
    }

    fn new_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = crate::document::new_profile("New profile".into());
        self.document.add_profile(new);
        self.page_changed(cx);
        self.rename(Renaming::Profile, window, cx);
    }

    pub(super) fn page_menu(
        &mut self,
        id: String,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let Some(profile) = self.document.profile() else {
            return;
        };
        let count = profile.pages.len();
        let Some(ix) = profile.pages.iter().position(|page| page.id == id) else {
            return;
        };
        let (rename, copy, delete) = (id.clone(), id.clone(), id.clone());
        let (left, right) = (id.clone(), id);
        let shift = |id: String, to: usize| {
            with(&this, move |this, _, cx| {
                this.document.move_page(&id, to);
                this.changed(cx);
            })
        };
        let items = vec![
            Entry::action(
                "Rename…",
                with(&this, move |this, window, cx| {
                    this.rename(Renaming::Page(rename.clone()), window, cx);
                }),
            )
            .icon(Icon::PencilSimple)
            .keys("F2"),
            Entry::action(
                "Duplicate",
                with(&this, move |this, _, cx| {
                    this.document.duplicate_page(&copy);
                    this.page_changed(cx);
                }),
            )
            .icon(Icon::Copy),
            Entry::Separator,
            Entry::action("Move left", shift(left, ix.saturating_sub(1)))
                .icon(Icon::ArrowLeft)
                .enabled(ix > 0),
            Entry::action("Move right", shift(right, ix + 1))
                .icon(Icon::ArrowRight)
                .enabled(ix + 1 < count),
            Entry::Separator,
            Entry::action(
                "Delete page",
                with(&this, move |this, _, cx| this.delete_page(&delete, cx)),
            )
            .icon(Icon::Trash)
            .enabled(count > 1),
        ];
        self.show_menu(items, at, window, cx);
    }

    pub(super) fn delete_page(&mut self, id: &str, cx: &mut Context<Self>) {
        let (_, open) = self.open_ids();
        self.document.delete_page(id);
        if open == id {
            self.page_changed(cx);
        } else {
            self.changed(cx);
        }
    }

    // Files

    pub(super) fn import(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match asked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    this.update(cx, |this, cx| {
                        this.tell_problem(format!("Cannot open the file dialog: {error}"), cx);
                    })
                    .ok();
                    return;
                }
                _ => return,
            };
            let read = cx.background_spawn(async move {
                let files = paths.into_iter();
                let read = files.map(|path| (usrdeck_convert::import(&path), path));
                read.collect::<Vec<_>>()
            });
            let read = read.await;
            this.update(cx, |this, cx| this.imported(read, cx)).ok();
        })
        .detach();
    }

    pub(super) fn imported(
        &mut self,
        read: Vec<(Result<usrdeck_convert::Imported, String>, PathBuf)>,
        cx: &mut Context<Self>,
    ) {
        let (mut names, mut notes, mut is_problem) = (Vec::new(), Vec::new(), false);
        for (result, path) in read {
            match result {
                Ok(imported) => {
                    for profile in imported.profiles {
                        names.push(profile.name.clone());
                        self.document.add_profile(profile);
                    }
                    notes.extend(imported.notes);
                }
                Err(error) => {
                    is_problem = true;
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    notes.push(format!("Cannot import {name}: {error}"));
                }
            }
        }
        let mut lines = Vec::new();
        if !names.is_empty() {
            lines.push(format!("Imported {}.", names.join(", ")));
            self.page_changed(cx);
        }
        lines.extend(notes);
        self.tell(lines.join("\n"), is_problem, cx);
    }

    fn export(&mut self, format: Format, cx: &mut Context<Self>) {
        let Some(profile) = self.document.profile().cloned() else {
            return;
        };
        let name = profile.name.replace('/', "-");
        let name = format!("{name}.{}", format.extension());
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
            let write = cx
                .background_spawn(async move { usrdeck_convert::export(&profile, format, &path) });
            let done = write.await;
            this.update(cx, |this, cx| match done {
                Ok(report) => {
                    let files = report.files.iter().map(|file| file.display().to_string());
                    let files: Vec<_> = files.collect();
                    let mut lines = vec![format!("Saved {}", files.join(", "))];
                    lines.extend(report.notes);
                    this.tell(lines.join("\n"), false, cx);
                }
                Err(error) => this.tell_problem(format!("Cannot export: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }
}
