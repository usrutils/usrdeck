// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The list of plugins with their settings. Those that come with usrdeck can be removed too.

use gpui::{AnyElement, Div, ExternalPaths, PathPromptOptions, div, relative};
use serde_json::Value;
use usrdeck_core::action::FieldKind;
use usrdeck_core::grant::SubjectKind;
use usrdeck_core::ipc::PluginKind;
use usrdeck_plugins::package::{self, Package};

use super::*;
use crate::theme::Theme;
use crate::widgets::{
    action_button, button, keyboard, mono, setting, setting_row, settings_panel, tip,
};

/// The ids of plugins in `plugin_items` start with it. Items never have a space in their id.
pub(super) const PLUGIN: &str = "plugin ";
/// Text goes to the daemon when nobody has typed for this long.
const OPTIONS_AFTER: Duration = Duration::from_millis(800);

pub(super) enum NewPlugin {
    Unpacking,
    Asked(Package),
}

fn plugin_item(plugin: &PluginInfo) -> Option<(Item, ActionInfo)> {
    let options = plugin.options.as_ref()?;
    let id = format!("{PLUGIN}{}", plugin.id);
    let item = Item {
        id: id.clone(),
        action: id.clone(),
        settings: Value::Object(options.values.clone()),
        look: Look::default(),
        extras: Vec::new(),
        menu: None,
        links: Vec::new(),
        size: usrdeck_core::span::KeySize::default(),
    };
    let info = ActionInfo {
        id,
        name: plugin.name.clone(),
        category: String::new(),
        note: String::new(),
        icon: String::new(),
        places: Vec::new(),
        width: 0,
        fields: options.fields.clone(),
        settings_page: None,
        help: None,
        menu: None,
        ignores_press: false,
        turns_pressed: false,
        presses_twice: None,
        spans_keys: false,
    };
    Some((item, info))
}

impl Editor {
    pub(super) fn hear_plugins(&mut self, plugins: Vec<PluginInfo>, cx: &mut Context<Self>) {
        self.plugin_items = plugins.iter().filter_map(plugin_item).collect();
        self.plugins = plugins;
        // What is being typed is newer.
        for (id, values) in &self.option_changes {
            let id = format!("{PLUGIN}{id}");
            let mut items = self.plugin_items.iter_mut();
            if let Some((item, _)) = items.find(|(item, _)| item.id == id) {
                for (key, value) in values {
                    item.settings[key] = value.clone();
                }
            }
        }
        self.want_search_icons(cx);
        self.refresh_fields(cx);
    }

    /// Those that come with usrdeck run only when something needs them, and can say how they are
    /// only then. They also hear that the settings of one of their items are open.
    pub(super) fn look_at_plugins(&mut self) {
        let is_open = self.settings_open == Some(settings_page::Category::Plugins);
        if !is_open {
            // Nobody sees the question any more.
            self.new_plugin = None;
        }
        if self.connection != Connection::Online {
            return;
        }
        let action = self.only_item().map(|item| item.action.as_str());
        let shown = action.and_then(|action| Some(action.split_once('/')?.0));
        let plugins = self.plugins.iter().filter(|plugin| {
            (is_open || shown == Some(plugin.id.as_str()))
                && plugin.kind == PluginKind::BuiltIn
                && !plugin.removed
                && !plugin.changed
        });
        let ids: Vec<String> = plugins.map(|plugin| plugin.id.clone()).collect();
        if self.looks_at != ids {
            self.looks_at.clone_from(&ids);
            self.link.send(Call::LookAtPlugins { ids });
        }
    }

