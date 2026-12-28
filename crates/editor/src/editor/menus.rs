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
        let folder = self.folder().map(str::to_string);
        if let Some(folder) = folder {
            items.push(
                Entry::action(
                    "Open folder",
                    with(&this, move |this, _, cx| this.open_page(&folder, cx)),
                )
                .icon(Icon::FolderOpen),
            );
        }
        if is_one {
            let pressed = spot.clone();
            items.extend([
                Entry::action(
                    "Press",
                    with(&this, move |this, _, cx| this.press(&pressed, cx)),
                )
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
                .key("edit-item"),
                Entry::action(
                    "Show a picture…",
                    with(&this, |this, _, cx| this.ask_for_look(cx)),
                )
                .icon(Icon::Image)
                .enabled(self.can_show_picture()),
                Entry::Separator,
            ]);
        }
        items.extend(self.place_entries(&this));
        items.extend([
            Entry::action("Cut", with(&this, |this, w, cx| this.cut(&Cut, w, cx)))
                .icon(Icon::Scissors)
                .key("cut")
                .enabled(has_item),
            Entry::action("Copy", with(&this, |this, w, cx| this.copy(&Copy, w, cx)))
                .icon(Icon::Copy)
                .key("copy")
                .enabled(has_item),
            Entry::action(
                "Paste",
                with(&this, |this, w, cx| this.paste(&Paste, w, cx)),
            )
            .icon(Icon::ClipboardText)
            .key("paste")
            .enabled(can_paste),
            self.paste_more(&this, cx),
            Entry::action(
                "Duplicate",
                with(&this, |this, w, cx| this.duplicate(&Duplicate, w, cx)),
            )
            .icon(Icon::Stack)
            .key("duplicate")
            .enabled(has_item),
            Entry::Separator,
        ]);
        items.extend(self.file_entries(&this));
        items.extend([
            Entry::Separator,
            Entry::action(
                "Delete",
                with(&this, |this, w, cx| this.delete(&Delete, w, cx)),
            )
            .icon(Icon::Trash)
            .key("delete")
            .enabled(has_item),
        ]);
        self.show_menu(items, at, window, cx);
    }

    /// What can happen to the places themselves: slideshows, pins and the background.
    fn place_entries(&self, this: &Entity<Self>) -> Vec<Entry> {
        let mut items = Vec::new();
        let on_deck = |spot: &Spot| matches!(spot, Spot::Key(_) | Spot::Widget(_) | Spot::Gap(_));
        let has_show = self.has_show() || self.has_block();
        if self.selected.iter().any(on_deck) && !has_show {
            items.push(
                Entry::action(
                    "Make a slideshow",
                    with(this, |this, _, cx| this.make_show(cx)),
                )
                .icon(Icon::Slideshow),
            );
        }
        if self.can_toggle() {
            items.push(
                Entry::action(
                    "Make a toggle",
                    with(this, |this, _, cx| this.make_toggle(cx)),
                )
                .icon(Icon::ToggleRight),
            );
        }
        items.extend(self.block_entries(this));
        let ids: Vec<String> = self
            .selected
            .iter()
            .filter_map(|spot| self.item(spot))
            .map(|item| item.id.clone())
            .collect();
        if !ids.is_empty() && !has_show {
            let is_pinned = ids.iter().all(|id| self.document.is_pinned(id));
            let (name, icon) = if is_pinned {
                ("Unpin", Icon::PushPinSlash)
            } else {
                ("Pin to all pages", Icon::PushPin)
            };
            let pin = with(this, move |this: &mut Self, _, cx| {
                if !this.document.pin(&ids, !is_pinned) {
                    let text = "Something else is in the place of one of these widgets.";
                    this.tell_problem(text, cx);
                }
                this.changed(cx);
            });
            items.push(Entry::action(name, pin).icon(icon));
        }
        if let [Spot::Gap(_) | Spot::Widget(_)] = self.selected.as_slice() {
            let has_background = self.item(&Spot::Background).is_some();
            items.push(
                Entry::action(
                    "Behind the touch strip…",
                    with(this, move |this, window, cx| {
                        if has_background {
                            this.select(vec![Spot::Background], cx);
                        } else {
                            this.find_background(window, cx);
                        }
                    }),
                )
                .icon(Icon::Rectangle),
            );
            if has_background {
                items.push(
                    Entry::action(
                        "Remove what is behind the strip",
                        with(this, |this, _, cx| this.remove_background(cx)),
                    )
                    .icon(Icon::Trash),
                );
            }
        }
        if !items.is_empty() {
            items.push(Entry::Separator);
        }
        items
    }

    /// For giving single things to others.
    fn file_entries(&self, this: &Entity<Self>) -> Vec<Entry> {
        let export = |name: &'static str, whole: bool| {
            Entry::action(
                name,
                with(this, move |this, _, cx| this.ask_to_export(whole, cx)),
            )
            .icon(Icon::UploadSimple)
        };
        let has_item = self.items().next().is_some();
        let exports = match self.chosen_show() {
            Some(show) if crate::toggle::is_toggle(show) => vec![export("Export toggle…", true)],
            Some(_) => vec![
                export("Export slideshow…", true),
                export("Export only this slide…", false).enabled(has_item),
            ],
            None if self.has_block() => vec![
                export("Export with conditions…", true),
                export("Export only what is shown…", false).enabled(has_item),
            ],
            None => vec![export("Export…", true).enabled(has_item)],
        };
        let import = with(this, |this, _, cx| this.pick_item_file(cx));
        let import = Entry::action("Import here…", import)
            .icon(Icon::DownloadSimple)
            .enabled(self.selected.len() == 1);
        exports.into_iter().chain([import]).collect()
    }

    /// Parts of an item that go to others.
    fn paste_more(&self, this: &Entity<Self>, cx: &Context<Self>) -> Entry {
        let widgets = self
            .selected
            .iter()
            .any(|spot| matches!(spot, Spot::Widget(_)));
        let has_item = self.selected.iter().any(|spot| self.item(spot).is_some());
        let copied = Self::on_clipboard(cx);
        let one = copied.as_ref().and_then(|copied| {
            let [one] = copied.usrdeck_items.as_slice() else {
                return None;
            };
            Some(one)
        });
        let look = one.map(|one| one.item.look.clone());
        let mut items = vec![
            Entry::action(
                "Copy size",
                with(this, |this, _, _| {
                    this.copied_width = this.chosen_widget().map(|widget| widget.width);
                }),
            )
            .enabled(self.chosen_widget().is_some()),
        ];
        let size = match self.copied_width {
            Some(width) => format!("Paste size, {width} pixels"),
            None => "Paste size".into(),
        };
        items.push(
            Entry::action(size, with(this, |this, _, cx| this.paste_size(cx)))
                .enabled(widgets && self.copied_width.is_some()),
        );
        let is_known = look.is_some();
        items.push(
            Entry::action(
                "Paste look",
                with(this, move |this, _, cx| {
                    if let Some(look) = &look {
                        this.paste_look(look, cx);
                    }
                }),
            )
            .enabled(has_item && is_known),
        );
        Entry::submenu("Size and look", items).icon(Icon::Palette)
    }

    /// Colors, font and icon. The title belongs to the item.
    fn paste_look(&mut self, look: &Look, cx: &mut Context<Self>) {
        self.document.end_field();
        self.change_item(
            "paste look",
            |item| {
                let look = look.clone();
                item.look = Look {
                    title: item.look.title.take(),
                    hide_title: item.look.hide_title,
                    ..look
                };
            },
            cx,
        );
        self.document.end_field();
    }

    /// Widgets keep their left edge as long as there is room on the right.
    pub(super) fn paste_size(&mut self, cx: &mut Context<Self>) {
        let (Some(strip), Some(wanted)) = (self.shape.strip, self.copied_width) else {
            return;
        };
        let ids: Vec<String> = self
            .selected
            .iter()
            .filter_map(|spot| match spot {
                Spot::Widget(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let short = self.document.change_page(None, |page| {
            let mut short = 0;
            for id in &ids {
                let Some(x) = page.strip.iter().find(|w| w.item.id == *id).map(|w| w.x) else {
                    continue;
                };
                let mut gaps = strip::gaps(page, strip, Some(id)).into_iter();
                let Some((from, to)) = gaps.find(|(from, to)| (*from..*to).contains(&x)) else {
                    continue;
                };
                let width = wanted.min(to - from);
                short += usize::from(width < wanted);
                strip::place(page, strip, id, (x.min(to - width), width));
            }
            short
        });
        self.changed(cx);
        match short {
            Some(1) if ids.len() == 1 => {
                self.tell("There was less room, so it takes what is there.", false, cx);
            }
            Some(short) if short > 0 => {
                let text = "There was less room for some, so they take what is there.";
                self.tell(text, false, cx);
            }
            _ => {}
        }
    }

    /// Below the strip, since the place of the cursor is not known here.
    pub(super) fn place_of_menu(&self) -> Point<Pixels> {
        let bounds = self.strip_bounds.get();
        point(bounds.center().x, bounds.top())
    }

    pub(super) fn menu_by_key(
        &mut self,
        _: &OpenItemMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.place_of_menu();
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
                with(&this, move |this, window, cx| {
                    this.ask_and_export(format, window, cx)
                }),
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
            Entry::action(
                "New soundboard…",
                with(&this, |this, _, cx| {
                    this.new_soundboard(soundboard::Goes::NewProfile, Vec::new(), cx);
                }),
            )
            .icon(Icon::Plus),
        ]);
        let boards = self.document.profile().into_iter();
        let boards = boards.flat_map(|profile| &profile.soundboards).map(|made| {
            let id = made.id.clone();
            Entry::action(
                made.name.clone(),
                with(&this, move |this, _, cx| this.change_soundboard(&id, cx)),
            )
        });
        let boards: Vec<_> = boards.collect();
        if !boards.is_empty() {
            items.push(Entry::submenu("Change soundboard", boards).icon(Icon::PencilSimple));
        }
        items.extend([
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
                    this.tell_deleted(&name, cx);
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
        let Some(page) = profile.page(&id) else {
            return;
        };
        let is_folder = page.parent.is_some();
        let level: Vec<&Page> = profile.level(page).collect();
        let count = level.len();
        let ix = level.iter().position(|page| page.id == id).unwrap_or(0);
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
            .key("rename-page"),
            Entry::action(
                "Duplicate",
                with(&this, move |this, _, cx| {
                    this.document.duplicate_page(&copy);
                    this.page_changed(cx);
                }),
            )
            // A folder has a place on a page. Copying that copies the folder.
            .enabled(!is_folder)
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

    /// Sounds can make the file large, so they only go along if somebody says so.
    pub(super) fn ask_and_export(
        &mut self,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.document.profile().cloned() else {
            return;
        };
        if format != Format::Usrdeck {
            return self.export(format, false, cx);
        }
        let look = cx.background_spawn(async move { usrdeck_convert::used_sounds(&profile) });
        cx.spawn_in(window, async move |this, cx| {
            let used = look.await;
            this.update_in(cx, |this, window, cx| {
                if used.files.is_empty() {
                    return this.export(format, false, cx);
                }
                let size = install::megabytes(used.size());
                let entity = cx.entity();
                let entry = |name: String, sounds: bool| {
                    Entry::action(
                        name,
                        with(&entity, move |this, _, cx| this.export(format, sounds, cx)),
                    )
                };
                let entries = vec![
                    entry("Without the sound files".into(), false),
                    entry(format!("With the sound files, {size}"), true).enabled(used.fits()),
                ];
                this.show_menu(entries, this.place_of_menu(), window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn export(&mut self, format: Format, sounds: bool, cx: &mut Context<Self>) {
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
            let write = cx.background_spawn(async move {
                if sounds {
                    usrdeck_convert::export_with_sounds(&profile, &path)
                } else {
                    usrdeck_convert::export(&profile, format, &path)
                }
            });
            let done = write.await;
            this.update(cx, |this, cx| match done {
                Ok(report) => {
                    let files = report.files.iter().map(|file| file.display().to_string());
                    let files: Vec<_> = files.collect();
                    let mut lines = vec![format!("Saved {}", files.join(", "))];
                    lines.extend(report.notes);
                    let file = report.files.into_iter().next();
                    this.tell_saved(lines.join("\n"), file, cx);
                }
                Err(error) => this.tell_problem(format!("Cannot export: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }
}
