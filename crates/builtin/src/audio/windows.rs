// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The volume mixer of Windows. It tells about changes, so nothing is asked in between. No device
//! is opened for this.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionDisconnectReason, AudioSessionState,
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents,
    IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, implement};

use super::{AGAIN, Device, Kind, Sound, Volumed};
use crate::system::{Com, app_id, app_title, file_of};
use crate::worker::{Number, spawn};

/// Windows has no way to make it louder than that.
pub const MOST: u32 = 100;
/// One change often comes as several.
const SETTLE: Duration = Duration::from_millis(15);
pub const AWAY: &str = "The sound service of Windows is not running";
/// The same as a reason in a sentence.
pub const NONE: &str = "the sound service of Windows is not running";
const NOBODY: *const GUID = std::ptr::null();

/// A device, or one sound of an app.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub volume: f32,
    /// The rest is only known for apps. The name of the program, in small letters without `.exe`.
    pub program: String,
    /// Several programs of one app can have names of their own.
    pub name: String,
    /// The same with its folder and `.exe`.
    pub file: String,
    /// The id of an app from the store, in small letters.
    pub app: Option<String>,
    pub process: u32,
    pub is_active: bool,
}

pub fn loudest(parts: &[Part]) -> f32 {
    parts.iter().map(|part| part.volume).fold(0.0, f32::max)
}

/// A device at 100 %.
#[cfg(test)]
pub fn full(number: u32) -> Part {
    Part {
        id: number.to_string(),
        volume: 1.0,
        program: String::new(),
        name: String::new(),
        file: String::new(),
        app: None,
        process: 0,
        is_active: false,
    }
}

/// How loud a part has to be, so that the loudest gets `to` and the others stay in relation.
fn scaled(volume: f32, loudest: f32, to: f32) -> f32 {
    let part = if loudest > 0.0 { volume / loudest } else { 1.0 };
    (part * to).clamp(0.0, 1.0)
}

enum Message {
    /// Devices or apps came or went away.
    List,
    /// Volumes changed.
    Values,
    Volume(Kind, Vec<(String, f32)>),
    Mute(Kind, Vec<String>, bool),
    End,
}

/// The connection. It ends when this is dropped.
pub struct Link {
    /// Every report comes with it.
    pub number: Number,
    messages: Sender<Message>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}

impl Link {
    /// Without the sound of Windows.
    #[cfg(test)]
    pub fn fake() -> Self {
        Self {
            number: Number::next(),
            messages: channel().0,
        }
    }

    fn send(&self, message: Message) -> std::result::Result<(), String> {
        self.messages.send(message).map_err(|_| AWAY.into())
    }

    pub fn set_volume(&self, target: &Volumed, to: f32) -> std::result::Result<(), String> {
        let loudest = loudest(&target.parts);
        let parts = target.parts.iter();
        let parts = parts.map(|part| (part.id.clone(), scaled(part.volume, loudest, to)));
        self.send(Message::Volume(target.kind, parts.collect()))
    }

    pub fn set_mute(&self, target: &Volumed, mute: bool) -> std::result::Result<(), String> {
        let parts = target.parts.iter().map(|part| part.id.clone());
        self.send(Message::Mute(target.kind, parts.collect(), mute))
    }
}

/// `report` gets None while there is no sound service, and returns false when nobody listens.
pub fn connect(report: impl Fn(Number, Option<Sound>) -> bool + Send + 'static) -> Link {
    let (messages, inbox) = channel();
    let link = Link {
        number: Number::next(),
        messages: messages.clone(),
    };
    let number = link.number;
    spawn("sound", move || {
        let _com = Com::new();
        let report = move |sound| report(number, sound);
        loop {
            // The end of the service is no news, the next one comes soon.
            if let Ok(()) = listen(&messages, &inbox, &report) {
                return;
            }
            if !report(None) || rest(&inbox) {
                return;
            }
        }
    });
    link
}

