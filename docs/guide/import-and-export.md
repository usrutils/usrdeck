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

A `.usrdeckprofile` file has your own pictures inside. An import copies them to your other pictures. Use such a file for backups and to give a profile to somebody. Sound files of a [soundboard](soundboard.md) are not in it, only their paths. The window asks whether they go with it, and `usrdeckctl export --with-sounds` adds them. They can have up to 150 MiB, and an import puts them into the data folder of usrdeck. Only give sounds to others that you may share.

Icons of your own [icon packs](../customize/icon-packs.md) are not in it, only their names.

!!! warning "Look at what you import"
    A profile can have keys that run commands. Look at the keys of a profile from somebody else before you press them.

## Share a part of a page

One key, dial or widget can go into a file of its own, with the ending `.usrdeckitem`:

- To export, right-click it and choose **Export…**. For a slideshow, a toggle or conditions, you can also export only what is open.
- To import, right-click a place and choose **Import here…**, or drop the file on the place.

The window shows what is in the file before it saves or adds anything. If something is on the place already, it asks before it replaces that. Undo brings it back.

The same in a terminal:

```sh
usrdeckctl item export key3 slides.usrdeckitem
usrdeckctl item import slides.usrdeckitem key6
```

The file has everything that belongs to the item:

- its look, settings, own actions for gestures and menu
- a slideshow with all slides, or conditions with everything they show
- a folder with the pages inside
- your own pictures, but of icon packs only the names of the icons

Several places in one file keep their arrangement: `item export key1 key2 key5 keys.usrdeckitem`. The first key then goes on the place that you choose.

In a terminal, an import never replaces anything unless you add `--replace`. It says if the item does not fit there, for example because the touch strip is too narrow, and which plugins are missing.

### Before you share it

The window and `item export` list what others can read in the file: commands, code, paths, web addresses, places and texts, also titles and the names of folders. Look for names and passwords there.

Not in the file are the names of your profile and page, passwords that a plugin keeps for itself, what you allowed code to do, and what the page of a [Custom widget](../customize/html-widgets.md) has saved.

### Before you use it

The window and `item import` list the same. Nothing in the file runs because of the import. Code [has to ask you](../customize/permissions.md) first, but a command runs as soon as you use its key, dial or widget.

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

All other actions keep their name and settings. They work when a plugin with that name is [installed](../customize/other-plugins.md), and go back unchanged in an export. The same is true for the steps of a multi action, which usrdeck keeps but does not run.

Some things exist only in usrdeck. In an export for another program

- pinned items are put on every page
- a slideshow becomes its first slide, without the picture behind it
- menus and added actions are left out

A `.usrdeckprofile` file keeps all of them.

Each dial in the other programs has a quarter of the touch strip. An import makes a widget of 200 pixels from it and links the dial. In an export, wider widgets shrink to one dial. Icons from icon packs are left out of exports for other programs. The import and the export list what they had to leave out.
