<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Import and export

The menu with the profile name has **Import…** and **Export for**. [`usrdeckctl`](../reference/usrdeckctl.md) can do both too.

| Program | Files | Import | Export |
|---|---|---|---|
| usrdeck | `.usrdeckprofile` | Yes | Yes |
| OpenDeck | `.json`, or a folder of them | Yes | Yes |
| mandoDeck | The same as OpenDeck | Yes | Yes |
| Elgato Stream Deck | `.streamDeckProfile` | Yes | Yes |

An import always adds new profiles. It never changes the ones you have.

A `.usrdeckprofile` file has your own pictures inside. An import copies them to your other pictures. Use such a file for backups and to give a profile to somebody. Icons of your own [icon packs](../customize/icon-packs.md) are not in it, only their names.

!!! warning "Look at what you import"
    A profile can have keys that run commands. Look at the keys of a profile from somebody else before you press them.

## OpenDeck and mandoDeck

Their profiles are in `~/.config/opendeck/profiles`. Choose that folder to import all of them at once:

```sh
usrdeckctl import ~/.config/opendeck/profiles
```

Switch Profile keys keep working if both profiles come in together. OpenDeck has no pages, so an export with several pages writes several files.

## Elgato Stream Deck

Folders stay folders in both directions, with the keys that open and leave them. The export writes the format of version 7. It has not been tried with Elgato's app yet, so please [tell us](https://github.com/usrutils/usrdeck/issues) how it goes.

## What happens to the actions

| There | In usrdeck |
|---|---|
| OpenDeck: Run Command, only with a command for the press | Run a command |
| OpenDeck: Switch Profile | Profile |
| Stream Deck: Website, Open with a Linux path | Open |
| Stream Deck: Text | Text |
| Stream Deck: Hotkey with one shortcut | Shortcut |
| Stream Deck: next and previous page | Page |
| Stream Deck: Create Folder, Parent Folder | Folder, Back |

All other actions keep their name and settings. They work when a plugin with that name is [installed](../customize/elgato-plugins.md), and go back unchanged in an export. The same is true for the steps of a multi action, which usrdeck keeps but does not run.

Some things exist only in usrdeck. In an export for another program

- pinned items are put on every page
- a slideshow becomes its first slide, without the picture behind it
- menus and added actions are left out

A `.usrdeckprofile` file keeps all of them.

Each dial in the other programs has a quarter of the touch strip. An import makes a widget of 200 pixels from it and links the dial. In an export, wider widgets shrink to one dial. Icons from icon packs are left out of exports for other programs. The import and the export list what they had to leave out.
