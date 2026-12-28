// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What each action shows, and what it asks Discord for.

use serde_json::{Value, json};
use usrdeck_builtin::dress::{self, Level, Shows};
use usrdeck_builtin::fields;
use usrdeck_builtin::pen::{
    ACCENT, DANGER, FAINT, MUTED, Pen, Style, TEXT, YELLOW, area, measure, size,
};
use usrdeck_builtin::worker::{number, switch, text};
use usrdeck_builtin::{PRESSES, level_fields, stepped};
use usrdeck_core::action::{ActionInfo, Field, MenuHint, Place, Suggestion};

use crate::NAME;
use crate::call;
use crate::state::{Shared, State};

const HELP: &str = "discord/";
/// A press on a key, where this has no room, says more.
const TURN_ON: &str = "Turn on in the settings of Discord";
const NO_CALL: &str = "You are in no voice channel";
/// Discord allows this much for what one hears, and 100 % for the microphone.
const LOUDEST: f32 = 2.0;
const MISSING: &str = "Not connected";
const SWITCHED_OFF: &str = "Turn on \"Screen share and camera\" in the settings of the Discord \
                            plugin, then press Connect there again";

/// The command, the event and the scope of the screen share and the camera. Discord does not
/// document them, so each can be missing or change.
pub const SHARED: [(&str, &str, &str); 2] = [
    (
        "TOGGLE_SCREENSHARE",
        "SCREENSHARE_STATE_UPDATE",
        "rpc.screenshare.write",
    ),
    ("TOGGLE_VIDEO", "VIDEO_STATE_UPDATE", "rpc.video.write"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mute,
    Deafen,
    Mode,
    Input,
    Output,
    Join,
    Leave,
    Person,
    Call,
    Screen,
    Camera,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    Turn(i32),
    /// On the touch strip.
    Tap(u32, u32),
}

/// A request to Discord.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub command: &'static str,
    pub arguments: Value,
    /// A volume, of which only the newest matters while Discord is busy with another.
    pub level: Option<f32>,
}

fn order(command: &'static str, arguments: Value) -> Order {
    Order {
        command,
        arguments,
        level: None,
    }
}

fn voice(arguments: Value) -> Order {
    order("SET_VOICE_SETTINGS", arguments)
}

/// Ids and names for the choices.
pub type Choices = Vec<(String, String)>;

