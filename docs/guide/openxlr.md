<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# OpenXLR

With [OpenXLR](https://github.com/emaspa/openxlr) you mix the sound of your apps and microphones on Linux. usrdeck can control it from keys, dials and the touch strip.

usrdeck uses the program `openxlr-control`, which comes with OpenXLR. It has to be in your `PATH`, and OpenXLR has to run.

| Action | |
|---|---|
| Channel | Volume and mute of a channel, in one mix or in all |
| Mix | Volume and mute of a mix |
| Microphone gain | Turn for the gain in dB, press to mute |
| Output | Chooses the device that plays your mix. A dial goes through all of them |
| Output volume | Volume and pause of these devices |
| Soundboard | Plays a clip, the way it is set in OpenXLR, or stops all clips |

Channels and mixes show how loud they are at the moment. "Show how loud it is" turns that off. The settings for names, progress and colors above 100 % are the same as for [other levels](levels.md#look).

## Mute a channel

**Mute in** says where a press mutes the channel:

- **The mix that you hear** leaves it on in the other mixes, for example in your stream.
- **All mixes** mutes it everywhere. The second press brings back only the mixes in which it was on before, so nothing is suddenly on your stream that was not there.
- You can also choose one mix.

## When something is missing

The lists in the settings are from the last time that OpenXLR was running. If OpenXLR stops, the widgets stay with a dash instead of a value, and usrdeck connects again by itself.
