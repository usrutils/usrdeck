<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Pages and profiles

A page is one filling of the deck: all keys, the touch strip and the dials. A profile is a set of pages, for example one profile for streaming and one for work.

## Pages

The pages are tabs in the window. The plus adds one, ++f2++ renames the open one, and a right-click has the rest.

To change pages on the deck:

- **Swipe** over an empty part of the touch strip.
- Put the action **Page** on a key. It opens the next page, the previous one, or one that you choose, also from another profile.
- Put **Page** on a dial and turn it.

After the last page comes the first one.

## Folders

A folder is a page inside of another page. The action **Folder** on a key opens it, and **Back** returns to the page before it. A folder can have folders of its own, at any depth.

Swiping and the action **Page** stay on one level: outside of a folder they pass the folders by, and inside they go through the pages next to the open one. If there are none, nothing happens.

To get into a folder, select its key and click **Open folder**, or right-click the key. Its name is in the settings of the key. The arrow in the title bar leads out again. A folder that you copy or cut takes its content along.

## Pinned items

Right-click a key, a dial or a widget and choose **Pin to all pages**. A small pin beside it shows that it is pinned. **Unpin** makes it a normal item of the open page.

What you pin is on every page and in every folder of the profile, where that page has nothing itself. So a clock can always be on the strip, and a **Back** key in every folder.

A page always comes first. If it has a key, a dial or a widget at the place, the pinned one is not shown there. A pinned widget needs its whole width free. Pinned items keep running while you change pages.

## Profiles

The menu with the profile name switches between profiles, and it makes, renames, copies and deletes them. ++ctrl+z++ brings a deleted profile back while the window is open.

The action **Profile** opens a profile from the deck. A script can do it too:

```sh
usrdeckctl profile switch Streaming
```

The deck remembers the open profile, and the open page of each profile.

## Another deck

A profile can have more keys than your deck. What does not fit is not shown, but it stays in the profile.