pub fn infos(channels: &Choices, people: &Choices) -> Vec<ActionInfo> {
    let action = |id: &str, name, icon, places: &[Place], note, settings: Vec<Field>| {
        let id = format!("{NAME}/{id}");
        let info = fields::action(&id, name, "Discord", icon, places, note, settings);
        ActionInfo {
            help: Some(format!("https://deck.usrutils.org/guide/{HELP}")),
            ..info
        }
    };
    let choose = |key, label, first: &str, known: &Choices| {
        let mut options = vec![(String::new(), first.to_string())];
        options.extend(known.iter().cloned());
        fields::choice(key, label, &options)
    };
    let looks = || vec![dress::label_field(), dress::long_field()];
    let level = || {
        let mut fields = level_fields(&PRESSES);
        fields.push(dress::warn_field());
        fields
    };
    let mut join = vec![
        choose("channel", "Channel", "Choose a channel", channels),
        fields::note(
            fields::switch("move", "Leave the other channel", false),
            "If you are in another voice channel already",
        ),
    ];
    join.extend(looks());
    let mut person = vec![fields::note(
        choose("person", "Person", "Choose a person", people),
        "The people in your voice channel are in the list",
    )];
    person.extend(level());
    let button = |id: &str, title: &str, icon: &str| Suggestion {
        action: format!("{NAME}/{id}"),
        settings: Value::Null,
        title: title.into(),
        icon: format!("ph-bold:{icon}"),
    };
    let mut call = action(
        "call",
        "Voice channel",
        "headset",
        &[Place::Strip],
        "Who is in the channel and who speaks. Tap the icons to mute or deafen yourself.",
        vec![
            fields::switch("people", "Show who is there", true),
            dress::long_field(),
        ],
    );
    call.width = 400;
    call.menu = Some(MenuHint {
        left: button("mute", "Mute", "microphone-slash"),
        right: button("leave", "Leave", "phone-disconnect"),
        is_on: false,
    });
    vec![
        call,
        action(
            "mute",
            "Mute",
            "microphone-slash",
            fields::ALL,
            "Turns your microphone in Discord off and on",
            looks(),
        ),
        action(
            "deafen",
            "Deafen",
            "speaker-slash",
            fields::ALL,
            "Turns the sound of the call off and on",
            looks(),
        ),
        action(
            "input",
            "Microphone volume",
            "microphone",
            fields::ALL,
            "Turn for the volume in Discord, press to mute",
            level_fields(&PRESSES),
        ),
        action(
            "output",
            "Call volume",
            "headphones",
            fields::ALL,
            "Turn for the volume in Discord, press to deafen",
            level(),
        ),
        action(
            "person",
            "Volume of a person",
            "user",
            fields::ALL,
            "How loud you hear somebody in your channel. Nobody else hears the change.",
            person,
        ),
        action(
            "mode",
            "Push to talk",
            "hand-tap",
            fields::ALL,
            "Changes between push to talk and voice activity. Set the key for it in Discord.",
            looks(),
        ),
        action(
            "join",
            "Join a channel",
            "phone-call",
            fields::ALL,
            "Goes into a voice channel",
            join,
        ),
        action(
            "leave",
            "Leave the channel",
            "phone-disconnect",
            fields::ALL,
            "Ends the call for you",
            looks(),
        ),
        action(
            "screen",
            "Share screen",
            "screencast",
            fields::ALL,
            "Starts and stops your screen share. Turn it on in the settings of the plugin first.",
            looks(),
        ),
        action(
            "camera",
            "Camera",
            "video-camera",
            fields::ALL,
            "Turns your camera off and on. Turn it on in the settings of the plugin first.",
            looks(),
        ),
    ]
}

/// The name of a chosen channel or person, or nothing.
fn label<'a>(choices: &'a Choices, id: &str) -> Option<&'a str> {
    let choice = choices.iter().find(|(known, _)| known == id);
    choice.map(|(_, name)| name.as_str())
}

impl Kind {
    pub fn from_id(action: &str) -> Option<Self> {
        Some(match action.strip_prefix(NAME)?.strip_prefix('/')? {
            "mute" => Self::Mute,
            "deafen" => Self::Deafen,
            "mode" => Self::Mode,
            "input" => Self::Input,
            "output" => Self::Output,
            "join" => Self::Join,
            "leave" => Self::Leave,
            "person" => Self::Person,
            "call" => Self::Call,
            "screen" => Self::Screen,
            "camera" => Self::Camera,
            _ => return None,
        })
    }

    /// The setting with the id that somebody chose.
    pub fn chosen(self, settings: &Value) -> Option<&str> {
        let key = match self {
            Self::Join => "channel",
            Self::Person => "person",
            _ => return None,
        };
        Some(text(settings, key, "")).filter(|id| !id.is_empty())
    }

    /// The place in `SHARED`.
    pub fn shared(self) -> Option<usize> {
        match self {
            Self::Screen => Some(0),
            Self::Camera => Some(1),
            _ => None,
        }
    }

