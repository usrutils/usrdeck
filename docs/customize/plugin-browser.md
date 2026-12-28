<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Plugin browser

The plugin browser lists the plugins, HTML widgets, icon packs and code for the widget [Custom](html-widgets.md#custom) that people have added to [usrdeck-plugins](https://github.com/usrutils/usrdeck-plugins). It can install them after a question.

It is off at first. Turn it on under **Settings > Plugins**, or with:

```sh
usrdeckctl plugin browser on
```

## What it loads { #privacy }

While the plugin browser is off, usrdeck makes no request for it. While it is on, it loads:

| When | What |
|---|---|
| You open the list, or look for updates | The list, if the last one is older than ten minutes |
| The window shows an entry | Its picture |
| You install something | Its files |

All of this comes from GitHub, which sees your IP address then. usrdeck says only its own name and version there, and nothing about you, your computer or your plugins. It loads nothing in the background, and there are no statistics.

Without a connection you see the last list with its date.

## Install

Press **Install**, or type:

```sh
usrdeckctl plugin browse --search clock
usrdeckctl plugin info ID
usrdeckctl plugin get ID
```

usrdeck loads the files first and compares each one with the checksum in the list. Then it asks. The question shows the author, the version, the license, the servers it talks to, what it asks for and whether somebody from the collection has read this version. Until you agree, the files are not in the plugin folder and nothing in them runs. If you do not answer within ten minutes, usrdeck deletes them.

A native plugin is a program with all rights of your user. The automatic checks of the collection and a review can miss something, so install only what you trust.

After the installation a widget or plugin still has no [permissions](permissions.md). usrdeck asks for those separately.

What happens depends on the kind:

| Kind | |
|---|---|
| Native plugin, HTML widget | Goes into the [plugin folder](../reference/settings.md#folders). Items of it that you already have keep their settings |
| Icon pack | Goes to your [icon packs](icon-packs.md) |
| Code for Custom | Becomes a new widget. `usrdeckctl plugin get` saves the files in a folder instead, and says how to use them |
| Plugin that its author has built, plugin for another app | Only a link. usrdeck does not load these |
| Comes with usrdeck | Is already here |

An entry with a known problem cannot be installed.

## Updates { #updates }

usrdeck never installs a newer version by itself. The list marks what has one, and so does:

```sh
usrdeckctl plugin updates
```

It also says when a newer version has another author, asks for more or talks to other servers. A new version of a native plugin needs your trust again, with the extra tick or `--trust`, unless somebody from the collection has read exactly this version.

After an update you are asked for the permissions again. If an entry got a problem or was removed from the collection, usrdeck says so, but deletes nothing.

## From a file { #file }

The same question comes when you install a plugin from your computer. This works without the plugin browser. It takes a folder that ends with `.usrdeck`, `.usrdeckweb` or `.sdPlugin`, a ZIP file with one such folder, or a `.streamDeckPlugin` file. Open **Settings > Plugins** and press **Install…**, drop the file on the window, or type:

```sh
usrdeckctl plugin install moon.usrdeckweb
```

## Another source { #source }

Somebody else can offer a list in [the same format](https://github.com/usrutils/usrdeck-plugins/blob/main/docs/index.md). Only a command can set it:

```sh
usrdeckctl plugin source set https://example.org/index.json
usrdeckctl plugin source reset
```

Nobody from usrutils has looked at what is there. The window says so with the address of the source, on the page and in every question. The address has to start with `https://`. Plugins, pages and imported profiles cannot change the source or turn the plugin browser on.
