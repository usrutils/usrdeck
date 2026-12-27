// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! A closed page of the browser engine: it has the files that it was given and the servers that
//! the user allowed, and nothing else.

use serde_json::Value;
use webkit6::prelude::*;
use webkit6::{
    HardwareAccelerationPolicy, MemoryPressureSettings, NavigationPolicyDecision, NetworkProxyMode,
    NetworkProxySettings, NetworkSession, PolicyDecisionType, Settings, UserContentInjectedFrames,
    UserContentManager, UserScript, UserScriptInjectionTime, WebContext, WebView, gdk,
};

use crate::files::{self, Files};

const SCRIPT: &str = include_str!("widget.js");
/// In MiB. An empty page takes about a third of it.
const MEMORY: u32 = 512;

/// Pages with the same process, files and rules.
pub struct Room {
    context: WebContext,
    session: NetworkSession,
    rules: String,
}

impl Room {
    pub fn new(files: Files, servers: &[String]) -> Self {
        let mut memory = MemoryPressureSettings::new();
        memory.set_memory_limit(MEMORY);
        // Of the limit. The process ends there.
        memory.set_kill_threshold(1.);
        memory.set_poll_interval(2.);
        let context = WebContext::builder()
            .memory_pressure_settings(&memory)
            .build();
        let rules = rules(servers);
        files::serve(&context, files, rules.clone());
        let session = NetworkSession::new_ephemeral();
        if servers.is_empty() {
            // The rules refuse everything already. This also stops what they do not cover, such
            // as looking up names ahead of time: there is nothing at port 1.
            let nowhere = NetworkProxySettings::new(Some("socks5://127.0.0.1:1"), &[]);
            session.set_proxy_settings(NetworkProxyMode::Custom, Some(&nowhere));
        }
        session.connect_download_started(|_, download| download.cancel());
        Self {
            context,
            session,
            rules,
        }
    }

    /// `about` is what the script starts with, and `hear` gets the messages of the page. With
    /// `other` it shares the process of that page. It can only go to addresses of its `host`.
    pub fn open(
        &self,
        about: &Value,
        other: Option<&WebView>,
        host: &str,
        hear: impl Fn(&str) + 'static,
    ) -> WebView {
        let settings = Settings::new();
        // The pictures are small, and copying them from the graphics card costs more than it saves.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        settings.set_enable_webrtc(false);
        settings.set_enable_page_cache(false);
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        let scripts = UserContentManager::new();
        scripts.add_script(&UserScript::new(
            &SCRIPT.replacen("START;", &format!("{about};"), 1),
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        scripts.register_script_message_handler("usrdeck", None);
        scripts.connect_script_message_received(Some("usrdeck"), move |_, value| {
            hear(&value.to_str());
        });
        let builder = WebView::builder()
            .settings(&settings)
            .user_content_manager(&scripts)
            .default_content_security_policy(self.rules.clone());
        let view = match other {
            Some(other) => builder.related_view(other),
            None => builder
                .web_context(&self.context)
                .network_session(&self.session),
        }
        .build();
        // With a transparent one, WebKit leaves out what did not change since the last frame.
        view.set_background_color(&gdk::RGBA::BLACK);
        let root = files::root(host);
        view.connect_decide_policy(move |_, decision, kind| {
            let is_answer = kind == PolicyDecisionType::Response;
            if is_answer || is_own_page(decision.downcast_ref(), &root) {
                return false;
            }
            decision.ignore();
            true
        });
        view.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        // alert() and the like would open a window.
        view.connect_script_dialog(|_, _| true);
        view
    }
}

fn is_own_page(decision: Option<&NavigationPolicyDecision>, root: &str) -> bool {
    let request = decision
        .and_then(|decision| decision.navigation_action())
        .and_then(|action| action.request());
    let address = request.and_then(|request| request.uri());
    address.is_some_and(|address| address.starts_with(root))
}

/// What the page may load, as a Content-Security-Policy.
fn rules(servers: &[String]) -> String {
    let mut from = String::from("usrdeck: data: blob:");
    for server in servers {
        // Without a port, a rule means only the usual one.
        for scheme in ["https", "http", "wss", "ws"] {
            from += &format!(" {scheme}://{server}");
        }
    }
    format!(
        "default-src 'unsafe-inline' 'unsafe-eval' {from}; \
         frame-src 'none'; object-src 'none'; form-action 'none'"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_is_closed_unless_somebody_asks() {
        assert!(!rules(&[]).contains("http"));
        let some = rules(&["example.org".into()]);
        assert!(some.contains(" https://example.org "));
        assert!(!some.contains('*'));
    }

    #[test]
    fn the_script_gets_its_start() {
        assert_eq!(SCRIPT.matches("START;").count(), 1);
    }
}