    /// `wanted` is a volume that Discord has not confirmed yet. None: there is nothing to do.
    pub fn act(
        self,
        settings: &Value,
        press: Press,
        width: u32,
        state: &State,
        wanted: Option<f32>,
    ) -> Result<Option<Order>, String> {
        if let Some(place) = self.shared() {
            if matches!(press, Press::Turn(_)) {
                return Ok(None);
            }
            if !state.shared[place].is_allowed {
                return Err(SWITCHED_OFF.into());
            }
            if state.channel.is_none() {
                return Err(NO_CALL.into());
            }
            // Discord turns it around itself, so this also works while the state is unknown.
            return Ok(Some(order(SHARED[place].0, json!({}))));
        }
        let now = state.voice.as_ref();
        let now = now.ok_or("Discord has not told its settings yet")?;
        let mute = || voice(now.microphone(now.is_silent()));
        let deafen = || voice(json!({"deaf": !now.deaf}));
        // How many steps up or down, or None for the main thing that a press does.
        let steps = match (press, text(settings, "press", "mute")) {
            (Press::Turn(steps), _) => Some(steps),
            (_, "up") => Some(1),
            (_, "down") => Some(-1),
            _ => None,
        };
        let step = number(settings, "step", 5.0).clamp(1.0, 25.0) as f32 / 100.0;
        let to = |real: f32, steps, most| stepped(wanted.unwrap_or(real), steps, step, most);
        let percent = |level: f32| (level * 100.0).round();
        let is_turn = matches!(press, Press::Turn(_));
        let output = |steps| {
            let level = to(now.output, steps, LOUDEST).min(LOUDEST);
            Order {
                level: Some(level),
                ..voice(json!({"output": {"volume": percent(level)}}))
            }
        };
        let order = match (self, steps) {
            (Self::Mute | Self::Deafen | Self::Mode | Self::Join | Self::Leave, _) if is_turn => {
                return Ok(None);
            }
            (Self::Mute, _) => mute(),
            (Self::Deafen, _) => deafen(),
            (Self::Mode, _) => {
                let mode = if now.push_to_talk {
                    "VOICE_ACTIVITY"
                } else {
                    "PUSH_TO_TALK"
                };
                voice(json!({"mode": {"type": mode}}))
            }
            (Self::Input, None) => mute(),
            (Self::Input, Some(steps)) => {
                let level = to(now.input, steps, 1.0).min(1.0);
                Order {
                    level: Some(level),
                    ..voice(json!({"input": {"volume": percent(level)}}))
                }
            }
            (Self::Output, None) => deafen(),
            (Self::Output, Some(steps)) => output(steps),
            (Self::Join, _) => {
                let id = self.chosen(settings).ok_or("Choose a channel first")?;
                if state
                    .channel
                    .as_ref()
                    .is_some_and(|channel| channel.id == id)
                {
                    return Ok(None);
                }
                // Discord wants the user to allow it before somebody is moved.
                let mut arguments = json!({"channel_id": id, "timeout": 10});
                if switch(settings, "move", false) {
                    arguments["force"] = json!(true);
                }
                order("SELECT_VOICE_CHANNEL", arguments)
            }
            (Self::Leave, _) => {
                if state.channel.is_none() {
                    return Err(NO_CALL.into());
                }
                order("SELECT_VOICE_CHANNEL", json!({"channel_id": null}))
            }
            (Self::Person, steps) => {
                let id = self.chosen(settings).ok_or("Choose a person first")?;
                let person = state
                    .channel
                    .as_ref()
                    .and_then(|channel| channel.person(id));
                let person = person.ok_or("This person is not in your channel")?;
                match steps {
                    None => order(
                        "SET_USER_VOICE_SETTINGS",
                        json!({"user_id": id, "mute": !person.silenced}),
                    ),
                    Some(steps) => {
                        let level = to(person.volume, steps, LOUDEST).min(LOUDEST);
                        let arguments = json!({"user_id": id, "volume": percent(level) as u32});
                        Order {
                            level: Some(level),
                            ..order("SET_USER_VOICE_SETTINGS", arguments)
                        }
                    }
                }
            }
            (Self::Call, _) => match press {
                Press::Turn(steps) => output(steps),
                Press::Down => mute(),
                Press::Tap(x, y) => match call::button(width, x, y) {
                    Some(call::Button::Mute) => mute(),
                    Some(call::Button::Deafen) => deafen(),
                    None => return Ok(None),
                },
            },
            (Self::Screen | Self::Camera, _) => return Ok(None),
        };
        Ok(Some(order))
    }

