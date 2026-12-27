// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What pages and other plugins can do with Discord. They never get a token, the application, the
//! sign-in or the ids of people, and nobody can sign in or out from here.

use usrdeck_builtin::Apis;

use super::*;

pub const APIS: Apis = &[
    (
        "state",
        "Whether Discord is connected, mute and deafen, and who is in the voice channel",
    ),
    ("mute", "Mutes (true) or unmutes (false) the user"),
    ("deafen", "Deafens (true) or undeafens (false) the user"),
    (
        "join",
        "Goes into the voice channel with this id. { id, move: true } leaves another one",
    ),
    ("leave", "Leaves the voice channel"),
    ("change", "Event: something has changed. It has the state"),
];

const ENDED: &str = "The connection to Discord has ended";

#[derive(Default)]
pub(super) struct Pages {
    /// Somebody wants to hear about changes.
    pub(super) listened: bool,
    /// Questions from before Discord told everything.
    waiting: Vec<(u64, String, Value)>,
    /// It did not work. Until then no question tries it again.
    pub(super) pause: Option<Instant>,
    told: Option<Value>,
}

impl Engine {
    /// Something is shown, or somebody listens.
    pub(super) fn is_used(&self) -> bool {
        self.pages.listened || !self.items.is_empty()
    }

    pub(super) fn listened(&mut self, is_on: bool, now: Instant) {
        self.pages.listened = is_on;
        self.pages.told = None;
        if is_on {
            self.wanted(now);
        } else {
            self.listen(now);
            if !self.is_used() {
                // The connection stays, see the top of this crate.
                self.retry = None;
            }
        }
    }

    pub(super) fn asked_by_page(&mut self, id: u64, name: String, with: Value, now: Instant) {
        let is_paused = self.pages.pause.is_some_and(|pause| now < pause);
        if self.phase == Phase::Off && self.retry.is_none() && !self.stuck && !is_paused {
            self.connect(false);
        }
        self.pages.waiting.push((id, name, with));
    }

    /// Discord is about to say more. The window of the sign-in does not count, because a person
    /// may need minutes for it.
    fn is_busy(&self) -> bool {
        match self.phase {
            Phase::Off | Phase::Asking => false,
            Phase::Opening | Phase::Exchanging | Phase::Proving => true,
            Phase::Ready => {
                let mut open = self.asked.values();
                open.any(|(what, _)| matches!(what, What::Voice | What::Channel))
            }
        }
    }

    /// After everything that happens.
    pub(super) fn serve_pages(&mut self, now: Instant) {
        if self.is_busy() {
            return;
        }
        for (id, name, with) in std::mem::take(&mut self.pages.waiting) {
            if name == "state" {
                self.out.answer(id, Ok(self.for_pages()));
                continue;
            }
            match self.order_of(&name, &with) {
                Ok(Some((command, arguments))) => {
                    let message = json!({"cmd": command, "args": arguments});
                    self.ask(message, What::Page(id), now);
                    // It could not even be sent.
                    if self.phase != Phase::Ready {
                        self.out.answer(id, Err(ENDED.into()));
                    }
                }
                Ok(None) => self.out.answer(id, Ok(Value::Null)),
                Err(problem) => self.out.answer(id, Err(problem)),
            }
        }
        if self.pages.listened {
            let state = self.for_pages();
            if self.pages.told.as_ref() != Some(&state) {
                self.out.emit("change", state.clone());
                self.pages.told = Some(state);
            }
        }
    }

    fn for_pages(&self) -> Value {
        let is_connected = self.phase == Phase::Ready;
        let voice = self.state.voice.as_ref();
        // Nobody asks Discord for it otherwise, and "false" would be a guess.
        let knows_speakers = self.heard[1].is_some();
        let channel = self.state.channel.as_ref().map(|channel| {
            let people = channel.people.iter().map(|person| {
                json!({
                    "name": person.name,
                    "is_me": person.id == self.state.own,
                    "muted": person.muted,
                    "deafened": person.deaf,
                    "speaks": knows_speakers.then_some(person.speaks),
                })
            });
            let people: Vec<_> = people.collect();
            json!({"id": channel.id, "name": channel.name, "people": people})
        });
        json!({
            "connected": is_connected,
            "problem": (!is_connected).then(|| self.trouble()),
            "muted": voice.map(Voice::is_silent),
            "deafened": voice.map(|voice| voice.deaf),
            "channel": channel,
        })
    }

    /// None: it is like that already.
    fn order_of(&self, name: &str, with: &Value) -> Result<Option<(&'static str, Value)>, String> {
        if self.phase != Phase::Ready {
            return Err(self.trouble().into());
        }
        let on = || {
            let on = with.as_bool();
            on.ok_or_else(|| format!("{name} takes true or false"))
        };
        Ok(match name {
            "mute" => {
                let on = !on()?;
                let voice = self.state.voice.as_ref();
                let settings = voice.map_or_else(|| json!({"mute": !on}), |v| v.microphone(on));
                Some(("SET_VOICE_SETTINGS", settings))
            }
            "deafen" => Some(("SET_VOICE_SETTINGS", json!({"deaf": on()?}))),
            "join" => {
                let id = with.as_str().or(with["id"].as_str()).unwrap_or_default();
                let is_id = (1..=22).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit());
                if !is_id {
                    return Err("join takes the id of a voice channel, as text".into());
                }
                let channel = self.state.channel.as_ref();
                if channel.is_some_and(|channel| channel.id == id) {
                    return Ok(None);
                }
                let mut arguments = json!({"channel_id": id, "timeout": 10});
                if with["move"] == true {
                    arguments["force"] = json!(true);
                }
                Some(("SELECT_VOICE_CHANNEL", arguments))
            }
            "leave" if self.state.channel.is_none() => None,
            "leave" => Some(("SELECT_VOICE_CHANNEL", json!({"channel_id": null}))),
            _ => return Err(format!("Discord does not offer {name}")),
        })
    }

    /// The connection ends. What was asked on it gets no answer any more.
    pub(super) fn let_pages_go(&mut self) {
        for (what, _) in self.asked.values() {
            if let What::Page(id) = what {
                self.out.answer(*id, Err(ENDED.into()));
            }
        }
    }
}
