<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Conditions

A place on a page can show something else as long as a condition is true. For example, a key opens a program, and mutes the microphone while a certain profile is open.

usrdeck goes through the list from the top and shows the first branch whose condition is true. If none is, it shows the one under **Otherwise**.

## Add a condition

1. Right-click a key, a dial, a widget or a free part of the touch strip, point at **Show something else if…** and choose a condition. Several keys and widgets can be selected, and then change together.
2. What was there is now under **Otherwise**, and the new branch is open and empty. Set what the condition needs, such as the page.
3. Put an action on the place, as always. You can also drop one on a row of the list.

A sign beside the place shows that it depends on conditions.

## The list

The list above the settings reads like a sentence. Click a row to open that branch here and on the deck, whether its condition is true or not. Its item has the usual settings below. When you select another place, the deck follows the conditions again.

A small square marks the row that fits right now. Below the condition you see whether it is true, and why if usrdeck does not know. A condition that is not known counts as not true.

- The plus adds a branch behind the open one. There can be 8.
- The three dots duplicate, move and remove a branch. **Remove all conditions, keep this item** makes a normal place of it again, with what is on this branch.
- The gear has the transition for keys and widgets. They are the same as for [slideshows](slideshows.md#transitions).

Without a branch under **Otherwise**, the place stays empty when nothing fits. If something is [pinned](pages-and-profiles.md#pinned-items) there, it shows through.

## More than one condition

**Not true** turns a condition around. **Combine…** adds another one to the same branch, with **And** or **Or**. They are a group then: **All of** needs every condition, **Any of** needs one. A condition in a group can be combined again, up to 3 groups inside each other and 16 conditions in a branch.

## What there is

| Condition | Where the answer comes from |
|---|---|
| Program | The names of all running programs, every 2 seconds. It needs no window. |
| Window in front | The program of the active window, see [below](#window-in-front). |
| Load or temperature | The same values as the system monitor. |
| File | Whether a file or folder is there, every 2 seconds. |
| Music | Any player, or one that you choose. |
| Speakers, Microphone | Whether the output or microphone that the system uses is muted. A switch inside of a program does not count. |
| Time | A time of day and the days of the week. It can go past midnight. |
| Profile, Page | What is open on this deck. |
| Deck | Whether another deck is connected. |
| JavaScript | [Your own code](../customize/html-widgets.md#conditions). It runs after you allow it. |

[Plugins](../customize/plugins.md#conditions) can add more.

usrdeck looks only while a place on the open page needs the answer. Nothing of it leaves the computer or is written down.

The deck does not flicker: a change has to last for a moment first. While you hold a key or dial, or while a menu or something like the time of a timer is open on the deck, what you see stays until you are done.

### Window in front

usrdeck compares only which program the active window belongs to. It does not use window titles.

On KDE Plasma it needs a small script in KWin, the part of Plasma that shows windows. The script sends the name of the program to usrdeck and does nothing else. usrdeck loads it when a page with this condition opens, and removes it when the page closes or usrdeck ends. It does not change the settings of KWin, and does not show up there. After a crash, usrdeck removes it at the next start.

Sway, Hyprland and desktops on X11 tell it without a script. GNOME on Wayland does not tell other programs, so the condition counts as not true there.

If a program is not found, its window can have another name than its command. Then choose it from the list instead of typing.

## See why

`usrdeckctl condition show key1` lists the conditions of a place with their answers. See [usrdeckctl](../reference/usrdeckctl.md#conditions).

## Limits

- Conditions do not work on the slides of a slideshow, and a slideshow does not work inside of a branch.
- An item on all pages has to be unpinned first.