    /// `state` is None without a connection.
    pub fn draw(
        self,
        pen: &mut Pen,
        settings: &Value,
        state: Option<&State>,
        channels: &Choices,
        people: &Choices,
    ) {
        let chosen = self.chosen(settings);
        let (icon, name) = match self {
            Self::Mute => ("microphone", "Microphone"),
            Self::Deafen => ("headphones", "Call"),
            Self::Mode => ("hand-tap", "Push to talk"),
            Self::Input => ("microphone", "Microphone"),
            Self::Output => ("headphones", "Call"),
            Self::Leave => ("phone-disconnect", "Leave"),
            Self::Join => {
                let name = chosen.and_then(|id| label(channels, id));
                // Without the server in front of it.
                let name = name.map(|name| name.rsplit(": ").next().unwrap_or(name));
                ("phone-call", name.unwrap_or("Join a channel"))
            }
            Self::Person => {
                let name = chosen.and_then(|id| label(people, id));
                ("user", name.unwrap_or("Person"))
            }
            Self::Call => ("headset", "Discord"),
            Self::Screen => ("screencast", "Screen share"),
            Self::Camera => ("video-camera", "Camera"),
        };
        if let Some((place, state)) = self.shared().zip(state) {
            let is_in_call = state.channel.is_some();
            let (color, below, tone) = shared(&state.shared[place], is_in_call);
            let is_long = below == TURN_ON && pen.width < 150.0;
            let below = if is_long { "Not turned on" } else { below };
            pen.state(icon, color, name, below, tone);
            return;
        }
        let connected = state.and_then(|state| Some((state, state.voice.as_ref()?)));
        let Some((state, now)) = connected else {
            pen.state(icon, FAINT, name, MISSING, YELLOW);
            return;
        };
        match self {
            Self::Mute if now.is_silent() => {
                pen.state("microphone-slash", DANGER, name, "Muted", DANGER);
            }
            Self::Mute => pen.state(icon, TEXT, name, "On", MUTED),
            Self::Deafen if now.deaf => {
                pen.state("speaker-slash", DANGER, name, "Deafened", DANGER);
            }
            Self::Deafen => pen.state(icon, TEXT, name, "On", MUTED),
            Self::Mode => {
                let (icon, name) = if now.push_to_talk {
                    ("hand-tap", "Push to talk")
                } else {
                    ("waveform", "Voice activity")
                };
                pen.state(icon, TEXT, name, "", MUTED);
            }
            Self::Leave => {
                let channel = state.channel.as_ref();
                let color = if channel.is_some() { DANGER } else { FAINT };
                let below = channel.map_or("No call", |channel| &channel.name);
                pen.state(icon, color, name, below, MUTED);
            }
            Self::Join => {
                let here = state.channel.as_ref().map(|channel| channel.id.as_str());
                let is_here = here.is_some() && here == chosen;
                let below = if is_here { "You are here" } else { "Join" };
                pen.state(icon, TEXT, name, below, MUTED);
            }
            Self::Input => {
                let is_off = now.is_silent();
                let icon = if is_off { "microphone-slash" } else { icon };
                pen.volume(icon, name, now.input, 1.0, is_off);
            }
            Self::Output => {
                let icon = if now.deaf { "speaker-slash" } else { icon };
                pen.volume(icon, name, now.output, LOUDEST, now.deaf);
            }
            Self::Person => {
                let channel = state.channel.as_ref();
                match channel.zip(chosen).and_then(|(all, id)| all.person(id)) {
                    Some(one) => {
                        let icon = if one.silenced { "speaker-slash" } else { icon };
                        pen.volume(icon, &one.name, one.volume, LOUDEST, one.silenced);
                    }
                    None => pen.state(icon, FAINT, name, "Not in your channel", MUTED),
                }
            }
            Self::Call => call::draw(pen, switch(settings, "people", true), state, now),
            Self::Screen | Self::Camera => {}
        }
    }
}

