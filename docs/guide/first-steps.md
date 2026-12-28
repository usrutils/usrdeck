<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# First steps

The window shows your deck: the keys, the touch strip below them, and the dials. What you change here is on the deck at once.

## Put something on a key

1. Find an action in the list on the right. The field above the list searches it.
2. Drag it onto a key, a dial or the touch strip.
3. Click the key. Its settings are below the deck.

You can also select an empty key and press ++enter++ to search for an action. The list only offers what fits the selected place.

## Change how it looks

Every key has the same settings, whatever action is on it:

| Setting | |
|---|---|
| Title | A text of your own. The button next to it hides the title |
| Icon | From the [icon packs](../customize/icon-packs.md), or a picture from a file |
| Color | Of the icon and the text |
| Icon color | Only of the icon, if it should have another color than the text |
| Background | |

You can drop a PNG, JPEG, WebP or SVG file from your file manager onto a key that has an action. It becomes the icon.

## Actions that come with usrdeck

| Group | Actions |
|---|---|
| Time | [Clock](clock.md), timer, stopwatch |
| System | Run a command, open a program, file or address, several actions, system monitor |
| Keyboard | Shortcut, text, media key |
| Deck | Page, profile, brightness, standby, nothing |
| Sound | Volume of a device, volume of an app |
| [Spotify](spotify.md) | Now playing, play, next, previous, shuffle, repeat, volume, cover |
| [Tidal](tidal.md) | The same as for Spotify |
| [OpenXLR](openxlr.md) | Channel, mix, microphone gain, output, soundboard |
| [Discord](discord.md) | Mute, deafen, volumes, join and leave, who is in the channel |
| [Weather](weather.md) | Now, the next hours and the next days |

**Open** and **Run a command** have an arrow in their field with a list of your programs. Choosing one fills in its command, and its name if there is none yet. Open also has a button for files and folders. An item can have the icon of a program, too: click its icon, then **From a program…**.

**Shortcut** holds the keys for as long as you hold the key of the deck. On a dial it can press one shortcut for each direction.

**Run a command** hands its line to `sh`, and on Windows to the Command Prompt or PowerShell. With "Show the result" the key shows whether the command worked.

**Several actions** does up to eight steps, one after the other. A step can press keys, type a text, run a command, open something, press a media key, change the page, the profile or the brightness, or wait.

**Picture or text** is for a key or a part of the strip that only shows a picture, a title or a color. A press does nothing.

**Nothing** is for dials and for the [own actions](touch-strip.md) of an item. It switches a press, a turn or a tap off, so that the item does not react to it.

**Text** is saved as plain text in the profile, so do not use it for passwords.

On Linux, shortcut, text and media key type through a virtual keyboard of the kernel. That works the same on Wayland and X11, but your user has to be allowed to make one. The [udev rule](install.md#what-gets-installed) of usrdeck does that. On Windows they work without it, but not in programs that run as administrator.

## Keys of the window

| Keys | |
|---|---|
| ++ctrl+k++ | Search actions, pages and profiles |
| ++ctrl+f++ or ++enter++ | Find an action for the selected place |
| ++ctrl+z++, ++ctrl+shift+z++ | Undo, redo |
| ++ctrl+c++, ++ctrl+x++, ++ctrl+v++ | Copy, cut, paste |
| ++ctrl+d++ | Duplicate |
| ++delete++ | Delete |
| ++ctrl++ while dragging | Copy instead of move |
| ++alt++ and arrows | Move what is selected |
| ++ctrl+t++, ++ctrl+tab++ | New page, next page |

**Settings > Shortcuts** has the whole list, and there you can [change them](../customize/keys.md).
