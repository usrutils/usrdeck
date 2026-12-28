// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Windows gives a copy of what an output plays, and since version 2004 also of a single program.
//! The volume mixer tells when somebody plays, and the output is only opened then.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{IUnknown, Interface, Ref, Result, implement};

use super::{Source, State, hear};
use crate::audio::{self, AGAIN, Sound, lock};
use crate::spectrum::Spectrum;
use crate::system::{Com, Signal};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const FLOAT: u16 = 3;
/// How much Windows keeps when this is late, in steps of 100 nanoseconds.
const BUFFER: i64 = 2_000_000;
/// Until Windows has made a copy of a program ready, in milliseconds.
const PATIENCE: u32 = 5000;

/// Wakes the thread, which then sees that it has to stop.
pub struct Stop(Arc<Signal>);

impl Stop {
    pub fn end(self) {
        self.0.set();
    }
}

/// What to record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Aim {
    Output,
    /// This process and those that it has started.
    Process(u32),
}

/// None when there is nothing to hear.
fn aim(sound: &Sound, source: &Source) -> Option<Aim> {
    let mut active = sound.apps.iter().flat_map(|app| {
        let parts = app.parts.iter().filter(|part| part.is_active);
        parts.map(move |part| (app, part))
    });
    match source {
        Source::Output => active.next().map(|_| Aim::Output),
        Source::App(app) => {
            let app = app.to_lowercase();
            let found = active.find(|(all, part)| {
                let mut names = all.parts.iter().map(|part| &part.name).chain([&all.name]);
                names.any(|name| name.to_lowercase() == app) || part.program == app
            });
            found.map(|(_, part)| Aim::Process(part.process))
        }
    }
}

/// Until nobody listens any more.
pub fn run(source: &Source, state: &Mutex<State>) {
    let _com = Com::new();
    let Ok(signal) = Signal::new().map(Arc::new) else {
        return;
    };
    {
        let mut state = lock(state);
        if state.stopped {
            return;
        }
        state.stop = Some(Stop(signal.clone()));
    }
    let wanted = Arc::new(Mutex::new(None));
    let _link = {
        let (wanted, signal, source) = (wanted.clone(), signal.clone(), source.clone());
        audio::connect(move |_, sound| {
            let new = sound.and_then(|sound| aim(&sound, &source));
            let old = std::mem::replace(&mut *lock(&wanted), new);
            // Everything else, such as a volume, is no reason to wake up.
            if old != new {
                signal.set();
            }
            true
        })
    };
    while !lock(state).stopped {
        let aim = *lock(&wanted);
        let wait = match aim {
            None => INFINITE,
            Some(aim) => match record(aim, state, &signal, &wanted) {
                Ok(()) => continue,
                // The output went away, or another program has it for itself.
                Err(_) => AGAIN.as_millis() as u32,
            },
        };
        // SAFETY: the signal is open.
        unsafe { WaitForSingleObject(signal.0, wait) };
    }
}

/// Ok when it should do something else now.
fn record(
    aim: Aim,
    state: &Mutex<State>,
    signal: &Signal,
    wanted: &Mutex<Option<Aim>>,
) -> Result<()> {
    let ready = Signal::new()?;
    let client = match aim {
        Aim::Output => output()?,
        // Older versions of Windows cannot do it, and all of the sound is better than nothing.
        Aim::Process(number) => process(number).or_else(|_| output())?,
    };
    // SAFETY: only calls to objects that this has.
    let capture: IAudioCaptureClient = unsafe {
        client.SetEventHandle(ready.0)?;
        client.GetService()?
    };
    {
        let mut state = lock(state);
        let bands = state.spectrum.bands;
        state.spectrum = Spectrum::new(RATE);
        state.spectrum.bands = bands;
    }
    // SAFETY: as above.
    unsafe { client.Start()? };
    let result = loop {
        // SAFETY: both are open.
        let end = unsafe { WaitForMultipleObjects(&[signal.0, ready.0], false, INFINITE) };
        if end == WAIT_FAILED {
            break Err(windows::core::Error::from_thread());
        }
        if lock(state).stopped || *lock(wanted) != Some(aim) {
            break Ok(());
        }
        if let Err(error) = take(&capture, state) {
            break Err(error);
        }
    };
    // SAFETY: as above.
    let _ = unsafe { client.Stop() };
    result
}