/// The color of the icon, a word for how it is, and the color of the word.
fn shared(shared: &Shared, is_in_call: bool) -> (&'static str, &'static str, &'static str) {
    match shared.active {
        _ if !shared.is_allowed => (FAINT, TURN_ON, YELLOW),
        Some(true) => (ACCENT, "On", ACCENT),
        _ if !is_in_call => (FAINT, "No call", MUTED),
        Some(false) => (TEXT, "Off", MUTED),
        None => (TEXT, "State unknown", MUTED),
    }
}

/// A little smaller when a name nearly fits. Longer ones are shortened as the user wants it.
fn fitting(name: &str, letters: f32, room: f32) -> Style<'static> {
    let part = (0.98 * room / measure(name, letters, true).max(1.0)).min(1.0);
    size(if part < 0.8 { letters } else { letters * part }).bold()
}

trait Draws {
    fn state(&mut self, icon: &str, color: &str, name: &str, below: &str, tone: &str);
    fn volume(&mut self, icon: &str, name: &str, volume: f32, most: f32, off: bool);
}

impl Draws for Pen {
    /// An icon, a name and a word for how it is.
    fn state(&mut self, icon: &str, color: &str, name: &str, below: &str, tone: &str) {
        let shows = self.dress.shows;
        let has_icon = shows != Shows::Text;
        // The state is always there in words, also when the name is not.
        let has_name = shows != Shows::Icon;
        let lines = u8::from(has_name) + u8::from(!below.is_empty());
        let middle = self.height / 2.0;
        if self.height < 110.0 && self.width >= 150.0 {
            let mut x = 12.0;
            if has_icon {
                self.symbol(area(x, middle - 20.0, 40.0, 40.0), icon, color);
                x += 52.0;
            }
            let room = self.width - x - 8.0;
            let mut y = middle - f32::from(lines) * 12.0;
            if has_name {
                self.name(area(x, y, room, 24.0), name, fitting(name, 17.0, room));
                y += 24.0;
            }
            self.small_text(area(x, y, room, 24.0), below, size(15.0).color(tone));
            return;
        }
        let room = self.width - 8.0;
        let side = if has_icon { 42.0 } else { 0.0 };
        let mut y = middle - (side + f32::from(lines) * 21.0) / 2.0;
        if has_icon {
            self.symbol(area((self.width - side) / 2.0, y, side, side), icon, color);
            y += side + 2.0;
        }
        if has_name {
            self.name(
                area(4.0, y, room, 20.0),
                name,
                fitting(name, 14.0, room).center(),
            );
            y += 20.0;
        }
        let style = size(13.0).color(tone).center();
        self.small_text(area(4.0, y, room, 20.0), below, style);
    }

