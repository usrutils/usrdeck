// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The output is open only as long as the sound plays.

use std::sync::atomic::Ordering;
use std::time::Instant;

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AudioCategory_Alerts, AudioClientProperties, IAudioClient2, IAudioRenderClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::Result;

use super::{FAREWELL, Reader, STOPS};
use crate::alarms::decode::Samples;
use crate::alarms::{Flags, Plan};
use crate::system::{Com, Signal};

/// How often it looks whether somebody has stopped it, in milliseconds.
const LOOK: u32 = 50;
/// Windows has this much of the sound at a time, in steps of 100 nanoseconds. Less stops sooner,
/// more survives a busy computer.
const AHEAD: i64 = 1_000_000;

/// Until the sound is over or stopped.
pub fn play(samples: &Samples, plan: &Plan, flags: &Flags) -> std::result::Result<(), String> {
    let _com = Com::new();
    play_now(samples, plan, flags)
        .map_err(|error| format!("Windows cannot play this: {}", error.message()))
}

fn open(samples: &Samples) -> Result<IAudioClient2> {
    let channels = u16::from(samples.channels);
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: channels,
        nSamplesPerSec: samples.rate,
        nAvgBytesPerSec: samples.rate * u32::from(channels) * 2,
        nBlockAlign: channels * 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: only calls to objects that this has, and the format lives longer than the call.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let output = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient2 = output.Activate(CLSCTX_ALL, None)?;
        // Windows can treat it in another way than music. It also plays without that.
        let _ = client.SetClientProperties(&AudioClientProperties {
            cbSize: size_of::<AudioClientProperties>() as u32,
            eCategory: AudioCategory_Alerts,
            ..AudioClientProperties::default()
        });
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, AHEAD, 0, &format, None)?;
        Ok(client)
    }
}

fn play_now(samples: &Samples, plan: &Plan, flags: &Flags) -> Result<()> {
    let ready = Signal::new()?;
    let client = open(samples)?;
    // SAFETY: only calls to objects that this has.
    let (size, output): (u32, IAudioRenderClient) = unsafe {
        client.SetEventHandle(ready.0)?;
        (client.GetBufferSize()?, client.GetService()?)
    };
    let start = Instant::now();
    let mut sound = Reader::new(samples, plan);
    let mut is_started = false;
    // Whatever happens, this is the latest.
    let mut end: Option<Instant> = None;
    let result = loop {
        if flags.stopped.load(Ordering::Relaxed) {
            sound.stop();
            let latest = Instant::now() + STOPS;
            end = Some(end.map_or(latest, |end| end.min(latest)));
        }
        let is_late = start.elapsed() > plan.longest + FAREWELL;
        if is_late || end.is_some_and(|end| Instant::now() > end) {
            break Ok(());
        }
        match fill(&client, &output, size, &mut sound) {
            // All of it has been heard.
            Ok(0) if sound.is_over() => break Ok(()),
            Ok(_) => {}
            Err(error) => break Err(error),
        }
        if sound.is_over() {
            end = end.or(Some(Instant::now() + FAREWELL));
        }
        if !is_started {
            // SAFETY: as above.
            if let Err(error) = unsafe { client.Start() } {
                break Err(error);
            }
            is_started = true;
        }
        // SAFETY: it is open.
        unsafe { WaitForSingleObject(ready.0, LOOK) };
    };
    // SAFETY: as above.
    let _ = unsafe { client.Stop() };
    result
}

/// Gives as much as fits. The answer is how many frames wait to be heard.
fn fill(
    client: &IAudioClient2,
    output: &IAudioRenderClient,
    size: u32,
    sound: &mut Reader,
) -> Result<u32> {
    // SAFETY: the place has room for all frames that were asked for, each with the size that the
    // format has.
    unsafe {
        let waits = client.GetCurrentPadding()?;
        let bytes = sound.next(size.saturating_sub(waits).into());
        let frames = (bytes.len() / (usize::from(sound.samples.channels) * 2)) as u32;
        if frames > 0 {
            let place = output.GetBuffer(frames)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            output.ReleaseBuffer(frames, 0)?;
        }
        Ok(waits + frames)
    }
}
