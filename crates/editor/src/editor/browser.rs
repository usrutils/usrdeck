// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of plugins that others made. It is off until somebody turns it on, because it asks a
//! server. All texts in it are from others and only ever shown as text.

use gpui::{AnyElement, ClickEvent, Div, canvas, div, img, relative};
use usrdeck_core::catalog::{Browser, Catalog, Entry, EntryKind, InstallFrom, Update};

use super::inspector::{ROW, drop_button, is_web, tool};
use super::install::{fact, notes, words_of_work};
use super::*;
use crate::finder::loader;
use crate::icon::Icon;
use crate::menu::Item as Line;
use crate::theme::Theme;
use crate::widgets::{
    action_button, button, heading, keyboard, mono, setting, settings_panel, switch, tip,
};

/// Two cards are beside each other from this width of the window on.
const TWO: f32 = 860.;
/// The room for a picture, also while there is none, so that nothing moves.
const PICTURE: f32 = 116.;
const LARGE_PICTURE: f32 = 240.;

enum Preview {
    Waits,
    /// There is none after all.
    Missing,
    Here(Arc<RenderImage>),
}

pub(super) struct Shelf {
    /// None: the daemon does not know what this is.
    browser: Option<Browser>,
    catalog: Option<Box<Catalog>>,
    is_loading: bool,
    /// Why there is no list at all.
    failed: Option<String>,
    previews: HashMap<String, Preview>,
    pub(super) updates: Vec<Update>,
    query: Entity<Input>,
    category: Option<String>,
    kind: Option<EntryKind>,
    /// The page with the list is open.
    pub(super) is_open: bool,
    entry: Option<String>,
    /// Of the last question about an installation.
    pub(super) number: u64,
    _typed: Subscription,
}

impl Shelf {
    pub(super) fn new(cx: &mut Context<Editor>) -> Self {
        let query = cx.new(|cx| Input::new("", "Search plugins", cx).tab_stop());
        let typed = cx.observe(&query, |_, _, cx| cx.notify());
        Self {
            browser: None,
            catalog: None,
            is_loading: false,
            failed: None,
            previews: HashMap::new(),
            updates: Vec::new(),
            query,
            category: None,
            kind: None,
            is_open: false,
            entry: None,
            number: 0,
            _typed: typed,
        }
    }

    pub(super) fn disconnected(&mut self) {
        self.browser = None;
        self.is_loading = false;
        // Nobody answers these any more.
        self.previews
            .retain(|_, preview| !matches!(preview, Preview::Waits));
    }

    #[cfg(test)]
    pub(super) fn words_for_tests(&self) -> String {
        let ids = self.catalog.iter().flat_map(|catalog| &catalog.entries);
        let ids: Vec<_> = ids.map(|entry| entry.id.as_str()).collect();
        let previews = self.previews.values();
        let previews = previews.filter(|one| matches!(one, Preview::Here(_)));
        format!("{ids:?}, {} previews, {:?}", previews.count(), self.failed)
    }

    #[cfg(test)]
    pub(super) fn query_for_tests(&self) -> Entity<Input> {
        self.query.clone()
    }

    pub(super) fn is_on(&self) -> bool {
        self.browser.as_ref().is_some_and(|browser| browser.enabled)
    }

    /// The address, when it is not the collection of usrutils.
    fn other_source(&self) -> Option<&str> {
        let browser = self.browser.as_ref()?;
        browser.is_custom.then_some(browser.source.as_str())
    }
}

