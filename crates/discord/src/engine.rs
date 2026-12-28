// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The thread of the provider: the connection, the sign-in, and the items.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use usrdeck_builtin::dress::Dress;
use usrdeck_builtin::fields;
use usrdeck_builtin::pen::Pen;
use usrdeck_builtin::worker::{Event, Out, spawn, switch};
use usrdeck_core::action::Place;
use usrdeck_core::model::Look;
use usrdeck_core::provider::{Button, FromProvider, Options, ToProvider};

use crate::actions::{self, Choices, Kind, Order, Press, SHARED};
use crate::link::{self, Closed, Link, News};
use crate::names::Names;
use crate::state::{Channel, Shared, State, Voice, line};
use crate::token::{self, Refusal, Safe, Token};

#[path = "page.rs"]
mod page;

pub use page::APIS;
use page::Pages;

const APPLICATION: &str = "application_id";
const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
/// Whether the user wants the screen share and the camera.
const SHARING: &str = "sharing";
/// Asked for only then. A sign-in without them stays as it always was.
const MORE_SCOPES: [&str; 4] = [
    "rpc.screenshare.read",
    "rpc.screenshare.write",
    "rpc.video.read",
    "rpc.video.write",
];
/// Until the next try, from the first to all later ones.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
const PATIENCE: Duration = Duration::from_secs(15);
/// For the window that somebody has to read.
const READING: Duration = Duration::from_secs(10 * 60);
/// At the end, for a new token that is on its way. The old one is worth nothing then.
const FAREWELL: Duration = Duration::from_secs(3);
/// The channels are asked for again when an item needs them after this time.
const STALE: Duration = Duration::from_secs(10 * 60);
const MOST_SERVERS: usize = 200;
const MOST_CHANNELS: usize = 1000;
const WARNING: &str = "Discord puts your voice settings back when usrdeck disconnects. If you \
    muted yourself from the deck, others can hear you again. Sign out first if you do not want to \
    use it again.";

/// Discord's code for somebody who is in another voice channel already.
const ELSEWHERE: i64 = 5003;

const UNKNOWN_COMMAND: i64 = 4002;
const NOT_ALLOWED: i64 = 4006;

const AWAY: &str = "Discord is not running";
const SILENT: &str = "Discord does not answer";
const UNKNOWN: &str = "Discord does not know this Application ID";
const OFFLINE: &str = "Discord's server cannot be reached";
const OVER: &str = "The sign-in has ended. Press Connect.";
const NOT_PUBLIC: &str = "Switch on Public Client for your application, then press Connect";
const REFUSED: &str = "Discord did not accept the sign-in. Press Connect.";
const DECLINED: &str = "The sign-in was not confirmed in Discord";
const DECLINED_MORE: &str = "The sign-in was not confirmed in Discord. If Discord refuses it, \
    turn off \"Screen share and camera\" and press Connect.";
const LESS: &str = "Discord did not allow screen share and camera. The rest works as before.";
const HALF_OUT: &str = "Signed out here, but Discord did not confirm it. Remove the application \
    in the settings of Discord, under Authorized Apps.";

/// Other ones in tests.
pub struct Places {
    /// Of the socket.
    pub folders: Vec<PathBuf>,
    /// For the sign-in.
    pub server: String,
    /// For our files.
    pub state: PathBuf,
}