/// True when it is the end.
fn rest(inbox: &Receiver<Message>) -> bool {
    let until = std::time::Instant::now() + AGAIN;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match inbox.recv_timeout(left) {
            Ok(Message::End) => return true,
            Ok(_) => {}
            Err(error) => return error == std::sync::mpsc::RecvTimeoutError::Disconnected,
        }
    }
}

/// Windows calls these on its own threads, and they must not wait there. So they only tell that
/// something changed.
#[implement(
    IMMNotificationClient,
    IAudioEndpointVolumeCallback,
    IAudioSessionNotification,
    IAudioSessionEvents
)]
struct Ear {
    messages: Sender<Message>,
}

impl Ear_Impl {
    fn list(&self) -> Result<()> {
        let _ = self.messages.send(Message::List);
        Ok(())
    }

    fn values(&self) -> Result<()> {
        let _ = self.messages.send(Message::Values);
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Ear_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.list()
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.list()
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.list()
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eConsole {
            self.list()?;
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        // Others change all the time.
        if *key == PKEY_Device_FriendlyName {
            self.list()?;
        }
        Ok(())
    }
}

impl IAudioEndpointVolumeCallback_Impl for Ear_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.values()
    }
}

impl IAudioSessionNotification_Impl for Ear_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.list()
    }
}

impl IAudioSessionEvents_Impl for Ear_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        self.values()
    }

    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, state: AudioSessionState) -> Result<()> {
        match state == AudioSessionStateExpired {
            true => self.list(),
            false => self.values(),
        }
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.list()
    }
}

/// Everything that tells about its changes, until it is dropped.
struct Mixer {
    all: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    devices: Vec<Endpoint>,
    apps: Vec<App>,
}

struct Endpoint {
    kind: Kind,
    id: String,
    name: String,
    is_default: bool,
    volume: IAudioEndpointVolume,
    ear: IAudioEndpointVolumeCallback,
    /// Only for outputs.
    apps: Option<(IAudioSessionManager2, IAudioSessionNotification)>,
}

