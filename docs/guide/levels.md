<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Volume and system monitor

## How they look { #look }

Volumes, the [OpenXLR](openxlr.md) mixer, the system monitor, the [timer](clock.md#timer-and-stopwatch) [Spotify](spotify.md) and [Tidal](tidal.md) have the same settings for their look, where they fit:

| Setting | |
|---|---|
| Name as | Icon and text, only the icon or only the text |
| Long names | Shorten cuts them, Scroll moves them from right to left, and Smaller makes the letters smaller and uses two lines where there is room |
| Progress | A bar, the background, a pie or nothing |
| Progress color | Under Advanced. Empty means the accent color |
| Invert text over it | Under Advanced, for progress in the background. The color is brighter then, and the text over it turns black or white |
| Orange and red above 100 % | Under Advanced, for volumes. The level turns orange just above 100 % and red at the most that is possible |

The title and the icon in the inspector replace the name and the icon of the widget. The value stays.

## Volume

**Volume** is the device that the system uses now, speakers or microphone. **Volume of an app** is one app, or the one that plays. Turn a dial to change the volume and press it to mute. On a key, **A press** can also make it louder or quieter.

**Loudest**, under Advanced, allows up to 150 %.

## System monitor

It shows one of these values:

| Value | |
|---|---|
| Processor | How busy it is |
| Memory, Memory by size | How much is in use |
| Temperature of the processor | |
| Graphics card | How busy it is |
| Graphics memory, Graphics memory by size | How much is in use (VRAM) |
| Temperature of the graphics card | |
| Download, Upload | All network devices together. A full chart is the most of the last time |

**Processor, memory and temperature** shows these three together. usrdeck reads only the values that are shown.

The values of the graphics card work with AMD (driver `amdgpu`) and with NVIDIA and its own driver. Other cards do not report them and show a dash. With several cards it is the one with the most memory. usrdeck does not wake up a card that sleeps, as in many laptops, and shows a dash until something else uses it.

### Several in turn

With **Several in turn** one key or widget goes through the values that you turn on. **Seconds for each** says how long each one stays. With 0 it changes only by hand: press the key, tap the widget or turn the linked dial, which goes both ways. The animation can fade, slide in four directions, or be off.

### Units

**Show unit** is the small °C, % or GiB beside the number. Which units these are is in the settings of usrdeck: Celsius or Fahrenheit, and GB (steps of 1000) or GiB (steps of 1024). At first the temperature follows the region of your system.
