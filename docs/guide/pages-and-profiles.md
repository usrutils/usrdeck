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

## Profiles

The menu with the profile name switches between profiles, and it makes, renames, copies and deletes them. ++ctrl+z++ brings a deleted profile back while the window is open.

The action **Profile** opens a profile from the deck. A script can do it too:

```sh
usrdeckctl profile switch Streaming
```

The deck remembers the open profile, and the open page of each profile.

## Another deck

A profile can have more keys than your deck. What does not fit is not shown, but it stays in the profile.
