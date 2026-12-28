<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Tidal

usrdeck controls the app that plays Tidal on your computer. It uses the same interface as the media keys, so there is no login and no Tidal account to connect.

The widget and all actions are the ones of [Spotify](spotify.md), with the same taps, turns and settings. Only the settings for Spotify's DJ are missing.

| Action | |
|---|---|
| Now playing | A [widget](spotify.md#now-playing) for the touch strip, with cover, time and progress |
| Play or pause | Starts the app when it is not running |
| Next track, Previous track | |
| Shuffle, Repeat | |
| Volume of the player | The volume in the app, not the one of the system |
| Cover | A press plays or pauses. A dial changes the volume |

## Which apps work { #apps }

On Windows, usrdeck looks for the Tidal app. There is no official one for Linux, so there it looks for the clients that other people have made:

| App | |
|---|---|
| Tidal on Windows | Song, cover, place and the buttons, as far as the app tells them to Windows. The volume is the one in the volume mixer |
| [TIDAL Hi-Fi](https://github.com/Mastermindzh/tidal-hifi) | Everything on this page. The Flatpak works too |
| [High Tide](https://github.com/Nokse22/high-tide) | Everything on this page |
| [tidalt](https://github.com/Benehiko/tidalt) | Not found by itself, because it does not tell when the song changes. You can choose it as another player, but it keeps showing the old song |
| The web player in a browser | Choose the browser, as described below. Most browsers give no volume, shuffle and repeat |

This table comes from what these apps say about themselves. If one of them does not work for you, please [open an issue](https://github.com/usrutils/usrdeck/issues).

If "Play or pause" says that no app for Tidal was found, none of your programs has registered for `tidal:` addresses. Start the app yourself then. The action works while it runs.

## The web player and other players { #browser }

Every action has the setting **Player**. A browser is in the list once it has played something while usrdeck was running. Choose it there, or "The one that plays". usrdeck cannot see which page of the browser plays, so a video in it counts too.

## In your own widgets

A page in the widget Custom, an [HTML widget](../customize/html-widgets.md) or a plugin can use Tidal with the permission `plugin:tidal`. The functions are the ones of [Spotify](spotify.md#in-your-own-widgets):

```js
const { tidal } = usrdeck.plugins;
const show = (state) => (title.textContent = state?.title ?? "Nothing");
show(await tidal.state());
tidal.on("change", show);
usrdeck.on("keydown", () => tidal.toggle());
```

This is only about the apps in the table above. For a browser or any other player there is `usrdeck.player`.

## What it cannot do

Likes, playlists and search need your account and Tidal's own interface for developers. usrdeck does not use that. It also cannot play music by itself.

[Covers](spotify.md#covers) come from the address that the app names, as for Spotify.

usrdeck is not made, approved or supported by Tidal, and neither are the apps for Linux.