struct App {
    id: String,
    file: String,
    app: Option<String>,
    name: String,
    /// Of an app from the store.
    title: Option<String>,
    program: String,
    process: u32,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    ear: IAudioSessionEvents,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: both were registered in `new`.
        unsafe {
            let _ = self.volume.UnregisterControlChangeNotify(&self.ear);
            if let Some((manager, ear)) = &self.apps {
                let _ = manager.UnregisterSessionNotification(ear);
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // SAFETY: it was registered in `new`.
        let _ = unsafe { self.control.UnregisterAudioSessionNotification(&self.ear) };
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        // SAFETY: it was registered in `new`.
        let _ = unsafe {
            self.all
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

impl Endpoint {
    fn new(device: &IMMDevice, kind: Kind, default: &str, news: &Sender<Message>) -> Result<Self> {
        let ear = || Ear {
            messages: news.clone(),
        };
        // SAFETY: only calls to objects that this has.
        unsafe {
            let id = owned(device.GetId()?);
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = ear().into();
            volume.RegisterControlChangeNotify(&callback)?;
            let mut new = Self {
                kind,
                name: name_of(device).unwrap_or_else(|_| id.clone()),
                is_default: id == default,
                id,
                volume,
                ear: callback,
                apps: None,
            };
            if kind == Kind::Output {
                let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
                let created: IAudioSessionNotification = ear().into();
                manager.RegisterSessionNotification(&created)?;
                new.apps = Some((manager, created));
            }
            Ok(new)
        }
    }

    fn read(&self) -> Result<Device> {
        // SAFETY: only questions.
        let (volume, muted) = unsafe {
            let volume = self.volume.GetMasterVolumeLevelScalar()?;
            (volume, self.volume.GetMute()?.as_bool())
        };
        let start = match self.kind {
            Kind::Input => "input",
            _ => "output",
        };
        let part = Part {
            id: self.id.clone(),
            volume,
            program: String::new(),
            name: String::new(),
            file: String::new(),
            app: None,
            process: 0,
            is_active: false,
        };
        Ok(Device {
            id: format!("{start}:{}", self.id),
            is_default: self.is_default,
            what: Volumed {
                kind: self.kind,
                name: self.name.clone(),
                title: None,
                parts: vec![part],
                muted,
            },
        })
    }
}

impl App {
    /// None for those that are over, and for this program, which plays alarms and listens for the
    /// visualizer.
    fn new(control: &IAudioSessionControl, news: &Sender<Message>) -> Option<Self> {
        // SAFETY: only calls to objects that this has.
        unsafe {
            let control: IAudioSessionControl2 = control.cast().ok()?;
            if control.GetState().ok()? == AudioSessionStateExpired {
                return None;
            }
            let process = control.GetProcessId().unwrap_or_default();
            if process == std::process::id() {
                return None;
            }
            let is_system = control.IsSystemSoundsSession() == S_OK;
            let (file, app) = match is_system {
                true => (String::new(), None),
                false => (file_of(process)?, app_id(process)),
            };
            let (program, name) = match is_system {
                true => (String::new(), "System sounds".into()),
                false => names(&file),
            };
            let title = app.as_deref().and_then(app_title);
            let ear: IAudioSessionEvents = Ear {
                messages: news.clone(),
            }
            .into();
            let id = owned(control.GetSessionInstanceIdentifier().ok()?);
            let volume = control.cast().ok()?;
            control.RegisterAudioSessionNotification(&ear).ok()?;
            Some(Self {
                id,
                file: file.to_lowercase(),
                app: app.map(|app| app.to_lowercase()),
                name,
                title,
                program,
                process,
                control,
                volume,
                ear,
            })
        }
    }

    fn read(&self) -> Result<Volumed> {
        // SAFETY: only questions.
        unsafe {
            let part = Part {
                id: self.id.clone(),
                volume: self.volume.GetMasterVolume()?,
                program: self.program.clone(),
                name: self.name.clone(),
                file: self.file.clone(),
                app: self.app.clone(),
                process: self.process,
                is_active: self.control.GetState()? == AudioSessionStateActive,
            };
            Ok(Volumed {
                kind: Kind::App,
                name: self.name.clone(),
                title: self.title.clone(),
                parts: vec![part],
                muted: self.volume.GetMute()?.as_bool(),
            })
        }
    }
}

impl Volumed {
    /// Whether a program of it is called like this. Settings can have the name of any of them.
    pub fn is(&self, name: &str) -> bool {
        self.name == name || self.parts.iter().any(|part| part.name == name)
    }

    /// Several programs of one app from the store, or several sounds of one program.
    fn is_same_app(&self, other: &Self) -> bool {
        let apps = |all: &Self| all.parts.first().and_then(|part| part.app.clone());
        self.name == other.name || apps(self).is_some_and(|app| apps(other) == Some(app))
    }
}

/// Several sounds of an app are one. Those that play come first, for the setting "the app that
/// plays".
fn together(mut all: Vec<Volumed>) -> Vec<Volumed> {
    all.sort_by_key(|app| !app.parts.iter().any(|part| part.is_active));
    let mut apps: Vec<Volumed> = Vec::new();
    for one in all {
        if let Some(app) = apps.iter_mut().find(|app| app.is_same_app(&one)) {
            app.parts.extend(one.parts);
            app.muted &= one.muted;
        } else {
            apps.push(one);
        }
    }
    apps
}

impl Mixer {
    fn new(news: &Sender<Message>) -> Result<Self> {
        // SAFETY: only calls to objects that this has.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = Ear {
                messages: news.clone(),
            }
            .into();
            all.RegisterEndpointNotificationCallback(&client)?;
            let mut mixer = Self {
                all,
                client,
                devices: Vec::new(),
                apps: Vec::new(),
            };
            mixer.list(news)?;
            Ok(mixer)
        }
    }

    fn list(&mut self, news: &Sender<Message>) -> Result<()> {
        self.apps.clear();
        self.devices.clear();
        for (flow, kind) in [(eRender, Kind::Output), (eCapture, Kind::Input)] {
            // SAFETY: only questions.
            unsafe {
                let default = self.all.GetDefaultAudioEndpoint(flow, eConsole);
                let default = default
                    .and_then(|device| device.GetId())
                    .map(|id| owned(id));
                let default = default.unwrap_or_default();
                let list = self.all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
                for number in 0..list.GetCount()? {
                    // One that just went away. There is news about it already.
                    let device = list.Item(number);
                    let device = device.and_then(|one| Endpoint::new(&one, kind, &default, news));
                    self.devices.extend(device);
                }
            }
        }
        let managers = self
            .devices
            .iter()
            .filter_map(|device| device.apps.as_ref());
        for (manager, _) in managers {
            // SAFETY: only questions. New ones are only told after this list was asked for.
            unsafe {
                let Ok(list) = manager.GetSessionEnumerator() else {
                    continue;
                };
                for number in 0..list.GetCount().unwrap_or_default() {
                    let session = list.GetSession(number).ok();
                    self.apps
                        .extend(session.and_then(|session| App::new(&session, news)));
                }
            }
        }
        Ok(())
    }

    fn read(&self) -> Sound {
        let all: Vec<Device> = self
            .devices
            .iter()
            .filter_map(|one| one.read().ok())
            .collect();
        let (outputs, inputs): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|one| one.what.kind == Kind::Output);
        let default = |devices: &[Device]| {
            let found = devices.iter().find(|device| device.is_default);
            found.map(|device| device.what.clone())
        };
        Sound {
            output: default(&outputs),
            input: default(&inputs),
            apps: together(self.apps.iter().filter_map(|app| app.read().ok()).collect()),
            outputs,
            inputs,
        }
    }

    /// One that went away meanwhile takes nothing, and nothing is wrong then.
    fn set(&self, kind: Kind, id: &str, to: Option<f32>, mute: Option<bool>) {
        // SAFETY: only calls to objects that this has.
        unsafe {
            if kind == Kind::App {
                for app in self.apps.iter().filter(|app| app.id == id) {
                    let _ = to.map(|to| app.volume.SetMasterVolume(to, NOBODY));
                    let _ = mute.map(|mute| app.volume.SetMute(mute, NOBODY));
                }
                return;
            }
            for device in self.devices.iter().filter(|device| device.id == id) {
                let _ = to.map(|to| device.volume.SetMasterVolumeLevelScalar(to, NOBODY));
                let _ = mute.map(|mute| device.volume.SetMute(mute, NOBODY));
            }
        }
    }
}

/// Ok when nobody listens any more.
fn listen(
    messages: &Sender<Message>,
    inbox: &Receiver<Message>,
    report: &impl Fn(Option<Sound>) -> bool,
) -> Result<()> {
    let mut mixer = Mixer::new(messages)?;
    let mut last = None;
    loop {
        let sound = mixer.read();
        if last.as_ref() != Some(&sound) {
            if !report(Some(sound.clone())) {
                return Ok(());
            }
            last = Some(sound);
        }
        let Ok(mut message) = inbox.recv() else {
            return Ok(());
        };
        let mut is_new = false;
        loop {
            match message {
                Message::End => return Ok(()),
                Message::List => is_new = true,
                Message::Values => {}
                Message::Volume(kind, parts) => {
                    for (id, to) in parts {
                        mixer.set(kind, &id, Some(to), None);
                    }
                }
                Message::Mute(kind, parts, mute) => {
                    for id in parts {
                        mixer.set(kind, &id, None, Some(mute));
                    }
                }
            }
            match inbox.recv_timeout(SETTLE) {
                Ok(next) => message = next,
                Err(_) => break,
            }
        }
        if is_new {
            mixer.list(messages)?;
        }
    }
}

/// For the key of a keyboard that Windows does not have.
pub fn toggle_microphone() -> std::result::Result<(), String> {
    let _com = Com::new();
    let toggle = || -> Result<()> {
        // SAFETY: only calls to objects that this has.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = all.GetDefaultAudioEndpoint(eCapture, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            volume.SetMute(!volume.GetMute()?.as_bool(), NOBODY)
        }
    };
    toggle().map_err(|error| format!("There is no microphone to mute: {}", error.message()))
}