    /// `item` is the id in `plugin_items`.
    pub(super) fn set_option(
        &mut self,
        item: &str,
        key: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let mut items = self.plugin_items.iter_mut();
        let Some((item, info)) = items.find(|(other, _)| other.id == item) else {
            return;
        };
        item.settings[key] = value.clone();
        let id = item.id.trim_start_matches(PLUGIN).to_string();
        let fields = info.fields.iter();
        let is_typed = fields.filter(|field| field.key == key).any(|field| {
            matches!(
                field.kind,
                FieldKind::Text { .. } | FieldKind::Number { .. }
            )
        });
        self.option_changes
            .entry(id)
            .or_default()
            .insert(key.into(), value);
        if is_typed {
            self.sending_options = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(OPTIONS_AFTER).await;
                this.update(cx, |this, _| this.send_options()).ok();
            }));
        } else {
            self.send_options();
            self.refresh_fields(cx);
        }
        cx.notify();
    }

    pub(super) fn send_options(&mut self) {
        self.sending_options = None;
        for (id, values) in std::mem::take(&mut self.option_changes) {
            self.link.send(Call::SetPluginOptions { id, values });
        }
    }

    fn pick_plugin(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Install".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.install_plugin(path, cx);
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

    /// Whether there was a plugin among the files.
    pub(super) fn install_dropped(
        &mut self,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut plugins = paths
            .paths()
            .iter()
            .filter(|path| package::is_package(path));
        let Some(path) = plugins.next().cloned() else {
            return false;
        };
        if plugins.next().is_some() {
            self.tell_problem("Drop one plugin after the other.", cx);
        } else {
            self.install_plugin(path, cx);
        }
        true
    }

    /// Unpacks the file and asks. Nothing is installed before the yes.
    pub(super) fn install_plugin(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.connection != Connection::Online {
            return self.tell_problem("usrdeckd has to run to install a plugin.", cx);
        }
        if matches!(self.new_plugin, Some(NewPlugin::Unpacking)) {
            return;
        }
        if self.settings_open != Some(settings_page::Category::Plugins) {
            self.open_settings(settings_page::Category::Plugins, cx);
        }
        self.new_plugin = Some(NewPlugin::Unpacking);
        cx.notify();
        let work = cx.background_spawn(async move { package::unpack(&path) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                // Somebody left the page. The files go with the package.
                if this.new_plugin.is_none() {
                    return;
                }
                this.new_plugin = None;
                match result {
                    Ok(package) => this.new_plugin = Some(NewPlugin::Asked(package)),
                    Err(problem) => this.tell_problem(format!("{problem}."), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    #[cfg(test)]
    pub(super) fn ask_to_install(&mut self, package: Package, cx: &mut Context<Self>) {
        self.open_settings(settings_page::Category::Plugins, cx);
        self.new_plugin = Some(NewPlugin::Asked(package));
        cx.notify();
    }

    fn install_question(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let package = match self.new_plugin.as_ref()? {
            NewPlugin::Unpacking => {
                let row = setting_row().text_color(theme.muted).child("Unpacking…");
                return Some(row.into_any_element());
            }
            NewPlugin::Asked(package) => package,
        };
        let yes = button("Install", theme)
            .debug_selector(|| "install".into())
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(NewPlugin::Asked(package)) = this.new_plugin.take() {
                    let draft = package.hand_over();
                    this.link.send(Call::InstallPlugin { draft });
                }
                cx.notify();
            }));
        let no = button("Cancel", theme)
            .debug_selector(|| "do not install".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.new_plugin = None;
                cx.notify();
            }));
        let buttons = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(keyboard(no, theme))
            .child(keyboard(yes, theme));
        let row = setting(package.question(), package.warning(), theme).child(buttons);
        Some(row.into_any_element())
    }

    pub(super) fn plugin_list(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let folder = usrdeck_core::paths::data().join("plugins");
        let shown = folder.display().to_string();
        let open = keyboard(button("Open folder", theme), theme).on_click(cx.listener(
            move |this, _, _, cx| match std::fs::create_dir_all(&folder) {
                Ok(()) => cx.open_with_system(&folder),
                Err(error) => {
                    let text = format!("Cannot create {}: {error}", folder.display());
                    this.tell_problem(text, cx);
                }
            },
        ));
        let is_online = self.connection == Connection::Online;
        let reload = action_button("Reload", false, is_online, theme).when(is_online, |button| {
            button.on_click(cx.listener(|this, _, _, _| {
                this.link.send(Call::ReloadPlugins);
                this.link.send(Call::Plugins);
                this.link.send(Call::Actions);
            }))
        });
        let install = action_button("Install…", false, is_online, theme)
            .tooltip(tip(
                "A .streamDeckPlugin file. You can also drop it on this window",
            ))
            .when(is_online, |button| {
                button.on_click(cx.listener(|this, _, _, cx| this.pick_plugin(cx)))
            });
        let head = setting("Plugin folder", shown, theme).child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(install)
                .child(reload)
                .child(open),
        );
        let (removed, here): (Vec<_>, Vec<_>) =
            self.plugins.iter().partition(|plugin| plugin.removed);
        let mut plugins: Vec<_> = here
            .into_iter()
            .map(|plugin| self.plugin(plugin, theme, window, cx))
            .collect();
        if plugins.is_empty() {
            let text = if is_online {
                "No plugins are installed. The built-in actions work without any."
            } else {
                "The list comes from usrdeckd, which is not running."
            };
            plugins.push(
                setting_row()
                    .text_color(theme.muted)
                    .child(text)
                    .into_any_element(),
            );
        }
        let mut head = vec![head.into_any_element()];
        head.extend(self.install_question(theme, cx));
        let mut page = vec![
            settings_panel(head, theme).into_any_element(),
            settings_panel(plugins, theme).into_any_element(),
        ];
        if !removed.is_empty() {
            let rows = removed.into_iter().map(|plugin| {
                let id = plugin.id.clone();
                let add = button("Add back", theme)
                    .debug_selector(|| format!("add {}", plugin.id))
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.link.send(Call::AddPlugin { id: id.clone() });
                    }));
                setting(plugin.name.clone(), "Comes with usrdeck, removed", theme)
                    .child(keyboard(add, theme))
                    .into_any_element()
            });
            page.push(settings_panel(rows.collect(), theme).into_any_element());
        }
        page
    }

    fn plugin(
        &self,
        plugin: &PluginInfo,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = match plugin.kind {
            PluginKind::BuiltIn => "Built in",
            PluginKind::Native => "usrdeck plugin",
            PluginKind::Elgato => "Stream Deck plugin",
            PluginKind::Web => "HTML widgets",
        };
        let author = if plugin.author.is_empty() || plugin.kind == PluginKind::BuiltIn {
            kind.to_string()
        } else {
            format!("{kind} by {}", plugin.author)
        };
        let options = plugin.options.as_ref();
        let status = options.map(|options| options.status.clone());
        let status = status.filter(|status| !status.is_empty());
        let (state, color): (SharedString, _) = match (&plugin.problem, plugin.running) {
            // Its files are not the ones that came with usrdeck. Nothing is broken.
            _ if plugin.changed => ("Changed, off".into(), theme.track),
            (Some(_), _) => ("Problem".into(), theme.danger),
            (None, true) => match status {
                // It says itself how it is, good or bad.
                Some(status) => (status.into(), theme.track),
                None => ("Running".into(), theme.accent),
            },
            (None, false) if plugin.kind == PluginKind::BuiltIn => {
                ("Starts when needed".into(), theme.track)
            }
            (None, false) => ("Not running".into(), theme.track),
        };
        let small = |text: String, color| {
            div()
                .text_size(px(12.))
                .text_color(color)
                .child(SharedString::from(text))
        };
        let about = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .line_height(relative(1.35))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(SharedString::from(plugin.name.clone()))
                    .when(plugin.kind != PluginKind::BuiltIn, |name| {
                        name.child(
                            mono(plugin.version.clone())
                                .text_size(px(12.))
                                .text_color(theme.muted),
                        )
                    }),
            )
            .child(small(author, theme.muted))
            .children(plugin.problem.clone().map(|problem| {
                let color = if plugin.changed {
                    theme.text
                } else {
                    theme.danger
                };
                small(problem, color)
            }));
        let is_asked = self.removes_plugin.as_ref() == Some(&plugin.id);
        let remove = (matches!(plugin.kind, PluginKind::BuiltIn | PluginKind::Elgato) && !is_asked)
            .then(|| {
                let id = plugin.id.clone();
                let remove = button("Remove…", theme)
                    .debug_selector(|| format!("remove {}", plugin.id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.removes_plugin = Some(id.clone());
                        cx.notify();
                    }));
                keyboard(remove, theme)
            });
        let restore = plugin.changed.then(|| {
            let id = plugin.id.clone();
            let restore = button("Restore", theme)
                .debug_selector(|| format!("restore {}", plugin.id))
                .tooltip(tip(
                    "Puts the original files back and keeps yours beside them",
                ))
                .on_click(cx.listener(move |this, _, _, _| {
                    this.link.send(Call::AddPlugin { id: id.clone() });
                }));
            keyboard(restore, theme)
        });
        // Without one, the state stands at the edge.
        let buttons = (remove.is_some() || restore.is_some()).then(|| {
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .children(restore)
                .children(remove)
        });
        let head = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(about)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(div().size(px(8.)).bg(color))
                    .child(state),
            )
            .children(buttons);
        let question = is_asked.then(|| self.remove_question(plugin, theme, cx));
        let grants = self.code_state(SubjectKind::Plugin, &plugin.id).map(|state| {
            let text = if plugin.kind == PluginKind::Native {
                "Inside of usrdeck it may do what is switched on. Outside of it this plugin is a \
                 program like any other."
            } else {
                "It may do what is switched on."
            };
            self.grant_box(state, text, theme, cx)
        });
        setting_row()
            .debug_selector(|| format!("plugin {}", plugin.id))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(head)
                    .children(question)
                    .children(self.plugin_options(plugin, theme, window, cx))
                    .children(grants),
            )
            .into_any_element()
    }

    fn remove_question(&self, plugin: &PluginInfo, theme: Theme, cx: &mut Context<Self>) -> Div {
        let warning = plugin
            .options
            .as_ref()
            .map(|options| options.warning.clone());
        let mut text = format!(
            "Remove {}? Its items stay on the deck, but do nothing until you {}.",
            plugin.name,
            if plugin.kind == PluginKind::BuiltIn {
                "add it back"
            } else {
                "install it again"
            }
        );
        if let Some(warning) = warning.filter(|warning| !warning.is_empty()) {
            text = format!("{text} {warning}");
        }
        let id = plugin.id.clone();
        let remove = button("Remove", theme)
            .text_color(theme.danger)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.removes_plugin = None;
                this.link.send(Call::RemovePlugin { id: id.clone() });
                cx.notify();
            }));
        let keep = button("Keep", theme).on_click(cx.listener(|this, _, _, cx| {
            this.removes_plugin = None;
            cx.notify();
        }));
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.35))
                    .child(text),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .child(keyboard(keep, theme))
                    .child(keyboard(remove, theme)),
            )
    }

    fn plugin_options(
        &self,
        plugin: &PluginInfo,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let options = plugin.options.as_ref()?;
        if options.fields.is_empty() && options.buttons.is_empty() {
            return None;
        }
        let id = format!("{PLUGIN}{}", plugin.id);
        let (item, _) = self.plugin_items.iter().find(|(item, _)| item.id == id)?;
        let fields = (!options.fields.is_empty())
            .then(|| self.own_fields(item, Some(&id), false, theme, window, cx));
        let buttons = options.buttons.iter().map(|one| {
            let (plugin, id) = (plugin.id.clone(), one.id.clone());
            let press = action_button(one.label.clone(), false, one.is_on, theme).when(
                one.is_on,
                |button| {
                    button.on_click(cx.listener(move |this, _, _, _| {
                        // It may need what was typed just now.
                        this.send_options();
                        this.link.send(Call::PressPluginButton {
                            id: plugin.clone(),
                            button: id.clone(),
                        });
                    }))
                },
            );
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(div().flex_none().child(press))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(one.note.clone()),
                )
        });
        let buttons: Vec<_> = buttons.collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(fields)
                .children(buttons),
        )
    }
}