    fn volume(&mut self, icon: &str, name: &str, volume: f32, most: f32, off: bool) {
        self.level(&Level {
            icon,
            name,
            value: &format!("{:.0}%", volume * 100.0),
            part: volume,
            off,
            volume: Some((volume, most)),
            ..Level::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{channel, person, voice};
    use crate::state::{Channel, Voice};

    fn state(mute: bool, deaf: bool) -> State {
        State {
            voice: Voice::read(&voice(mute, deaf)),
            channel: Channel::read(&channel()).map(|mut channel| {
                for (id, name) in [
                    ("3", "Somebody with a long name"),
                    ("4", "Ben"),
                    ("5", "Ola"),
                ] {
                    channel.hear("VOICE_STATE_CREATE", &person(id, name, false));
                }
                channel.hear("SPEAKING_START", &json!({"user_id": "4"}));
                channel
            }),
            own: "1".into(),
            shared: [Some(mute), None].map(|active| Shared {
                is_allowed: true,
                active,
            }),
        }
    }

    fn act(kind: Kind, settings: Value, press: Press, state: &State) -> Option<(&str, Value)> {
        let order = kind.act(&settings, press, 400, state, None).unwrap()?;
        Some((order.command, order.arguments))
    }

    #[test]
    fn a_press_turns_the_true_state_around() {
        let set = "SET_VOICE_SETTINGS";
        for is_on in [false, true] {
            let state = state(is_on, false);
            let press = |kind| act(kind, Value::Null, Press::Down, &state);
            let mute = Some((set, json!({"mute": !is_on})));
            let deafen = Some((set, json!({"deaf": true})));
            assert_eq!(press(Kind::Mute), mute);
            assert_eq!(press(Kind::Input), mute);
            assert_eq!(press(Kind::Call), mute);
            assert_eq!(press(Kind::Deafen), deafen);
            assert_eq!(press(Kind::Output), deafen);
        }
        // The microphone is off as well then, whatever its own switch says.
        for mute in [false, true] {
            let state = state(mute, true);
            let press = |kind| act(kind, Value::Null, Press::Down, &state);
            let both = Some((set, json!({"mute": false, "deaf": false})));
            assert_eq!(press(Kind::Mute), both);
            assert_eq!(press(Kind::Input), both);
            assert_eq!(press(Kind::Call), both);
            // Only the sound comes back, and the microphone is as it was before.
            let sound = Some((set, json!({"deaf": false})));
            assert_eq!(press(Kind::Deafen), sound);
            assert_eq!(press(Kind::Output), sound);
        }
        let nothing = State::default();
        let blind = Kind::Mute.act(&Value::Null, Press::Down, 0, &nothing, None);
        assert!(blind.is_err());
    }

    #[test]
    fn volumes_stay_in_their_limits() {
        let state = state(false, false);
        let turn = |kind, settings, steps| act(kind, settings, Press::Turn(steps), &state).unwrap();
        let (_, more) = turn(Kind::Input, Value::Null, 40);
        assert_eq!(more, json!({"input": {"volume": 100.0}}));
        let (_, more) = turn(Kind::Output, Value::Null, 1);
        assert_eq!(more, json!({"output": {"volume": 95.0}}));
        let (_, most) = turn(Kind::Output, Value::Null, 99);
        assert_eq!(most, json!({"output": {"volume": 200.0}}));
        let (command, less) = turn(Kind::Person, json!({"person": "2"}), -99);
        assert_eq!(command, "SET_USER_VOICE_SETTINGS");
        assert_eq!(less, json!({"user_id": "2", "volume": 0}));
        let mute = act(Kind::Person, json!({"person": "2"}), Press::Down, &state);
        assert_eq!(mute.unwrap().1, json!({"user_id": "2", "mute": true}));
        assert_eq!(act(Kind::Mute, Value::Null, Press::Turn(1), &state), None);
    }

    #[test]
    fn nobody_is_moved_without_a_setting() {
        let state = state(false, false);
        let join = |settings| act(Kind::Join, settings, Press::Down, &state);
        let (_, asked) = join(json!({"channel": "71"})).unwrap();
        assert_eq!(asked, json!({"channel_id": "71", "timeout": 10}));
        let (_, asked) = join(json!({"channel": "71", "move": true})).unwrap();
        assert_eq!(asked["force"], true);
        assert_eq!(join(json!({"channel": "70"})), None);
        let (_, left) = act(Kind::Leave, Value::Null, Press::Down, &state).unwrap();
        assert_eq!(left, json!({"channel_id": null}));
    }

    #[test]
    fn the_screen_share_is_never_a_guess() {
        let of = |is_allowed, active| Shared { is_allowed, active };
        let word = |one: Shared, is_in_call| shared(&one, is_in_call).1;
        assert_eq!(word(of(true, Some(true)), true), "On");
        assert_eq!(word(of(true, Some(false)), true), "Off");
        assert_eq!(word(of(true, None), true), "State unknown");
        assert_eq!(word(of(true, None), false), "No call");
        assert!(word(of(false, None), true).starts_with("Turn on"));

        let mut state = state(false, false);
        let press =
            |state: &State, kind: Kind, press| kind.act(&Value::Null, press, 0, state, None);
        for (kind, command) in [
            (Kind::Screen, "TOGGLE_SCREENSHARE"),
            (Kind::Camera, "TOGGLE_VIDEO"),
        ] {
            let sent = press(&state, kind, Press::Tap(1, 1)).unwrap().unwrap();
            assert_eq!((sent.command, sent.arguments), (command, json!({})));
            assert_eq!(press(&state, kind, Press::Turn(1)), Ok(None));
        }
        state.channel = None;
        assert_eq!(
            press(&state, Kind::Screen, Press::Down),
            Err(NO_CALL.into())
        );
        state.shared = Default::default();
        let off = press(&state, Kind::Camera, Press::Down);
        assert_eq!(off, Err(SWITCHED_OFF.into()));
    }

    /// For looking at the pictures: with `USRDECK_PREVIEW` set to a folder they are saved there.
    fn save(drawing: &usrdeck_core::draw::Drawing, name: &str, width: u32, height: u32) {
        let Some(folder) = std::env::var_os("USRDECK_PREVIEW") else {
            return;
        };
        let mut drawing = drawing.clone();
        drawing.set_accent("#3fd15f");
        let picture = usrdeck_render::Renderer::new().draw(&drawing, width, height);
        let file = format!("{name}-{width}x{height}.png");
        picture
            .save(std::path::Path::new(&folder).join(file))
            .unwrap();
    }

    #[test]
    fn everything_fits_and_says_when_it_is_not_connected() {
        use usrdeck_core::draw::Shape;
        let known: Choices = vec![
            ("71".into(), "Home: Kitchen".into()),
            ("2".into(), "Mia".into()),
        ];
        let settings = json!({"channel": "71", "person": "2"});
        let mut count = 0;
        for info in infos(&known, &known) {
            let kind = Kind::from_id(&info.id).unwrap();
            for (width, height) in [(120, 120), (100, 100), (200, 100), (400, 100), (800, 100)] {
                let mut without = state(false, false);
                without.shared = Default::default();
                let known_states = [Some(state(false, false)), Some(state(true, true))];
                for state in [None, Some(without)].into_iter().chain(known_states) {
                    let mut pen = Pen::new(width, height);
                    kind.draw(&mut pen, &settings, state.as_ref(), &known, &known);
                    let drawing = pen.finish();
                    save(&drawing, &format!("{kind:?}-{}", count % 4), width, height);
                    count += 1;
                    let mut says = false;
                    for shape in &drawing.shapes {
                        let (Shape::Box { area, .. }
                        | Shape::Text { area, .. }
                        | Shape::Icon { area, .. }
                        | Shape::Bar { area, .. }) = shape
                        else {
                            panic!("{shape:?}");
                        };
                        assert!(
                            area.x >= 0.0
                                && area.y >= 0.0
                                && area.x + area.width <= width as f32 + 0.1
                                && area.y + area.height <= height as f32 + 0.1,
                            "{} {width} {shape:?}",
                            info.id
                        );
                        if let Shape::Icon { name, .. } = shape {
                            assert!(usrdeck_render::icon_svg(name).is_some(), "{name}");
                        }
                        let yellow = |color: &str| color == YELLOW;
                        says |= matches!(shape, Shape::Text { color, .. } if yellow(color));
                    }
                    let place = kind.shared();
                    let is_off = |state: &State| place.is_some_and(|p| !state.shared[p].is_allowed);
                    let expected = state.as_ref().is_none_or(is_off);
                    assert_eq!(says, expected, "{} {width}", info.id);
                }
            }
        }
    }
}
