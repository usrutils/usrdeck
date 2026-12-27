<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Statistics

usrdeck can count how you use your deck. This is off at first. Turn it on under **Statistics** in the settings.

**All of it stays on your computer.** usrdeck never sends statistics anywhere.

## What it counts

For each day:

- presses of each key
- turns, steps and presses of each dial
- taps on the touch strip, in 32 columns, and swipes
- how often you use each action, such as `builtin/clock`
- how long the deck was connected, without the time the computer slept

It counts only what you do on the deck itself, not clicks in the window or `usrdeckctl`.

It does not save when you pressed something, only the day. It does not save titles, settings or names of songs either.

## How far you turned

The distance is how far the edge of the dials moved. It is an estimate. The maker does not publish the numbers, so usrdeck takes 30 steps for one turn, which is what users counted, and a dial 19 mm wide, which is a guess. That makes about 6 cm for each turn. The files have the steps, so a better number later also corrects old years.

## Files

There is one small file for each year, such as `~/.local/state/usrutils/usrdeck/stats/2026.json`. It is written every 5 minutes at most, and when the deck is unplugged or the daemon ends. After a crash or a power failure, the last minutes are missing, and up to an hour of the time the deck was connected.

Turning statistics off keeps the files. **Delete…** removes all years for good. With `usrdeckctl` it is:

```sh
usrdeckctl statistics show 2026
usrdeckctl statistics delete
```