/// Takes a text that Windows made, and gives its memory back.
///
/// # Safety
/// The text has to be from `CoTaskMemAlloc` and nobody else may use it.
unsafe fn owned(text: PWSTR) -> String {
    // SAFETY: the caller made sure of it.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

fn name_of(device: &IMMDevice) -> Result<String> {
    // SAFETY: only questions.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;
        Ok(owned(PropVariantToStringAlloc(&value)?).trim().into())
    }
}

/// Of the program in small letters without `.exe`, and the one for people.
fn names(path: &str) -> (String, String) {
    let file = path.rsplit('\\').next().unwrap_or(path);
    let program = file.rsplit_once('.').map_or(file, |(name, _)| name);
    let name = description(path).unwrap_or_else(|| program.into());
    (program.to_lowercase(), name)
}

/// The name that the maker of a program has written into it.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: all places are as large as told, and the text is copied while `data` is there.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let read = |name: &str| {
            let mut place = std::ptr::null_mut();
            let mut length = 0;
            let name = HSTRING::from(name);
            let found = VerQueryValueW(data.as_ptr().cast(), &name, &mut place, &mut length);
            (found.as_bool() && length > 0 && !place.is_null()).then_some((place, length as usize))
        };
        let (place, length) = read(r"\VarFileInfo\Translation")?;
        if length < 4 {
            return None;
        }
        let [language, page] = place.cast::<[u16; 2]>().read_unaligned();
        let key = format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription");
        let (place, length) = read(&key)?;
        let text = (0..length).map(|at| place.cast::<u16>().add(at).read_unaligned());
        let text: Vec<u16> = text.take_while(|unit| *unit != 0).collect();
        let text = String::from_utf16_lossy(&text).trim().to_string();
        Some(text).filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_balance_stays() {
        assert_eq!(scaled(0.25, 0.5, 1.0), 0.5);
        assert_eq!(scaled(0.0, 0.0, 0.5), 0.5);
        assert_eq!(scaled(0.5, 0.5, 1.5), 1.0);
    }

    #[test]
    fn sounds_become_apps() {
        let app = |name: &str, is_active, muted| Volumed {
            kind: Kind::App,
            name: name.into(),
            title: None,
            parts: vec![Part {
                is_active,
                ..full(1)
            }],
            muted,
        };
        let apps = together(vec![
            app("Paused", false, false),
            app("Browser", true, true),
            app("Browser", false, false),
        ]);
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Browser", "Paused"]);
        assert!(apps[0].parts.len() == 2 && !apps[0].muted);

        let store = |name: &str, id: &str| {
            let mut one = app(name, false, false);
            one.parts[0].name = name.into();
            one.parts[0].app = Some(id.into());
            one
        };
        let apps = together(vec![
            store("Player", "a!app"),
            store("Player helper", "a!app"),
            store("Other", "b!app"),
        ]);
        assert_eq!(apps.len(), 2);
        assert!(apps[0].is("Player") && apps[0].is("Player helper") && !apps[0].is("Other"));
    }

    #[test]
    fn programs_have_names() {
        let (program, name) = names(&file_of(std::process::id()).unwrap());
        assert!(program.starts_with("usrdeck_builtin"));
        assert_eq!(name.to_lowercase(), program, "it has no description");
        assert_eq!(file_of(0), None);
    }

    #[test]
    fn it_reports_and_ends() {
        let (reports, reported) = channel();
        let link = connect(move |_, sound| reports.send(sound).is_ok());
        // Whether there is sound depends on the computer.
        reported.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(link);
        while reported.recv_timeout(Duration::from_secs(10)).is_ok() {}
        assert!(reported.try_recv().is_err());
    }

    /// Only reads.
    #[test]
    #[ignore = "needs a sound device"]
    fn the_sound_of_this_computer() {
        let (reports, reported) = channel();
        let _link = connect(move |_, sound| reports.send(sound).is_ok());
        let sound = reported.recv_timeout(Duration::from_secs(5)).unwrap();
        println!("{sound:#?}");
        assert!(sound.expect("no sound").output.is_some());
    }
}