/// Everything that is there.
fn take(capture: &IAudioCaptureClient, state: &Mutex<State>) -> Result<()> {
    // SAFETY: the sound is only used until it is given back, and it is as long as told.
    unsafe {
        while capture.GetNextPacketSize()? > 0 {
            let (mut place, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            capture.GetBuffer(&mut place, &mut frames, &mut flags, None, None)?;
            let is_silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            if !is_silent && !place.is_null() && frames > 0 {
                let both = place.cast::<[f32; CHANNELS as usize]>();
                let both = std::slice::from_raw_parts(both, frames as usize).iter();
                hear(state, both.map(|[left, right]| (left + right) / 2.0));
            }
            capture.ReleaseBuffer(frames)?;
        }
    }
    Ok(())
}

fn initialize(client: &IAudioClient) -> Result<()> {
    let frame = CHANNELS * 4;
    let format = WAVEFORMATEX {
        wFormatTag: FLOAT,
        nChannels: CHANNELS,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(frame),
        nBlockAlign: frame,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // The first one makes it a copy of what plays. Without it, an output cannot be read at all.
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: the format lives longer than the call.
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &format, None) }
}

/// The default output. Never an input, which could be a microphone.
fn output() -> Result<IAudioClient> {
    // SAFETY: only calls to objects that this has.
    let client: IAudioClient = unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eRender, eConsole)?
            .Activate(CLSCTX_ALL, None)?
    };
    initialize(&client)?;
    Ok(client)
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(Arc<Signal>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        self.0.set();
        Ok(())
    }
}

fn process(number: u32) -> Result<IAudioClient> {
    let what = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: number,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let blob = BLOB {
        cbSize: size_of_val(&what) as u32,
        pBlobData: (&raw const what).cast_mut().cast(),
    };
    // Its end would free `what`, which is not from Windows.
    let params = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { blob },
            }),
        },
    });
    let done = Arc::new(Signal::new()?);
    let handler: IActivateAudioInterfaceCompletionHandler = Done(done.clone()).into();
    // SAFETY: `what` lives until it is done, and `handler` as long as Windows needs it.
    let client: IAudioClient = unsafe {
        let device = VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK;
        let place: *const PROPVARIANT = &*params;
        let operation =
            ActivateAudioInterfaceAsync(device, &IAudioClient::IID, Some(place), &handler)?;
        let _ = WaitForSingleObject(done.0, PATIENCE);
        let mut result = windows::core::HRESULT(0);
        let mut found: Option<IUnknown> = None;
        operation.GetActivateResult(&mut result, &mut found)?;
        result.ok()?;
        found.ok_or_else(windows::core::Error::empty)?.cast()?
    };
    initialize(&client)?;
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Kind, Part, Volumed, full};
    use std::time::{Duration, Instant};

    fn app(name: &str, program: &str, process: u32, is_active: bool) -> Volumed {
        Volumed {
            kind: Kind::App,
            name: name.into(),
            title: None,
            parts: vec![Part {
                program: program.into(),
                process,
                is_active,
                ..full(1)
            }],
            muted: false,
        }
    }

    #[test]
    fn it_records_only_what_plays() {
        let named = |app: &str| Source::App(app.into());
        let all = Sound {
            apps: vec![
                app("Firefox", "firefox", 1, true),
                app("Spotify", "spotify", 2, true),
                app("Google Chrome", "chrome", 3, true),
            ],
            ..Sound::default()
        };
        assert_eq!(aim(&all, &named("Spotify")), Some(Aim::Process(2)));
        assert_eq!(aim(&all, &named("chrome")), Some(Aim::Process(3)));
        assert_eq!(aim(&all, &Source::Output), Some(Aim::Output));
        assert_eq!(aim(&all, &named("vlc")), None);
        let quiet = Sound {
            apps: vec![app("Spotify", "spotify", 2, false)],
            ..Sound::default()
        };
        assert_eq!(aim(&quiet, &named("spotify")), None);
        assert_eq!(aim(&quiet, &Source::Output), None);
    }

    #[test]
    fn it_ends_without_sound() {
        let source = Source::App("no such app".into());
        let ear = crate::listen::start(&source, || {});
        std::thread::sleep(Duration::from_millis(200));
        let state = Arc::downgrade(&ear.handle.0);
        drop(ear);
        let start = Instant::now();
        while state.strong_count() > 0 && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(state.strong_count(), 0);
    }
}