pub enum Own {
    /// With the number of the link.
    Link(u64, News),
    /// With the number of the request.
    Token(u64, Result<Token, Refusal>),
    Revoked(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Off,
    /// Looks for the socket.
    Opening,
    /// The window in Discord is open.
    Asking,
    /// Waits for a token.
    Exchanging,
    /// Shows the token to Discord.
    Proving,
    Ready,
}

/// What an answer is for.
enum What {
    /// With the secret text of this sign-in.
    Authorize(String),
    Authenticate,
    Subscribe,
    Voice,
    Channel,
    /// The volume of an item.
    Level(String),
    /// Something else that an item asked for.
    Item(String),
    /// The screen share or the camera of an item.
    Shared(String),
    /// The events for them.
    SharedEvents,
    /// The question of a page with this number.
    Page(u64),
    Servers,
    /// The channels of a server with this name.
    Channels(String),
}

struct Item {
    kind: Kind,
    settings: Value,
    place: Place,
    width: u32,
    height: u32,
    look: Look,
    /// Shown, or changed by the user.
    since: Instant,
    /// When something in it has moved.
    due: Option<Instant>,
    /// The volume that the dial has reached, until Discord has confirmed it.
    wanted: Option<f32>,
    /// Discord has not answered to the last volume yet.
    busy: bool,
    /// A newer volume that waits for that answer.
    next: Option<Order>,
}

pub struct Engine {
    out: Out,
    own: Sender<Event<Own>>,
    places: Places,
    safe: Safe,
    names: Names,
    /// None until the user entered one that can be right.
    application: Option<String>,
    items: HashMap<String, Item>,
    phase: Phase,
    /// Opens the window in Discord. Only after a press on "Connect".
    sign_in: bool,
    link: Option<Link>,
    links: u64,
    asked: HashMap<u64, (What, Instant)>,
    requests: u64,
    job: u64,
    /// A new token is on its way.
    exchanging: bool,
    /// This connection has a new token already, so another one would not help.
    refreshed: bool,
    problem: Option<&'static str>,
    /// The switch for the screen share and the camera.
    wants_more: bool,
    /// The sign-in that runs is for more scopes, and the old token still works.
    adding: bool,
    /// What did not work although the connection does.
    notice: Option<&'static str>,
    /// Trying again does not help, the user has to do something.
    stuck: bool,
    tries: usize,
    retry: Option<Instant>,
    state: State,
    /// The voice channel that Discord named last.
    place: Option<String>,
    /// The channels whose events come in: people, and who speaks.
    heard: [Option<String>; 2],
    channels: Choices,
    /// Servers whose channels are missing.
    servers: Vec<(String, String)>,
    listed: Option<Instant>,
    options: Options,
    /// Only somebody has spoken, which changes no names and no settings.
    is_quiet: bool,
    /// Discord keeps a setting only as long as the connection is there.
    is_busy: bool,
    pages: Pages,
}

const EVENTS: [&[&str]; 2] = [
    &[
        "VOICE_STATE_CREATE",
        "VOICE_STATE_UPDATE",
        "VOICE_STATE_DELETE",
    ],
    &["SPEAKING_START", "SPEAKING_STOP"],
];

impl Engine {
    pub fn new(out: Out, own: Sender<Event<Own>>, places: Places) -> Self {
        let safe = Safe::open(places.state.join("discord.json"));
        if let Some(problem) = &safe.problem {
            out.log(problem);
        }
        Self {
            out,
            own,
            safe,
            names: Names::load(places.state.join("discord-names.json")),
            places,
            application: None,
            items: HashMap::new(),
            phase: Phase::Off,
            sign_in: false,
            link: None,
            links: 0,
            asked: HashMap::new(),
            requests: 0,
            job: 0,
            exchanging: false,
            refreshed: false,
            problem: None,
            wants_more: false,
            adding: false,
            notice: None,
            stuck: false,
            tries: 0,
            retry: None,
            state: State::default(),
            place: None,
            heard: [None, None],
            channels: Vec::new(),
            servers: Vec::new(),
            listed: None,
            options: Options::default(),
            is_quiet: false,
            is_busy: false,
            pages: Pages::default(),
        }
    }

