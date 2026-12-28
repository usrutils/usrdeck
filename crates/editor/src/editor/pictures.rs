// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Pictures from files. Choosing and reading one takes a while, and the deck can show another
//! page, slide or branch by then. So it goes to the items it was chosen for, wherever they are.

use gpui::PathPromptOptions;
use usrdeck_pictures::Store;

use super::*;

/// Where on a page something is meant to go, also when that is not open any more.
pub(super) struct Goal {
    page: (String, String),
    spot: Spot,
    slide: Option<(String, usize)>,
    branch: Option<(String, Option<usize>)>,
}

pub(super) fn store() -> Store {
    if cfg!(test) {
        let name = format!("usrdeck-pictures-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        return Store::at(folder.join("pictures"), folder.join("config"));
    }
    Store::default()
}

fn one_picture() -> PathPromptOptions {
    PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose".into()),
    }
}

impl Editor {
    /// Keeps the files and hands over their names. Reading them can take a moment.
    pub(super) fn keep_files(
        &mut self,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<String>, &mut Context<Self>) + 'static,
    ) {
        let paths = paths.to_vec();
        cx.spawn(async move |this, cx| {
            let kept = cx.background_spawn(async move {
                let store = store();
                let kept = paths.iter().map(|path| store.add_file(path));
                kept.collect::<Vec<Result<String, String>>>()
            });
            let kept = kept.await;
            this.update(cx, |this, cx| {
                let mut names = Vec::new();
                for picture in kept {
                    match picture {
                        Ok(name) => names.push(name),
                        Err(error) => this.tell_problem(error, cx),
                    }
                }
                if !names.is_empty() {
                    then(this, names, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks for one file and keeps it.
    pub(super) fn ask_for_picture(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        let asked = cx.prompt_for_paths(one_picture());
        cx.spawn(async move |this, cx| {
            let paths = match asked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    let text = format!("Cannot ask for a file: {error}");
                    this.update(cx, |this, cx| this.tell_problem(text, cx)).ok();
                    return;
                }
                _ => return,
            };
            this.update(cx, |this, cx| {
                this.keep_files(&paths, cx, |this, names, cx| {
                    if let Some(name) = names.into_iter().next() {
                        then(this, name, cx);
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// The items that an icon is chosen for. `button` is the id of one in the menu of a widget.
    pub(super) fn icon_goals(&self, button: Option<&str>) -> Vec<String> {
        match button {
            Some(id) => vec![id.into()],
            None => self.items().map(|item| item.id.clone()).collect(),
        }
    }

    pub(super) fn take_icon(&mut self, ids: &[String], icon: Option<&str>, cx: &mut Context<Self>) {
        self.document.end_field();
        let mut is_there = false;
        for id in ids {
            is_there |= self.document.item(id).is_some();
            self.document.change_item(Some("icon"), id, |item| {
                item.look.icon = icon.map(String::from);
            });
        }
        self.document.end_field();
        self.changed(cx);
        if !is_there {
            self.tell_problem("The item for this icon was deleted meanwhile.", cx);
        }
    }

    /// The picker stays open meanwhile, for the case that nobody chooses a file.
    pub(super) fn ask_for_icon(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let picker = self.icon_picker.as_ref().map(Entity::entity_id);
        self.ask_for_picture(cx, move |this, name, cx| {
            if this.icon_picker.as_ref().map(Entity::entity_id) == picker {
                this.drop_popups();
            }
            this.take_icon(&ids, Some(&name), cx);
        });
    }

    // Empty places

    fn goal(&self, spot: Spot) -> Goal {
        let show = self.chosen_show();
        let block = self.chosen_block();
        Goal {
            page: self.open_ids(),
            spot,
            slide: show.map(|show| (show.id.clone(), self.slide_of(show))),
            branch: block.map(|block| (block.id.clone(), self.document.open_branch(block))),
        }
    }

    /// An item that shows only the picture and does nothing. The place is the selected one.
    pub(super) fn put_picture(&mut self, goal: &Goal, name: &str, cx: &mut Context<Self>) {
        if self.open_ids() != goal.page {
            let (profile, page) = &goal.page;
            self.document.open(profile, Some(page));
        }
        if self.open_ids() != goal.page {
            return self.tell_problem("The page for this picture was deleted meanwhile.", cx);
        }
        if let Some((show, slide)) = &goal.slide {
            self.document.go_to_slide(show, *slide);
        }
        if let Some((block, branch)) = &goal.branch {
            self.document.go_to_branch(block, *branch);
        }
        if self.item(&goal.spot).is_some() {
            let text = "Something else is in this place now, so the picture was not put there.";
            return self.tell_problem(text, cx);
        }
        let mut item = new_item(&only_a_look());
        item.look.icon = Some(name.into());
        let (strip, spot) = (self.shape.strip, goal.spot.clone());
        let width = strip.map_or(200, |strip| strip.grid);
        let new = self
            .document
            .change_page(None, |page| spot::put(page, strip, &spot, item, width));
        self.after_put(new.flatten().into_iter().collect(), cx);
    }

    /// For the selected place, which is empty.
    pub(super) fn ask_for_look(&mut self, cx: &mut Context<Self>) {
        let [spot] = self.selected.as_slice() else {
            return;
        };
        let goal = self.goal(spot.clone());
        self.ask_for_picture(cx, move |this, name, cx| this.put_picture(&goal, &name, cx));
    }

    pub(super) fn put_file(&mut self, spot: Spot, file: &Path, cx: &mut Context<Self>) {
        let goal = self.goal(spot);
        self.keep_files(&[file.into()], cx, move |this, names, cx| {
            if let Some(name) = names.first() {
                this.put_picture(&goal, name, cx);
            }
        });
    }

    /// Whether the selected place is an empty one that can show a picture.
    pub(super) fn can_show_picture(&self) -> bool {
        matches!(self.selected.as_slice(), [spot @ (Spot::Key(_) | Spot::Gap(_))]
            if self.item(spot).is_none())
    }
}
