// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The question before anything of others is installed, wherever it comes from. The daemon loads
//! and checks it first, and installs nothing before the yes.

use gpui::{Div, FontWeight, MouseButton, deferred, div, relative};
use usrdeck_core::catalog::{EntryKind, InstallFrom, Installed, Progress, Question, Warning, Work};

use super::*;
use crate::finder::loader;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::widgets::{action_button, button, keyboard, mono, switch};

/// The action whose code can come from others.
const CUSTOM: &str = "web/custom";
const WIDTH: f32 = 580.;
/// The column with the names of the facts.
const NAMES: f32 = 96.;

pub(super) struct Install {
    /// Answers with another number are about a question that nobody asks any more.
    number: u64,
    /// The name, or that of the file until the daemon has read it.
    name: String,
    step: Asks,
    focus: FocusHandle,
    cancel: FocusHandle,
    scroll: ScrollHandle,
}

impl Install {
    #[cfg(test)]
    pub(super) fn focus_for_tests(&self) -> &FocusHandle {
        &self.focus
    }
}

enum Asks {
    Loading(Option<Progress>),
    Question { all: Box<Question>, trusts: bool },
    Installing,
    Failed(String),
}

/// What the button in the message after an installation does.
#[derive(Clone)]
pub(super) enum Adds {
    /// Shows the actions of this plugin.
    Actions { id: String, name: String },
    /// Puts a widget with this code on the page.
    Code {
        settings: serde_json::Value,
        name: String,
    },
}

pub(super) fn megabytes(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes < 1e6 {
        format!("{:.0} kB", (bytes / 1e3).max(1.))
    } else {
        format!("{:.1} MB", bytes / 1e6)
    }
}

/// Whose work is in it, such as "Icons by A, CC-BY-4.0".
pub(super) fn words_of_work(work: &Work) -> String {
    let changes = work
        .changes
        .as_ref()
        .map(|text| format!(", changed: {text}"));
    let author = if work.author.is_empty() {
        "nobody named"
    } else {
        &work.author
    };
    format!("{author}, {}{}", work.license, changes.unwrap_or_default())
}

/// A name and what belongs to it.
pub(super) fn fact(name: &'static str, theme: Theme) -> Div {
    div().flex().gap(px(12.)).line_height(relative(1.4)).child(
        div()
            .w(px(NAMES))
            .flex_none()
            .text_color(theme.muted)
            .child(name),
    )
}

/// Several lines below each other, each with a note.
pub(super) fn notes(all: impl Iterator<Item = (String, String)>, theme: Theme) -> Div {
    let lines = all.map(|(text, note)| {
        div().min_w_0().flex().flex_col().child(text).children(
            (!note.is_empty())
                .then(|| div().text_size(px(12.)).text_color(theme.muted).child(note)),
        )
    });
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(lines.collect::<Vec<_>>())
}

/// What is different from the version that is here now.
pub(super) fn changes(question: &Question) -> Vec<String> {
    let Some(old) = &question.replaces else {
        return Vec::new();
    };
    let mut changes = Vec::new();
    if old.author != question.author {
        changes.push(format!("Another author: {}", question.author));
    }
    if old.license != question.license {
        let license = question.license.as_deref().unwrap_or("none");
        changes.push(format!("Another license: {license}"));
    }
    let new = question.permissions.iter().filter(|asked| asked.is_new);
    changes.extend(new.map(|asked| format!("Asks for more: {}", asked.permission.text())));
    let new = question.hosts.iter().filter(|host| host.is_new);
    changes.extend(new.map(|host| format!("Talks to another server: {}", host.name)));
    changes
}

impl Editor {
    /// Loads it and asks. Nothing is installed before the yes.
    pub(super) fn prepare_install(
        &mut self,
        from: InstallFrom,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self.connection != Connection::Online {
            return self.tell_problem("usrdeckd has to run to install a plugin.", cx);
        }
        if self.install.is_some() {
            return;
        }
        self.drop_popups();
        self.notice = None;
        self.shelf.number += 1;
        let number = self.shelf.number;
        self.install = Some(Install {
            number,
            name,
            step: Asks::Loading(None),
            focus: cx.focus_handle(),
            cancel: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: ScrollHandle::new(),
        });
        self.link.look_up(number, Call::PrepareInstall { from });
        cx.notify();
    }