    pub fn run(mut self, inbox: Receiver<Event<Own>>) {
        self.tell();
        loop {
            let event = match self.next() {
                Some(next) => inbox.recv_timeout(next.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match event {
                Ok(Event::Host(message)) => self.host(*message, now),
                Ok(Event::Own(Own::Link(number, news))) => self.hear(number, news, now),
                Ok(Event::Own(Own::Token(job, result))) => self.token(job, result, now),
                Ok(Event::Own(Own::Revoked(is_done))) => {
                    if !is_done && self.problem.is_none() {
                        self.problem = Some(HALF_OUT);
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.wake(now),
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
            self.serve_pages(now);
            if !std::mem::take(&mut self.is_quiet) {
                self.tell();
            }
        }
        self.link = None;
        let end = Instant::now() + FAREWELL;
        while self.exchanging {
            match inbox.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Own(Own::Token(job, result))) => self.token(job, result, Instant::now()),
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    fn next(&self) -> Option<Instant> {
        let moves = self.items.values().filter_map(|item| item.due);
        let answers = self.asked.values().map(|(_, until)| *until);
        moves.chain(answers).chain(self.retry).min()
    }

    fn wake(&mut self, now: Instant) {
        if self.retry.is_some_and(|retry| now >= retry) {
            self.connect(false);
        }
        let late = self.asked.iter().filter(|(_, (_, until))| now >= *until);
        let late: Vec<u64> = late.map(|(number, _)| *number).collect();
        for number in late {
            match self.asked.remove(&number) {
                Some((What::Authorize(_), _)) => self.give_up(DECLINED),
                // One server that is slow does not matter.
                Some((What::Servers | What::Channels(_), _)) => self.next_server(now),
                // Discord may answer only after its own window, or not at all. The end of the
                // connection would turn on a microphone.
                Some((What::Shared(_) | What::SharedEvents, _)) => {}
                Some(_) => self.lost(SILENT, now),
                None => {}
            }
        }
        self.draw_all();
    }

    fn has_token(&self) -> bool {
        let token = self.safe.token.as_ref();
        token.is_some_and(|token| Some(&token.application) == self.application.as_ref())
    }

    fn has_scopes(&self, scopes: &[&str]) -> bool {
        let token = self.safe.token.as_ref();
        token.is_some_and(|token| scopes.iter().all(|scope| token.has(scope)))
    }

    /// Another sign-in could get the screen share and the camera.
    fn can_add(&self) -> bool {
        self.wants_more
            && matches!(self.phase, Phase::Off | Phase::Ready)
            && !self.exchanging
            && self.has_token()
            && !self.has_scopes(&MORE_SCOPES)
    }

    // The connection.

    fn connect(&mut self, sign_in: bool) {
        self.close();
        let Some(application) = self.application.clone() else {
            return;
        };
        if !sign_in && !self.has_token() {
            return;
        }
        // The answer to an earlier exchange still has to know what it was for.
        if sign_in || !self.exchanging {
            self.adding = sign_in && !self.stuck && self.has_token();
        }
        self.sign_in = sign_in;
        self.stuck = false;
        self.phase = Phase::Opening;
        let (own, number) = (self.own.clone(), self.links);
        link::start(self.places.folders.clone(), application, move |news| {
            own.send(Event::Own(Own::Link(number, news))).is_ok()
        });
    }

    /// Forgets everything that was only true for the last connection.
    fn close(&mut self) {
        self.link = None;
        self.links += 1;
        self.phase = Phase::Off;
        self.retry = None;
        self.refreshed = false;
        self.set_busy(false);
        self.let_pages_go();
        self.asked.clear();
        self.state = State::default();
        self.place = None;
        self.heard = [None, None];
        self.servers.clear();
        self.listed = None;
        for item in self.items.values_mut() {
            item.settle();
        }
    }

    fn set_busy(&mut self, is_on: bool) {
        if std::mem::replace(&mut self.is_busy, is_on) != is_on {
            self.out.send(FromProvider::Busy { is_on });
        }
    }

    fn lost(&mut self, problem: &'static str, now: Instant) {
        if self.adding && self.sign_in && self.phase != Phase::Opening {
            self.notice = Some(LESS);
        }
        self.close();
        self.sign_in = false;
        self.problem = Some(problem);
        self.pages.pause = Some(now + AGAIN[0]);
        if self.is_used() && self.has_token() {
            self.retry = Some(now + AGAIN[self.tries.min(AGAIN.len() - 1)]);
            self.tries += 1;
        }
    }

    fn give_up(&mut self, problem: &'static str) {
        if self.adding && self.sign_in {
            self.notice = Some(LESS);
            self.connect(false);
            return;
        }
        self.close();
        self.sign_in = false;
        self.problem = Some(problem);
        self.stuck = true;
    }

    fn ask(&mut self, message: Value, what: What, now: Instant) {
        self.requests += 1;
        let mut message = message;
        message["nonce"] = json!(self.requests.to_string());
        let wait = match what {
            // Without a program to share, Discord asks the user for one first.
            What::Authorize(_) | What::Shared(_) => READING,
            _ => PATIENCE,
        };
        let sent = self.link.as_mut().map(|link| link.send(&message));
        if matches!(sent, Some(Ok(()))) {
            // From here on the end of the connection would undo something, see the top of this
            // crate. It could turn on a microphone.
            let command = message["cmd"].as_str().unwrap_or_default();
            if command.starts_with("SET_") {
                self.set_busy(true);
            }
            self.asked.insert(self.requests, (what, now + wait));
        } else if sent.is_some() {
            self.lost(SILENT, now);
        }
    }

    fn hear(&mut self, number: u64, news: News, now: Instant) {
        if number != self.links {
            // Closes the socket of a link that nobody wants any more.
            if let News::Open(stream) = news {
                drop(Link::new(stream));
            }
            return;
        }
        match news {
            News::Open(stream) => {
                self.link = Some(Link::new(stream));
                self.prove(now);
            }
            News::Ping(body) => {
                let sent = self.link.as_mut().map(|link| link.pong(&body));
                if matches!(sent, Some(Err(_))) {
                    self.lost(SILENT, now);
                }
            }
            News::Closed(Closed::Unknown) => self.give_up(UNKNOWN),
            News::Closed(Closed::Refused(_)) => self.give_up(REFUSED),
            News::Closed(Closed::Away | Closed::Ended) => self.lost(AWAY, now),
            News::Message(message) => self.message(&message, now),
        }
        self.draw_all();
    }

    // The sign-in.

    fn prove(&mut self, now: Instant) {
        if self.sign_in {
            let Some((verifier, challenge)) = token::challenge() else {
                self.give_up(REFUSED);
                return;
            };
            self.phase = Phase::Asking;
            let arguments = json!({
                "client_id": self.application,
                "scopes": self.scopes(),
                "response_type": "code",
                "code_challenge": challenge,
                "code_challenge_method": "S256",
            });
            let message = json!({"cmd": "AUTHORIZE", "args": arguments});
            self.ask(message, What::Authorize(verifier), now);
            return;
        }
        let Some(token) = self.safe.token.clone() else {
            self.close();
            return;
        };
        if token.is_old() && !self.refreshed {
            self.refresh(token);
            return;
        }
        self.phase = Phase::Proving;
        let message = json!({"cmd": "AUTHENTICATE", "args": {"access_token": token.access}});
        self.ask(message, What::Authenticate, now);
    }

    fn scopes(&self) -> Vec<String> {
        let more: &[&str] = if self.wants_more { &MORE_SCOPES } else { &[] };
        SCOPES
            .iter()
            .chain(more)
            .map(|one| one.to_string())
            .collect()
    }

    fn refresh(&mut self, old: Token) {
        self.phase = Phase::Exchanging;
        // A token can be used once. The answer to the first request counts for this link too.
        if !self.exchanging {
            let server = self.places.server.clone();
            self.fetch(move || token::refresh(&server, &old));
        }
    }

    fn fetch(&mut self, get: impl FnOnce() -> Result<Token, Refusal> + Send + 'static) {
        self.job += 1;
        self.exchanging = true;
        let (own, job) = (self.own.clone(), self.job);
        spawn("discord-sign-in", move || {
            let _ = own.send(Event::Own(Own::Token(job, get())));
        });
    }

    fn revoke(&self, old: Token) {
        let (own, server) = (self.own.clone(), self.places.server.clone());
        spawn("discord-sign-out", move || {
            let is_done = token::revoke(&server, &old);
            let _ = own.send(Event::Own(Own::Revoked(is_done)));
        });
    }

    fn token(&mut self, job: u64, result: Result<Token, Refusal>, now: Instant) {
        if job != self.job {
            // The user has signed out in the meantime.
            if let Ok(token) = result {
                self.revoke(token);
            }
            return;
        }
        self.exchanging = false;
        let waits = self.phase == Phase::Exchanging;
        let adding = std::mem::take(&mut self.adding);
        // The new token has to be good for everything that the old one is for.
        let is_less = |token: &Token| !SCOPES.iter().all(|scope| token.has(scope));
        if adding && result.as_ref().map_or(true, is_less) {
            self.notice = Some(LESS);
            if waits {
                self.connect(false);
            }
            self.draw_all();
            return;
        }
        match result {
            Ok(token) => {
                let old = self.safe.token.take();
                let is_other = |old: &Token| old.application != token.application;
                if let Some(old) = old.filter(is_other) {
                    self.revoke(old);
                }
                if let Err(error) = self.safe.put(token) {
                    self.out
                        .log(format!("Cannot save the sign-in of Discord: {error}"));
                }
                if self.sign_in && self.wants_more && !self.has_scopes(&MORE_SCOPES) {
                    self.notice = Some(LESS);
                }
                self.sign_in = false;
                if waits && self.has_token() {
                    self.refreshed = true;
                    self.prove(now);
                }
            }
            Err(Refusal::Offline) if waits => self.lost(OFFLINE, now),
            Err(Refusal::Offline) => {}
            Err(Refusal::Over) => {
                self.safe.take();
                self.give_up(OVER);
            }
            Err(Refusal::NotPublic) => self.give_up(NOT_PUBLIC),
            Err(Refusal::Other) => self.give_up(REFUSED),
        }
        self.draw_all();
    }

    fn sign_out(&mut self) {
        self.close();
        // A token that is still on its way is taken back when it comes.
        self.job += 1;
        self.exchanging = false;
        self.adding = false;
        self.sign_in = false;
        self.stuck = false;
        self.problem = None;
        self.notice = None;
        self.channels.clear();
        self.names.clear();
        if let Some(token) = self.safe.take() {
            self.revoke(token);
        }
        self.draw_all();
    }

    // What Discord says.

    fn message(&mut self, message: &Value, now: Instant) {
        let data = &message["data"];
        if message["cmd"] == "DISPATCH" {
            self.event(message["evt"].as_str().unwrap_or_default(), data, now);
            return;
        }
        let number = message["nonce"].as_str().and_then(|text| text.parse().ok());
        let Some((what, _)) = number.and_then(|number: u64| self.asked.remove(&number)) else {
            return;
        };
        if message["evt"] == "ERROR" {
            self.refused(what, data["code"].as_i64().unwrap_or(0), now);
            return;
        }
        match what {
            What::Authorize(verifier) => {
                let application = self.application.clone().unwrap_or_default();
                let Some(code) = data["code"].as_str().map(String::from) else {
                    self.give_up(REFUSED);
                    return;
                };
                self.phase = Phase::Exchanging;
                let server = self.places.server.clone();
                let scopes = self.scopes();
                self.fetch(move || {
                    token::exchange(&server, &application, &code, &verifier, &scopes)
                });
            }
            What::Authenticate => {
                self.phase = Phase::Ready;
                self.problem = None;
                self.tries = 0;
                self.state.own = data["user"]["id"].as_str().unwrap_or_default().into();
                for event in ["VOICE_SETTINGS_UPDATE", "VOICE_CHANNEL_SELECT"] {
                    let message = json!({"cmd": "SUBSCRIBE", "evt": event, "args": {}});
                    self.ask(message, What::Subscribe, now);
                }
                let message = json!({"cmd": "GET_VOICE_SETTINGS", "args": {}});
                self.ask(message, What::Voice, now);
                self.share(now);
                self.look(now);
                self.list(now);
            }
            What::Voice => self.voice(data),
            What::Level(item) => {
                self.settled(data);
                self.level(&item, now);
            }
            What::Item(_) => self.settled(data),
            What::Page(id) => {
                self.settled(data);
                self.out.answer(id, Ok(Value::Null));
            }
            What::Channel => {
                self.state.channel = Channel::read(data);
                self.place = self
                    .state
                    .channel
                    .as_ref()
                    .map(|channel| channel.id.clone());
                self.listen(now);
            }
            What::Servers => {
                let servers = data["guilds"].as_array().into_iter().flatten();
                let pair = |one: &Value| {
                    let name = line(one["name"].as_str()?);
                    Some((one["id"].as_str()?.to_string(), name))
                };
                self.servers = servers.filter_map(pair).take(MOST_SERVERS).collect();
                self.channels.clear();
                self.next_server(now);
            }
            What::Channels(server) => {
                for one in data["channels"].as_array().into_iter().flatten() {
                    // Voice channels, and stages.
                    let is_voice = matches!(one["type"].as_i64(), Some(2 | 13));
                    let pair = one["id"].as_str().zip(one["name"].as_str());
                    if let Some((id, name)) = pair.filter(|_| is_voice)
                        && self.channels.len() < MOST_CHANNELS
                    {
                        let name = format!("{server}: {}", line(name));
                        self.channels.push((id.into(), name));
                    }
                }
                self.next_server(now);
            }
            // How it is now comes in an event.
            What::Subscribe | What::Shared(_) | What::SharedEvents => {}
        }
    }

    fn refused(&mut self, what: What, code: i64, now: Instant) {
        match what {
            What::Authorize(_) if self.wants_more => self.give_up(DECLINED_MORE),
            What::Authorize(_) => self.give_up(DECLINED),
            What::Authenticate => match self.safe.token.clone() {
                // It may have ended early.
                Some(token) if !self.refreshed => self.refresh(token),
                _ => self.give_up(REFUSED),
            },
            What::Item(item) | What::Level(item) => {
                if let Some(item) = self.items.get_mut(&item) {
                    item.settle();
                }
                let problem = match code {
                    ELSEWHERE => {
                        "You are in another channel. Allow the change in the settings.".into()
                    }
                    _ => refusal(code),
                };
                self.out.failed(&item, problem);
            }
            What::Page(id) => {
                let problem = match code {
                    ELSEWHERE => "You are in another channel. Use move: true to leave it.".into(),
                    _ => refusal(code),
                };
                self.out.answer(id, Err(problem));
            }
            What::Servers | What::Channels(_) => self.next_server(now),
            What::Shared(item) => {
                let problem = match code {
                    UNKNOWN_COMMAND => "This version of Discord does not offer this".into(),
                    NOT_ALLOWED => "Discord does not allow this for your application".into(),
                    _ => format!("Discord refused this ({code})"),
                };
                self.out.failed(&item, problem);
            }
            What::Voice | What::Channel | What::Subscribe | What::SharedEvents => {
                self.out.log(format!("Discord refused a request ({code})"));
            }
        }
    }

    fn event(&mut self, event: &str, data: &Value, now: Instant) {
        match event {
            "VOICE_SETTINGS_UPDATE" => self.voice(data),
            "VOICE_CHANNEL_SELECT" => {
                self.place = data["channel_id"].as_str().map(String::from);
                self.state.channel = None;
                // It ends with the call. If not, Discord has not said so.
                for shared in &mut self.state.shared {
                    shared.active = shared.active.filter(|active| !active);
                }
                // First the events and then the people, so nobody is missed.
                self.listen(now);
                if self.place.is_some() {
                    self.look(now);
                }
            }
            _ if let Some(place) = SHARED.iter().position(|(_, one, _)| *one == event) => {
                let shared = &mut self.state.shared[place];
                shared.active = data["active"].as_bool().filter(|_| shared.is_allowed);
            }
            _ => {
                self.is_quiet = EVENTS[1].contains(&event);
                if let Some(channel) = &mut self.state.channel {
                    channel.hear(event, data);
                }
            }
        }
    }

    fn voice(&mut self, data: &Value) {
        // Half an answer is not taken, and the last state may be wrong then.
        self.state.voice = Voice::read(data);
    }

    /// The answer to a change has the new settings, of the user or of another person.
    fn settled(&mut self, data: &Value) {
        if data["mode"].is_object() {
            self.voice(data);
        }
        let person = data["user_id"].as_str();
        let channel = self.state.channel.as_mut();
        let person = person
            .zip(channel)
            .and_then(|(id, channel)| channel.people.iter_mut().find(|person| person.id == id));
        if let Some(person) = person {
            if let Some(volume) = data["volume"].as_f64() {
                person.volume = volume as f32 / 100.0;
            }
            person.silenced = data["mute"].as_bool().unwrap_or(person.silenced);
        }
    }

    fn look(&mut self, now: Instant) {
        let message = json!({"cmd": "GET_SELECTED_VOICE_CHANNEL", "args": {}});
        self.ask(message, What::Channel, now);
    }

    /// Asks for the events of the channel. Who speaks comes often, so only while it is shown.
    fn listen(&mut self, now: Instant) {
        if self.phase != Phase::Ready {
            return;
        }
        let shows = |item: &Item| item.kind == Kind::Call && switch(&item.settings, "people", true);
        let speaks = self.pages.listened || self.items.values().any(shows);
        let wanted = [self.place.clone(), self.place.clone().filter(|_| speaks)];
        for (number, wanted) in wanted.into_iter().enumerate() {
            let old = std::mem::replace(&mut self.heard[number], wanted.clone());
            if old == wanted {
                continue;
            }
            for (command, channel) in [("UNSUBSCRIBE", old), ("SUBSCRIBE", wanted)] {
                let Some(channel) = channel else {
                    continue;
                };
                for event in EVENTS[number] {
                    let arguments = json!({"channel_id": channel});
                    let message = json!({"cmd": command, "evt": event, "args": arguments});
                    self.ask(message, What::Subscribe, now);
                }
            }
            if !speaks && let Some(channel) = &mut self.state.channel {
                channel
                    .people
                    .iter_mut()
                    .for_each(|person| person.speaks = false);
            }
        }
    }

    /// Asks for the events of the screen share and the camera, if both the user and Discord
    /// allow them.
    fn share(&mut self, now: Instant) {
        for (place, (_, event, scope)) in SHARED.into_iter().enumerate() {
            let is_allowed = self.wants_more && self.has_scopes(&[scope]);
            if self.phase != Phase::Ready || self.state.shared[place].is_allowed == is_allowed {
                continue;
            }
            self.state.shared[place] = Shared {
                is_allowed,
                active: None,
            };
            let command = if is_allowed {
                "SUBSCRIBE"
            } else {
                "UNSUBSCRIBE"
            };
            let message = json!({"cmd": command, "evt": event, "args": {}});
            self.ask(message, What::SharedEvents, now);
        }
    }

    /// Asks for the voice channels while an item offers them.
    fn list(&mut self, now: Instant) {
        let is_needed = self.items.values().any(|item| item.kind == Kind::Join);
        let is_new = self.listed.is_some_and(|listed| now < listed + STALE);
        if self.phase == Phase::Ready && is_needed && !is_new {
            self.listed = Some(now);
            self.ask(json!({"cmd": "GET_GUILDS", "args": {}}), What::Servers, now);
        }
    }

    fn next_server(&mut self, now: Instant) {
        if let Some((id, name)) = self.servers.pop() {
            let message = json!({"cmd": "GET_CHANNELS", "args": {"guild_id": id}});
            self.ask(message, What::Channels(name), now);
        }
    }

    // What the daemon says.

    fn host(&mut self, message: ToProvider, now: Instant) {
        match message {
            ToProvider::Show {
                item,
                action,
                settings,
                place,
                width,
                height,
                look,
                ..
            } => {
                let Some(kind) = Kind::from_id(&action) else {
                    self.out.failed(&item, "There is no such action");
                    return;
                };
                let shown = Item {
                    kind,
                    settings,
                    place,
                    width,
                    height,
                    look,
                    since: now,
                    due: None,
                    wanted: None,
                    busy: false,
                    next: None,
                };
                self.items.insert(item.clone(), shown);
                self.out.forget(&item);
                self.wanted(now);
                self.draw(&item);
            }
            ToProvider::Hide { item } => {
                let Some(gone) = self.items.remove(&item) else {
                    return;
                };
                self.out.forget(&item);
                // The last turn of the dial still counts.
                if let Some(order) = gone.next {
                    self.order(&item, order, now);
                }
                self.listen(now);
                if !self.is_used() {
                    // The connection stays, see the top of this crate. Only a lost one waits.
                    self.retry = None;
                }
            }
            ToProvider::Settings { item, settings } => {
                if let Some(shown) = self.items.get_mut(&item) {
                    shown.settings = settings;
                    shown.since = now;
                    self.wanted(now);
                    self.draw(&item);
                }
            }
            ToProvider::KeyDown { item } | ToProvider::DialDown { item, .. } => {
                self.act(&item, Press::Down, now);
            }
            ToProvider::Tap { item, x, y, .. } => self.act(&item, Press::Tap(x, y), now),
            ToProvider::DialTurn { item, steps, .. } => self.act(&item, Press::Turn(steps), now),
            ToProvider::Options { values } => self.set(&values, now),
            ToProvider::Button { id } => match id.as_str() {
                "connect" if self.phase == Phase::Off || self.can_add() => {
                    self.problem = None;
                    self.notice = None;
                    self.tries = 0;
                    self.connect(self.stuck || !self.has_token() || self.can_add());
                }
                "sign-out" => self.sign_out(),
                _ => {}
            },
            ToProvider::Ask { id, name, with, .. } => self.asked_by_page(id, name, with, now),
            ToProvider::Listened { is_on } => self.listened(is_on, now),
            // Letting go, units, and what only plugins with rights of their own get.
            _ => {}
        }
    }

    /// Something is shown or has changed. Gets what it needs.
    fn wanted(&mut self, now: Instant) {
        if self.phase == Phase::Off && self.retry.is_none() && !self.stuck {
            self.connect(false);
        }
        self.listen(now);
        self.list(now);
    }

    fn set(&mut self, values: &Map<String, Value>, now: Instant) {
        let wants_more = values.get(SHARING).and_then(Value::as_bool) == Some(true);
        if wants_more != self.wants_more {
            self.wants_more = wants_more;
            self.notice = None;
            self.share(now);
            self.draw_all();
        }
        let id = values.get(APPLICATION).and_then(Value::as_str);
        let id = id.map(str::trim).unwrap_or_default();
        let is_id = (15..=22).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit());
        let application = is_id.then(|| id.to_string());
        if application == self.application {
            return;
        }
        // The tokens of another application stay until the next sign-in, in case it comes back.
        self.close();
        self.application = application;
        self.sign_in = false;
        self.stuck = false;
        self.problem = None;
        self.notice = None;
        if self.is_used() {
            self.connect(false);
        }
        self.draw_all();
    }

    /// Why nothing can be done now.
    fn trouble(&self) -> &'static str {
        if self.application.is_none() {
            "Enter an Application ID in the settings of the Discord plugin"
        } else if !self.has_token() {
            "Press Connect in the settings of the Discord plugin"
        } else {
            self.problem.unwrap_or("Discord is not connected yet")
        }
    }

    fn act(&mut self, id: &str, press: Press, now: Instant) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if self.phase != Phase::Ready {
            self.out.failed(id, self.trouble());
            return;
        }
        let order = item
            .kind
            .act(&item.settings, press, item.width, &self.state, item.wanted);
        match order {
            Ok(Some(order)) => self.order(id, order, now),
            Ok(None) => {}
            Err(problem) => self.out.failed(id, problem),
        }
    }

    fn order(&mut self, id: &str, order: Order, now: Instant) {
        let what = match (order.level, self.items.get_mut(id)) {
            (Some(level), Some(item)) => {
                item.wanted = Some(level);
                if item.busy {
                    item.next = Some(order);
                    return;
                }
                item.busy = true;
                What::Level(id.into())
            }
            _ if SHARED.iter().any(|(command, ..)| *command == order.command) => {
                What::Shared(id.into())
            }
            _ => What::Item(id.into()),
        };
        self.ask(
            json!({"cmd": order.command, "args": order.arguments}),
            what,
            now,
        );
    }

    /// Discord has taken a volume. The dial may have turned on since.
    fn level(&mut self, id: &str, now: Instant) {
        if let Some(item) = self.items.get_mut(id) {
            let next = item.next.take();
            item.settle();
            if let Some(order) = next {
                self.order(id, order, now);
            }
        }
    }

    // What people see.

    /// Tells the daemon about actions and settings. Only changes are sent.
    fn tell(&mut self) {
        let mut chosen = Vec::new();
        for item in self.items.values() {
            let Some(id) = item.kind.chosen(&item.settings) else {
                continue;
            };
            chosen.push(id.to_string());
            let person = self
                .state
                .channel
                .as_ref()
                .and_then(|channel| channel.person(id));
            let channel = self.channels.iter().find(|(known, _)| known == id);
            let name = match item.kind {
                Kind::Person => person.map(|person| person.name.as_str()),
                _ => channel.map(|(_, name)| name.as_str()),
            };
            if let Some(name) = name {
                self.names.keep(id, name);
            }
        }
        let chosen_as = |kind: Kind| -> Vec<String> {
            let items = self.items.values().filter(|item| item.kind == kind);
            let ids = items.filter_map(|item| item.kind.chosen(&item.settings));
            ids.map(String::from).collect()
        };
        let channels = self.names.with(&self.channels, &chosen_as(Kind::Join));
        let people = self.names.with(&self.people(), &chosen_as(Kind::Person));
        self.out.actions(actions::infos(&channels, &people));

        let options = self.describe();
        if options != self.options {
            self.options = options.clone();
            self.out.send(FromProvider::Options(options));
        }
    }

    /// The others in the call.
    fn people(&self) -> Choices {
        let people = self
            .state
            .channel
            .iter()
            .flat_map(|channel| &channel.people);
        let others = people.filter(|person| person.id != self.state.own);
        others
            .map(|one| (one.id.clone(), one.name.clone()))
            .collect()
    }

    fn describe(&self) -> Options {
        let (has_token, is_off) = (self.has_token(), self.phase == Phase::Off);
        let status = match self.phase {
            _ if self.application.is_none() => "Enter an Application ID first",
            Phase::Off => self.problem.unwrap_or(match has_token {
                true => "Signed in",
                false => "Not signed in",
            }),
            Phase::Opening => "Looking for Discord",
            Phase::Asking => "Confirm the window in Discord",
            Phase::Exchanging | Phase::Proving => "Signing in",
            Phase::Ready if self.notice.is_some() => self.notice.unwrap_or_default(),
            Phase::Ready if self.can_add() => {
                "Connected. Press Connect for screen share and camera."
            }
            Phase::Ready => "Connected",
        };
        let field = fields::text(APPLICATION, "Application ID", "");
        let field = fields::note(field, "A number. The guide says how to get one.");
        let sharing = fields::switch(SHARING, "Screen share and camera", false);
        let sharing = fields::note(
            sharing,
            "Needs more permissions, so press Connect once more. Discord does not document this, \
             and it may stop working.",
        );
        let button = |id: &str, label: &str, note: &str, is_on| Button {
            id: id.into(),
            label: label.into(),
            note: note.into(),
            is_on,
        };
        let can_connect = (is_off || self.can_add()) && self.application.is_some();
        let has_any = self.safe.token.is_some() || self.exchanging;
        Options {
            status: status.into(),
            fields: vec![
                fields::help(field, "discord/#application"),
                fields::help(sharing, "discord/#sharing"),
            ],
            buttons: vec![
                button(
                    "connect",
                    "Connect",
                    if self.can_add() {
                        "Discord opens a window that you have to confirm. A mute from the deck \
                         ends with this."
                    } else {
                        "The first time, Discord opens a window that you have to confirm"
                    },
                    can_connect,
                ),
                button(
                    "sign-out",
                    "Sign out",
                    "Deletes the sign-in here and at Discord",
                    has_any,
                ),
            ],
            warning: if has_any {
                WARNING.into()
            } else {
                String::new()
            },
            ..Options::default()
        }
    }

    fn draw_all(&mut self) {
        let items: Vec<String> = self.items.keys().cloned().collect();
        for item in items {
            self.draw(&item);
        }
    }

    fn draw(&mut self, id: &str) {
        let Some(item) = self.items.get(id) else {
            return;
        };
        if item.place == Place::Dial || item.width == 0 || item.height == 0 {
            return;
        }
        let now = Instant::now();
        let chosen: Vec<String> = item
            .kind
            .chosen(&item.settings)
            .map(String::from)
            .into_iter()
            .collect();
        let channels = self.names.with(&self.channels, &chosen);
        let people = self.names.with(&self.people(), &chosen);
        let mut pen = Pen::at(item.place, item.width, item.height)
            .dressed(Dress::new(&item.settings, &item.look));
        pen.passed = now.saturating_duration_since(item.since);
        let state = (self.phase == Phase::Ready).then_some(&self.state);
        item.kind
            .draw(&mut pen, &item.settings, state, &channels, &people);
        let due = pen.next.map(|after| now + after);
        self.out.draw(id, pen.finish());
        if let Some(item) = self.items.get_mut(id) {
            item.due = due;
        }
    }
}

fn refusal(code: i64) -> String {
    format!("Discord refused this. Maybe another app controls it. ({code})")
}

impl Item {
    /// Nothing is on its way to Discord any more.
    fn settle(&mut self) {
        self.wanted = None;
        self.busy = false;
        self.next = None;
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