/// Whether all words are in one of the texts of the entry.
fn found(entry: &Entry, query: &str) -> bool {
    let tags = entry.tags.join(" ");
    let texts = [
        entry.name.as_str(),
        &entry.author,
        &entry.description,
        &entry.category,
        entry.kind.text(),
        &tags,
    ];
    let text = texts.join(" ").to_lowercase();
    let query = query.to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

fn date_text(date: &str) -> Option<String> {
    let date: jiff::Timestamp = date.parse().ok()?;
    let date = date.to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(date.strftime("%-d %B %Y").to_string())
}

fn icon_of_kind(kind: EntryKind) -> Icon {
    match kind {
        EntryKind::Html | EntryKind::Custom => Icon::Browsers,
        EntryKind::Icons => Icon::SquaresFour,
        EntryKind::Included | EntryKind::Native | EntryKind::Compiled | EntryKind::OtherApp => {
            Icon::PuzzlePiece
        }
    }
}

impl Editor {
    pub(super) fn hear_browser(&mut self, browser: Browser, cx: &mut Context<Self>) {
        let old = self.shelf.browser.replace(browser);
        let source = |browser: &Browser| browser.source.clone();
        if old.as_ref().map(source) != self.shelf.browser.as_ref().map(source) {
            self.forget_list(cx);
        }
        if self.shelf.is_on() {
            if self.shelf.is_open {
                self.load_list(false, cx);
            }
        } else {
            self.shelf.is_open = false;
            self.shelf.updates.clear();
        }
    }

    fn forget_list(&mut self, cx: &mut Context<Self>) {
        (self.shelf.catalog, self.shelf.failed) = (None, None);
        for (_, preview) in self.shelf.previews.drain() {
            if let Preview::Here(image) = preview {
                cx.defer(move |cx| cx.drop_image(image, None));
            }
        }
    }

    /// Only when somebody wants to see it, since this may ask the server.
    fn load_list(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.shelf.is_loading || self.connection != Connection::Online {
            return;
        }
        self.shelf.is_loading = true;
        self.shelf.failed = None;
        self.link.send(Call::PluginCatalog { refresh });
        cx.notify();
    }

    pub(super) fn hear_catalog(
        &mut self,
        result: Result<Box<Catalog>, String>,
        cx: &mut Context<Self>,
    ) {
        self.shelf.is_loading = false;
        match result {
            Ok(catalog) => {
                let old = self.shelf.catalog.as_ref();
                if old.is_some_and(|old| old.commit != catalog.commit) {
                    self.forget_list(cx);
                }
                self.shelf.catalog = Some(catalog);
                self.link.send(Call::PluginUpdates { refresh: false });
            }
            Err(problem) => self.shelf.failed = Some(problem),
        }
    }

    pub(super) fn hear_preview(
        &mut self,
        id: &str,
        picture: Option<RgbaImage>,
        cx: &mut Context<Self>,
    ) {
        let preview = match picture {
            Some(mut pixels) if pixels.width() > 0 && pixels.height() > 0 => {
                // GPUI wants blue first.
                for pixel in pixels.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                Preview::Here(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
            }
            _ => Preview::Missing,
        };
        if let Some(Preview::Here(old)) = self.shelf.previews.insert(id.into(), preview) {
            cx.defer(move |cx| cx.drop_image(old, None));
        }
    }

    /// Once for each entry, when it is on the screen.
    fn want_preview(&mut self, id: &str) {
        if self.connection == Connection::Online && !self.shelf.previews.contains_key(id) {
            self.shelf.previews.insert(id.into(), Preview::Waits);
            self.link.send(Call::PluginPreview { id: id.into() });
        }
    }

    fn open_shelf(&mut self, cx: &mut Context<Self>) {
        (self.shelf.is_open, self.shelf.entry) = (true, None);
        self.load_list(false, cx);
        cx.notify();
    }

    /// For shots.rs.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn show_entry_for_tests(&mut self, id: &str, cx: &mut Context<Self>) {
        self.shelf.entry = Some(id.into());
        cx.notify();
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        let mut entries = self.shelf.catalog.as_ref()?.entries.iter();
        entries.find(|entry| entry.id == id)
    }

    // Drawing

    /// In the head of the page with the installed plugins.
    pub(super) fn browser_row(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let browser = self.shelf.browser.as_ref()?;
        let on = browser.enabled;
        let note = match self.shelf.other_source() {
            Some(source) => format!(
                "Loads a list of plugins from {source} when you open it. That is not the \
                 collection of usrutils, and the server sees your IP address."
            ),
            None => "Loads a list of plugins from GitHub when you open it. GitHub sees your IP \
                     address then."
                .into(),
        };
        let toggle = keyboard(switch("plugin browser", on, theme), theme).on_click(
            cx.listener(move |this, _, _, _| this.link.send(Call::SetBrowser { enabled: !on })),
        );
        let open = on.then(|| {
            keyboard(button("Browse…", theme), theme)
                .on_click(cx.listener(|this, _, _, cx| this.open_shelf(cx)))
        });
        let row = setting("Plugins of others", note, theme).child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(14.))
                .children(open)
                .child(toggle),
        );
        Some(row.into_any_element())
    }

    /// What is newer in the list, and what one should know about.
    pub(super) fn updates_panel(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = self.shelf.updates.iter().filter_map(|update| {
            let removed = update.removed.as_ref();
            let removed = removed.map(|removed| format!("{} {}", removed.what, removed.todo));
            let problem = removed.or_else(|| update.problem.clone());
            if let Some(problem) = problem {
                let label = setting(update.name.clone(), "", theme);
                let text = div()
                    .flex_1()
                    .text_color(theme.danger)
                    .line_height(relative(1.35))
                    .child(problem);
                return Some(label.child(text).into_any_element());
            }
            let newer = update.newer.as_ref()?;
            let note = format!("{} is here, and {newer} is in the list", update.version);
            let (id, name) = (update.id.clone(), update.name.clone());
            let get = button(format!("Update to {newer}…"), theme)
                .debug_selector(|| format!("update {}", update.id))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let from = InstallFrom::Catalog(id.clone());
                    this.prepare_install(from, name.clone(), cx);
                }));
            let row = setting(update.name.clone(), note, theme).child(keyboard(get, theme));
            Some(row.into_any_element())
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| settings_panel(rows, theme).into_any_element())
    }

    pub(super) fn browse_page(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let entry = self.shelf.entry.as_ref().and_then(|id| self.entry(id));
        if let Some(entry) = entry {
            return vec![self.entry_page(entry, theme, cx)];
        }
        let is_loading = self.shelf.is_loading;
        let back = tool("installed plugins", Icon::ArrowLeft, theme)
            .tooltip(tip("Installed plugins"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shelf.is_open = false;
                cx.notify();
            }));
        let catalog = self.shelf.catalog.as_deref();
        let date = catalog.and_then(|catalog| date_text(&catalog.date));
        let state = if is_loading {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(loader(theme))
                .child("Loading…")
        } else {
            div().children(date.map(|date| format!("Last changed on {date}")))
        };
        let reload = action_button("Reload", false, !is_loading, theme).when(!is_loading, |one| {
            one.on_click(cx.listener(|this, _, _, cx| this.load_list(true, cx)))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(back)
            .child(heading("Plugins of others").text_size(px(14.)))
            .child(div().flex_1())
            .child(state.text_size(px(12.)).text_color(theme.muted))
            .child(reload);
        let mut page = vec![head.into_any_element()];
        let line = |icon: Icon, color, text: String| {
            div()
                .flex()
                .gap(px(10.))
                .line_height(relative(1.4))
                .child(div().flex_none().pt(px(1.)).child(icon.draw(15., color)))
                .child(div().flex_1().min_w_0().child(text))
                .into_any_element()
        };
        if let Some(source) = self.shelf.other_source() {
            let text = format!(
                "This list comes from {source} and not from the collection of usrutils. Nobody \
                 from usrutils has looked at what is in it."
            );
            page.push(line(Icon::Warning, theme.danger, text));
        }
        let Some(catalog) = catalog else {
            if let Some(problem) = &self.shelf.failed {
                let text = format!("The list cannot be loaded: {problem}");
                page.push(line(Icon::Warning, theme.danger, text));
            } else if self.connection != Connection::Online {
                let text = "The list comes from usrdeckd, which is not running.";
                page.push(line(Icon::Warning, theme.danger, text.into()));
            }
            return page;
        };
        let old = self.shelf.failed.as_ref().or(catalog.offline.as_ref());
        if let Some(reason) = old {
            let at = jiff::Timestamp::from_second(catalog.loaded).ok();
            let at = at.and_then(|at| date_text(&at.to_string()));
            let at = at.map_or_else(|| "before".into(), |at| format!("of {at}"));
            let text = format!("This is the list {at}. There is no newer one: {reason}");
            page.push(line(Icon::Info, theme.muted, text));
        }
        page.push(self.filters(catalog, theme, window, cx));

        let query = self.shelf.query.read(cx).text().to_string();
        let entries = catalog.entries.iter().filter(|entry| {
            let category = self.shelf.category.as_ref();
            category.is_none_or(|category| entry.category == *category)
                && self.shelf.kind.is_none_or(|kind| entry.kind == kind)
                && found(entry, &query)
        });
        let entries: Vec<_> = entries.collect();
        if entries.is_empty() {
            let text = if catalog.entries.is_empty() {
                "There is nothing in this list yet."
            } else {
                "Nothing fits. Try fewer words, or all categories and kinds."
            };
            page.push(
                div()
                    .debug_selector(|| "nothing found".into())
                    .py(px(24.))
                    .text_color(theme.muted)
                    .child(text)
                    .into_any_element(),
            );
        }
        let columns = if f32::from(window.viewport_size().width) < TWO {
            1
        } else {
            2
        };
        let rows = entries.chunks(columns).map(|row| {
            let cards: Vec<_> = row
                .iter()
                .map(|entry| self.card(entry, theme, cx))
                .collect();
            let missing = columns - row.len();
            div()
                .flex()
                .gap(px(12.))
                .children(cards)
                .children((0..missing).map(|_| div().flex_1()))
        });
        let rows: Vec<_> = rows.collect();
        page.push(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(rows)
                .into_any_element(),
        );
        page
    }

    fn filters(
        &self,
        catalog: &Catalog,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = &self.shelf.query;
        let is_focused = query.focus_handle(cx).is_focused(window);
        let search = div()
            .debug_selector(|| "search plugins".into())
            .flex_1()
            .min_w(px(180.))
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .bg(theme.panel)
            .border_1()
            .border_color(if is_focused {
                theme.accent
            } else {
                theme.track
            })
            .child(Icon::MagnifyingGlass.draw(15., theme.muted))
            .child(query.clone());
        let categories: Vec<(Option<String>, String)> =
            std::iter::once((None, "All categories".to_string()))
                .chain(catalog.categories.iter().map(|one| {
                    let count = catalog
                        .entries
                        .iter()
                        .filter(|entry| entry.category == one.id);
                    (
                        Some(one.id.clone()),
                        format!("{} ({})", one.name, count.count()),
                    )
                }))
                .collect();
        let kinds = EntryKind::ALL.into_iter();
        let kinds = kinds.filter(|kind| catalog.entries.iter().any(|entry| entry.kind == *kind));
        let kinds: Vec<(Option<EntryKind>, String)> =
            std::iter::once((None, "All kinds".to_string()))
                .chain(kinds.map(|kind| (Some(kind), kind.text().to_string())))
                .collect();
        let category = Self::shelf_choice(
            "category",
            categories,
            &self.shelf.category,
            |shelf, value| shelf.category = value,
            theme,
            cx,
        );
        let kind = Self::shelf_choice(
            "kind",
            kinds,
            &self.shelf.kind,
            |shelf, value| shelf.kind = value,
            theme,
            cx,
        );
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(search)
            .child(category)
            .child(kind)
            .into_any_element()
    }

    fn shelf_choice<T: Clone + PartialEq + 'static>(
        id: &'static str,
        options: Vec<(T, String)>,
        now: &T,
        set: fn(&mut Shelf, T),
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = options.iter().find(|(value, _)| value == now);
        let name = name.map_or_else(String::new, |(_, name)| name.clone());
        let now = now.clone();
        let menu = drop_button(id, name, None, theme).on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                let entity = cx.entity();
                let entries = options.iter().cloned().map(|(value, name)| {
                    let (entity, is_now) = (entity.clone(), value == now);
                    Line::action(name, move |_, cx| {
                        entity.update(cx, |this, cx| {
                            set(&mut this.shelf, value.clone());
                            cx.notify();
                        });
                    })
                    .checked(is_now)
                });
                this.show_menu(entries.collect(), event.position(), window, cx);
            },
        ));
        keyboard(menu, theme).into_any_element()
    }

    /// The picture in a room that is always equally large.
    fn preview(&self, entry: &Entry, height: f32, theme: Theme, cx: &mut Context<Self>) -> Div {
        let preview = self.shelf.previews.get(&entry.id);
        let inside = match preview {
            Some(Preview::Here(image)) => img(Arc::clone(image))
                .max_w_full()
                .max_h_full()
                .object_fit(gpui::ObjectFit::ScaleDown)
                .into_any_element(),
            _ => icon_of_kind(entry.kind)
                .draw(28., theme.track)
                .into_any_element(),
        };
        // Only what can be seen is loaded.
        let watch = (entry.has_preview && preview.is_none()).then(|| {
            let (this, id) = (cx.weak_entity(), entry.id.clone());
            canvas(
                move |bounds, window, cx| {
                    if window.content_mask().bounds.intersects(&bounds) {
                        cx.defer(move |cx| {
                            this.update(cx, |this, _| this.want_preview(&id)).ok();
                        });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
        });
        div()
            .relative()
            .h(px(height))
            .flex_none()
            .p(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(theme.panel)
            .children(watch)
            .child(inside)
    }

    /// Install, update, or why not.
    fn get_button(&self, entry: &Entry, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = &entry.id;
        if entry.kind.is_link() {
            let page = entry.page.clone().filter(|page| is_web(page));
            let page = page.or_else(|| entry.homepage.clone().filter(|page| is_web(page)));
            return page.map_or_else(
                || div().into_any_element(),
                |page| {
                    keyboard(button("Open its page", theme), theme)
                        .debug_selector(|| format!("page of {id}"))
                        .tooltip(tip(page.clone()))
                        .on_click(move |_, _, cx| cx.open_url(&page))
                        .into_any_element()
                },
            );
        }
        if entry.kind == EntryKind::Included {
            return div()
                .flex_none()
                .text_color(theme.muted)
                .child(entry.kind.text())
                .into_any_element();
        }
        let is_newer = entry
            .installed
            .as_ref()
            .is_some_and(|here| usrdeck_core::catalog::is_newer(&entry.version, here));
        let (text, can) = match &entry.installed {
            _ if entry.problem.is_some() || entry.blocked.is_some() => ("Install".into(), false),
            Some(_) if is_newer => (format!("Update to {}", entry.version), true),
            Some(_) => ("Installed".into(), false),
            None => ("Install".to_string(), true),
        };
        let why = entry.problem.clone().or_else(|| entry.blocked.clone());
        let (from, name) = (InstallFrom::Catalog(id.clone()), entry.name.clone());
        action_button(text, false, can, theme)
            .debug_selector(|| format!("get {id}"))
            .when_some(why, |button, why| button.tooltip(tip(why)))
            .when(can, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    this.prepare_install(from.clone(), name.clone(), cx);
                }))
            })
            .into_any_element()
    }

    fn card(&self, entry: &Entry, theme: Theme, cx: &mut Context<Self>) -> Div {
        let small = |text: String| {
            div()
                .truncate()
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(text)
        };
        let license = entry.license.clone();
        let license = license.or_else(|| Some(entry.artwork.first()?.license.clone()));
        let read = match entry.reviewed {
            Some(_) => "Read by a person",
            None => "Not read by a person",
        };
        let state = match (&entry.problem, &entry.blocked) {
            (Some(problem), _) => small(problem.clone()).text_color(theme.danger),
            (None, Some(blocked)) => small(blocked.clone()),
            (None, None) => small(read.into()),
        };
        let id = entry.id.clone();
        let about = div()
            .id(SharedString::from(format!("entry {id}")))
            .debug_selector(|| format!("entry {id}"))
            .min_w_0()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(12.))
            .bg(theme.raised)
            .cursor_pointer()
            .hover(|card| card.bg(theme.hover))
            .child(self.preview(entry, PICTURE, theme, cx))
            .child(
                div()
                    .px(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().truncate().child(entry.name.clone()))
                    .child(small(match entry.kind {
                        EntryKind::Included => format!("By {}", entry.author),
                        kind => format!("{} by {}", kind.text(), entry.author),
                    }))
                    .child(
                        div()
                            .h(px(38.))
                            .line_clamp(2)
                            .line_height(px(19.))
                            .child(entry.description.clone()),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.shelf.entry = Some(id.clone());
                cx.notify();
            }));
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(theme.raised)
            .child(keyboard(about, theme))
            .child(
                div()
                    .px(px(14.))
                    .pb(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(license.map(small))
                            .child(state),
                    )
                    .child(self.get_button(entry, theme, cx)),
            )
    }

    fn entry_page(&self, entry: &Entry, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let back = tool("back to the list", Icon::ArrowLeft, theme)
            .tooltip(tip("All plugins"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shelf.entry = None;
                cx.notify();
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(back)
            .child(
                mono(entry.name.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(15.)),
            )
            .child(self.get_button(entry, theme, cx));
        let text = |name: &'static str, value: String| {
            fact(name, theme).child(div().flex_1().min_w_0().child(value))
        };
        let list = |name: &'static str, all: &[String]| {
            (!all.is_empty()).then(|| text(name, all.join(", ")))
        };
        let catalog = self.shelf.catalog.as_ref();
        let category = catalog.and_then(|catalog| {
            let mut all = catalog.categories.iter();
            all.find(|one| one.id == entry.category)
        });
        let read = match &entry.reviewed {
            Some(read) => format!(
                "A person has read this version on {}. That is no guarantee.",
                read.date
            ),
            None => "Nobody has read all of the code of this version.".into(),
        };
        let works = entry.artwork.iter().chain(&entry.parts).map(words_of_work);
        let works: Vec<_> = works.map(|text| (text, String::new())).collect();
        let reasons = |name: &'static str, all: &[usrdeck_core::catalog::Reason]| {
            (!all.is_empty()).then(|| {
                let all = all.iter().map(|one| {
                    let permission = one.name.parse::<usrdeck_core::grant::Permission>();
                    let name = permission.map_or_else(|_| one.name.clone(), |one| one.text());
                    (name, one.why.clone())
                });
                fact(name, theme).child(notes(all, theme))
            })
        };
        let links = [
            ("Its page in the collection", &entry.page),
            ("Website", &entry.homepage),
            ("Code", &entry.source),
        ];
        let links = links.into_iter().filter_map(|(name, address)| {
            let address = address.clone().filter(|address| is_web(address))?;
            Some(web_link(name, name, address, theme))
        });
        let problem = entry.problem.clone().map(|text| (text, theme.danger));
        let blocked = entry.blocked.clone().map(|text| (text, theme.text));
        let problem = problem.or(blocked).map(|(text, color)| {
            div()
                .debug_selector(|| "entry problem".into())
                .flex()
                .gap(px(10.))
                .line_height(relative(1.4))
                .child(
                    div()
                        .flex_none()
                        .pt(px(1.))
                        .child(Icon::Warning.draw(15., color)),
                )
                .child(div().flex_1().min_w_0().text_color(color).child(text))
        });
        let facts = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(text("Author", entry.author.clone()))
            .child(text("Version", entry.version.clone()))
            .children(entry.installed.clone().map(|here| text("Installed", here)))
            .child(text("Kind", entry.kind.text().into()))
            .children(category.map(|category| text("Category", category.name.clone())))
            .children(
                entry
                    .license
                    .clone()
                    .map(|license| text("License", license)),
            )
            .children(
                (!works.is_empty())
                    .then(|| fact("Also has", theme).child(notes(works.into_iter(), theme))),
            )
            .children(list("Runs on", &entry.platforms))
            .children(list("Tried on", &entry.tested))
            .children(list("Needs", &entry.needs))
            .children(
                entry
                    .account
                    .clone()
                    .map(|account| text("Account", account)),
            )
            .children(reasons("Asks for", &entry.permissions))
            .children(reasons("Talks to", &entry.hosts))
            .child(text("Review", read));
        div()
            .debug_selector(|| "entry page".into())
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(head)
            .children(problem)
            .children(entry.has_preview.then(|| {
                self.preview(entry, LARGE_PICTURE, theme, cx)
                    .bg(theme.raised)
            }))
            .child(
                div()
                    .line_height(relative(1.45))
                    .child(entry.description.clone()),
            )
            .child(facts)
            .child(div().flex().flex_wrap().gap(px(8.)).children(links))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_for_people() {
        assert_eq!(
            date_text("2026-12-28T12:15:00Z").as_deref(),
            Some("28 December 2026")
        );
        assert_eq!(date_text("yesterday"), None);
    }
}