    /// For shots.rs.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn show_question_for_tests(&mut self, question: Question, cx: &mut Context<Self>) {
        self.install = Some(Install {
            number: 0,
            name: question.name.clone(),
            step: Asks::Question {
                all: Box::new(question),
                trusts: false,
            },
            focus: cx.focus_handle(),
            cancel: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub(super) fn cancel_install(&mut self, cx: &mut Context<Self>) {
        // It cannot be stopped any more, and the message comes anyway.
        let ticket = match self.install.take().map(|install| install.step) {
            Some(Asks::Loading(_)) => None,
            Some(Asks::Question { all, .. }) => Some(all.ticket),
            Some(Asks::Installing | Asks::Failed(_)) | None => return cx.notify(),
        };
        self.link.send(Call::CancelInstall { ticket });
        cx.notify();
    }

    fn confirm_install(&mut self, cx: &mut Context<Self>) {
        let Some(install) = &mut self.install else {
            return;
        };
        let Asks::Question { all, trusts } = &install.step else {
            return;
        };
        if all.needs_trust && !trusts {
            return;
        }
        let call = Call::ConfirmInstall {
            ticket: all.ticket.clone(),
            trust: *trusts,
        };
        install.step = Asks::Installing;
        self.link.look_up(install.number, call);
        cx.notify();
    }

    pub(super) fn lose_install(&mut self, problem: &str, cx: &mut Context<Self>) {
        if let Some(install) = &mut self.install {
            install.step = Asks::Failed(problem.into());
            cx.notify();
        }
    }

    pub(super) fn hear_question(
        &mut self,
        number: u64,
        result: Result<Box<Question>, String>,
        cx: &mut Context<Self>,
    ) {
        let install = self.install.as_mut();
        let Some(install) = install.filter(|install| install.number == number) else {
            // The answer came just before the no.
            if let Ok(question) = result {
                let ticket = Some(question.ticket);
                self.link.send(Call::CancelInstall { ticket });
            }
            return;
        };
        match result {
            Ok(all) => {
                install.name.clone_from(&all.name);
                install.step = Asks::Question { all, trusts: false };
            }
            Err(problem) => install.step = Asks::Failed(problem),
        }
        cx.notify();
    }

    pub(super) fn hear_progress(&mut self, progress: Progress) {
        if let Some(install) = &mut self.install
            && let Asks::Loading(now) = &mut install.step
        {
            *now = Some(progress);
        }
    }

    pub(super) fn hear_installed(
        &mut self,
        number: u64,
        result: Result<Box<Installed>, String>,
        cx: &mut Context<Self>,
    ) {
        let is_shown = self
            .install
            .as_ref()
            .is_some_and(|one| one.number == number);
        let new = match result {
            Ok(new) => new,
            Err(problem) if is_shown => return self.lose_install(&problem, cx),
            Err(problem) => return self.tell_problem(problem, cx),
        };
        if is_shown {
            self.install = None;
        }
        self.link.send(Call::Plugins);
        self.link.send(Call::Actions);
        // Without the page nobody asked for a request.
        if self.shelf.is_open && self.shelf.is_on() {
            self.link.send(Call::PluginCatalog { refresh: false });
            self.link.send(Call::PluginUpdates { refresh: false });
        }
        let adds = match (new.kind, new.code) {
            (EntryKind::Icons, _) => None,
            (_, Some(settings)) => Some(Adds::Code {
                settings,
                name: new.name.clone(),
            }),
            _ => Some(Adds::Actions {
                id: new.id.clone(),
                name: new.name.clone(),
            }),
        };
        // The code itself is nowhere yet.
        let done = match &adds {
            Some(Adds::Code { .. }) => "is ready.",
            _ => "is installed.",
        };
        let mut lines = vec![format!("{} {done}", new.name)];
        lines.extend(new.notes);
        self.tell(lines.join("\n"), false, cx);
        if let Some(notice) = &mut self.notice {
            notice.adds = adds;
        }
        self.end_notice_after(NOTICE_SHOWN * 3, cx);
    }

    /// The button in the message.
    pub(super) fn add_installed(
        &mut self,
        adds: &Adds,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.notice, self.settings_open) = (None, None);
        match adds {
            Adds::Actions { id, name } => {
                let own = format!("{id}/");
                let mut actions = self.actions.iter();
                let first = actions.find(|info| info.id.starts_with(&own));
                let word = first.map_or(name, |info| &info.category).clone();
                self.search
                    .update(cx, |search, cx| search.set_text(word, cx));
                window.focus(&self.search.focus_handle(cx), cx);
            }
            Adds::Code { settings, name } => {
                window.focus(&self.deck_focus, cx);
                let is_free = |spot: &Spot| self.item(spot).is_none();
                let chosen = match self.selected.as_slice() {
                    [spot @ Spot::Key(_)] if is_free(spot) => Some(spot.clone()),
                    _ => (0..self.shape.keys()).map(Spot::Key).find(is_free),
                };
                let custom = self.actions.iter().find(|info| info.id == CUSTOM);
                let Some((spot, info)) = chosen.zip(custom.cloned()) else {
                    let text =
                        "There is no free key on this page. Install it again on another one.";
                    return self.tell_problem(text, cx);
                };
                let (settings, title) = (settings.clone(), name.clone());
                self.add(&info, Some(spot), cx);
                self.change_item(
                    "installed code",
                    |item| {
                        item.settings = settings.clone();
                        item.look.title = Some(title.clone());
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// Tab would lead to what is behind the question.
    pub(super) fn keep_focus_on_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(install) = &self.install
            && !install.focus.contains_focused(window, cx)
        {
            window.focus(&install.cancel, cx);
        }
    }

    // Drawing

    pub(super) fn install_modal(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let install = self.install.as_ref()?;
        let name = &install.name;
        let wait = |text: String| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(loader(theme))
                .child(text)
        };
        let (title, body, yes) = match &install.step {
            Asks::Loading(progress) => {
                let done = progress.as_ref().filter(|progress| progress.total > 0);
                let bar = done.map(|progress| {
                    let part = (progress.done as f32 / progress.total as f32).clamp(0., 1.);
                    div().h(px(4.)).rounded(px(2.)).bg(theme.track).child(
                        div()
                            .h_full()
                            .rounded(px(2.))
                            .w(relative(part))
                            .bg(theme.accent),
                    )
                });
                let text = done.map_or("Loading and checking it…".into(), |progress| {
                    format!(
                        "Loading {} of {}…",
                        megabytes(progress.done),
                        megabytes(progress.total)
                    )
                });
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(wait(text))
                    .children(bar);
                (format!("Install {name}"), body, None)
            }
            Asks::Installing => {
                let body = wait("Installing…".into());
                (format!("Install {name}"), body, None)
            }
            Asks::Failed(problem) => {
                let body = div()
                    .debug_selector(|| "install problem".into())
                    .text_color(theme.danger)
                    .child(problem.clone());
                (format!("{name} is not installed"), body, None)
            }
            Asks::Question { all, trusts } => {
                let is_update = all.replaces.is_some();
                let word = if is_update { "Update" } else { "Install" };
                let can = *trusts || !all.needs_trust;
                let yes = action_button(word, true, can, theme)
                    .debug_selector(|| "install".into())
                    .when(can, |yes| {
                        yes.on_click(cx.listener(|this, _, _, cx| this.confirm_install(cx)))
                    });
                (format!("{word} {name}?"), question(all, theme), Some(yes))
            }
        };
        let is_over = matches!(install.step, Asks::Failed(_) | Asks::Installing);
        let no = keyboard(
            button(if is_over { "Close" } else { "Cancel" }, theme),
            theme,
        )
        .debug_selector(|| "do not install".into())
        .track_focus(&install.cancel)
        .on_click(cx.listener(|this, _, _, cx| this.cancel_install(cx)));
        let most = window.viewport_size().height - px(120.);
        let card = div()
            .id("install question")
            .debug_selector(|| "install question".into())
            .track_focus(&install.focus)
            .occlude()
            .w(px(WIDTH))
            .max_w_full()
            .max_h(most)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .child(
                div().px(px(22.)).pt(px(20.)).pb(px(12.)).flex_none().child(
                    mono(title)
                        .text_size(px(16.))
                        .line_height(px(22.))
                        .font_weight(FontWeight::BOLD),
                ),
            )
            .child(
                div()
                    .id("install body")
                    .min_h_0()
                    .px(px(22.))
                    .pb(px(18.))
                    .overflow_y_scroll()
                    .track_scroll(&install.scroll)
                    .child(body),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(22.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .children(self.trust_row(theme, cx))
                    .child(div().flex_1())
                    .child(no)
                    .children(yes),
            );
        let shade = gpui::black().opacity(if theme.dark { 0.55 } else { 0.3 });
        let modal = div()
            .absolute()
            .inset_0()
            .occlude()
            .px(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(crate::frame::rounding(window))
            .bg(shade)
            // What is behind it does not change meanwhile.
            .on_action(|_: &Undo, _, _| {})
            .on_action(|_: &Redo, _, _| {})
            .on_action(|_: &FindAction, _, _| {})
            .on_action(|_: &QuickSearch, _, _| {})
            .on_action(|_: &NewPage, _, _| {})
            .on_action(|_: &NextPage, _, _| {})
            .on_action(|_: &PreviousPage, _, _| {})
            .on_action(|_: &RenamePage, _, _| {})
            .on_action(|_: &ToggleSettings, _, _| {})
            // A click beside it is not an answer.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(crate::motion::drop_in(card, 8., "install in"));
        Some(deferred(modal).with_priority(2))
    }

    fn trust_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<Div> {
        let Asks::Question { all, trusts } = &self.install.as_ref()?.step else {
            return None;
        };
        let trusts = *trusts;
        all.needs_trust.then(|| {
            let toggle = keyboard(switch("trust", trusts, theme), theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(install) = &mut this.install
                        && let Asks::Question { trusts: now, .. } = &mut install.step
                    {
                        *now = !trusts;
                    }
                    cx.notify();
                },
            ));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(toggle)
                .child("I trust the author")
        })
    }
}

fn question(all: &Question, theme: Theme) -> Div {
    let new = all.replaces.as_ref().map(|old| {
        let changes = changes(all);
        let versions = format!("{} is here now, and this is {}.", old.version, all.version);
        let same = changes.is_empty().then(|| {
            "Author, license, permissions and servers are the same as before.".to_string()
        });
        let changes = changes.into_iter().map(|text| {
            div()
                .flex()
                .gap(px(10.))
                .child(
                    div()
                        .pt(px(1.))
                        .child(Icon::Warning.draw(15., theme.danger)),
                )
                .child(div().flex_1().min_w_0().child(text))
        });
        div()
            .debug_selector(|| "what changes".into())
            .pb(px(14.))
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap(px(6.))
            .line_height(relative(1.4))
            .child(versions)
            .children(same)
            .children(changes.collect::<Vec<_>>())
    });
    let text = |name: &'static str, value: String| {
        fact(name, theme).child(div().flex_1().min_w_0().child(value))
    };
    let from = match &all.commit {
        Some(commit) => {
            let commit: String = commit.chars().take(10).collect();
            format!("{} at {commit}", all.source)
        }
        None => all.source.clone(),
    };
    let works = all.artwork.iter().chain(&all.parts).map(words_of_work);
    let works: Vec<_> = works.map(|text| (text, String::new())).collect();
    let needs = (!all.needs.is_empty()).then(|| text("Needs", all.needs.join(", ")));
    let size = format!("{}, {} files", megabytes(all.bytes), all.files);
    let facts = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(text("Author", all.author.clone()))
        .child(text("Version", all.version.clone()))
        .child(text("Kind", all.kind.text().into()))
        .child(text(
            "License",
            all.license.clone().unwrap_or_else(|| "None named".into()),
        ))
        .children(
            (!works.is_empty())
                .then(|| fact("Also has", theme).child(notes(works.into_iter(), theme))),
        )
        .children(needs)
        .children(all.account.clone().map(|account| text("Account", account)))
        .child(text("Size", size))
        .child(text("From", from));
    let is_program = all.kind.is_program();
    let asks =
        (!all.permissions.is_empty()).then(|| {
            let all = all.permissions.iter();
            let all = all.map(|asked| (asked.permission.text(), asked.why.clone()));
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(fact("Asks for", theme).child(notes(all, theme)))
                // A program can do everything at once, whatever it says here.
                .children((!is_program).then(|| {
                    fact("", theme).child(
                        div().flex_1().min_w_0().text_color(theme.muted).child(
                            "It gets none of this now. usrdeck asks you about it afterwards.",
                        ),
                    )
                }))
        });
    let hosts = (!all.hosts.is_empty()).then(|| {
        let all = all.hosts.iter();
        let all = all.map(|host| (host.name.clone(), host.why.clone()));
        fact("Talks to", theme).child(notes(all, theme))
    });
    let read = all
        .reviewed
        .as_ref()
        .map(|_| "A person has read this version. That is no guarantee.".to_string());
    let warnings = all.warnings.iter().map(|warning| {
        let is_loud = !matches!(
            warning,
            Warning::NotReviewed | Warning::NotTested | Warning::Older { .. }
        );
        (warning.text(), is_loud)
    });
    let warnings = all
        .problem
        .iter()
        .map(|text| (text.clone(), true))
        .chain(warnings);
    let warnings = warnings.chain(read.map(|text| (text, false)));
    let warnings = warnings.map(|(text, is_loud)| {
        let icon = if is_loud {
            Icon::Warning.draw(15., theme.danger)
        } else {
            Icon::Info.draw(15., theme.muted)
        };
        div()
            .flex()
            .gap(px(10.))
            .child(div().flex_none().pt(px(1.)).child(icon))
            .child(div().flex_1().min_w_0().child(text))
    });
    let warnings = div()
        .debug_selector(|| "warnings".into())
        .pt(px(14.))
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap(px(10.))
        .line_height(relative(1.4))
        .children(warnings.collect::<Vec<_>>())
        .child("Made by its author, not by usrdeck. At your own risk.");
    let about = (!all.description.is_empty()).then(|| {
        div()
            .line_height(relative(1.4))
            .child(all.description.clone())
    });
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .children(new)
        .children(about)
        .child(facts)
        .children(asks)
        .children(
            matches!(all.kind, EntryKind::Html | EntryKind::Custom)
                .then_some("It runs inside of usrdeck and can only do what you allow there."),
        )
        .children(hosts)
        .child(warnings)
}
