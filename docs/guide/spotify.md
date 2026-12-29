<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Spotify

usrdeck controls the Spotify app on your computer. It uses the same interface as the media keys of your desktop (MPRIS), so there is no login and no Spotify account to connect.

## Now playing

This is a widget for the touch strip. It shows more when it is wider:

| Width | Shows |
|---|---|
| Less than 150 pixels | Cover and progress |
| 150 to 299 | Cover, title, artist and progress |
| 300 to 559 | The same, larger, with the time |
| 560 and more | Buttons for previous, play and next too |

| On the widget | |
|---|---|
| Tap | Play or pause |
| Tap the progress bar | Go to that place in the track |
| Swipe left, swipe right | Next track, previous track |
| Turn the linked dial | Volume of the player |
| Press the linked dial | Play or pause, when you let go |
| Hold the linked dial down and turn it | Move in the track |

While you turn the dial, the bar shows the volume, with the percent at its end. Three seconds after the last turn it goes back to the track.

## Move in the track

Hold the dial down and turn it. The bar gets a mark at the new place and shows it as `1:23 / 3:45`. Each step is five seconds, and quick turns go further. It never goes before the start, and it stops three seconds before the end, so the next track does not start by accident. This works while the player pauses, too. When you let go after a turn, nothing else happens.

A crossed-out circle appears for a moment when you cannot move in what plays, such as an ad or a live stream.

To move without holding the dial, set **Turning the dial** to "Place in the track".

If you give the widget an action of your own for turning it while pressed, that one runs instead.

## Settings of the widget

| Setting | |
|---|---|
| Turning the dial | Changes the volume, goes to the next or previous track, or moves in the track |
| Turning it while pressed | Under Advanced. Moves in the track, or does the same as without pressing |
| Seconds for each step | Under Advanced, for moving in the track. 5 at first |
| Animate song changes | The next title slides in and the covers fade into each other. When you go back, it comes from the other side. Off unless you turn it on |
| Animate play and pause | On at first. See [Play and pause](#play-and-pause) |
| Long names | Scroll moves titles that are too long from right to left. Shorten cuts them, and Smaller makes the letters smaller |
| Progress | A bar, the background, a pie or nothing |
| Show time left | At the end of the bar, from 150 pixels on. In wide widgets it takes the place of the length |
| Background | The cover, large and dim, a [visualizer](visualizer.md) that moves with the sound of this player, or both. Off at first |
| Color of the visualizer | From the cover, like the progress, or a color of its own. New widgets start with [the colors of the cover](visualizer.md#cover-colors). Widgets from before this setting keep the color of the progress |
| Shape of the visualizer, Strength | Under Advanced |
| Progress color | Under Advanced. Empty means the accent color |
| Invert text over it | Under Advanced, for progress in the background. The color is brighter then, and the text over it turns black or white |
| Volume step | Under Advanced, for each step of the dial |

Only the bar can be tapped to go to a place in the track. With the background, a pie or nothing, a tap always plays or pauses.

## For keys and dials

| Action | |
|---|---|
| Play or pause | With the cover behind the icon, if you like. Starts Spotify when it is not running |
| Next track, Previous track | |
| Shuffle | Green when it is on |
| Repeat | From off to all tracks to one track |
| Volume of the player | The volume in Spotify, not the one of the system |
| Cover | Only the cover. A press plays or pauses. A dial linked to it changes the volume, and moves in the track while you hold it down. The new place is on the cover then |

## Play and pause

When the player pauses or goes on, a pause or play sign comes up over the cover for less than a second. It does not matter where you did that: on the deck, with a key of your keyboard, with your headphones or in the app. In the widget, the visualizer and the colors of the DJ background run down and start again softly, and the progress fades between its color and gray.

The widget and the actions "Play or pause" and "Cover" have the setting **Animate play and pause**, which turns this off. A pause of less than a quarter of a second, as some players make it between two songs, shows no sign.

## Other players

Every action has the setting **Player**. Choose "The one that plays" or another player from the list. A player is in the list once usrdeck has seen it. All players with MPRIS work, and that includes most music apps and browsers.

## In your own widgets

A page in the widget Custom, an [HTML widget](../customize/html-widgets.md) or a plugin can use Spotify with the permission `plugin:spotify`. This is only about Spotify. For any player there is `usrdeck.player`.

```js
const { spotify } = usrdeck.plugins;
const show = (state) => (title.textContent = state?.title ?? "Nothing");
show(await spotify.state());
spotify.on("change", show);
usrdeck.on("keydown", () => spotify.toggle());
```

| | |
|---|---|
| `state()` | `title`, `artist`, `album`, `is_playing`, `position` and `length` in seconds, `volume` from 0 to 1, `shuffle`, `repeat` (`off`, `all` or `one`). `null` when Spotify is not running |
| `cover()` | A `data:` address, or `null` |
| `play()`, `pause()`, `toggle()`, `next()`, `previous()` | They fail when Spotify is not running. They do not start it |
| `seek(30)` | Seconds from the start. Fails for ads and live streams |
| `volume(0.5)`, `shuffle(true)`, `repeat("all")` | |
| `on("change", run)` | Gets the state after a change or a jump, but not every second |

usrdeck is connected to Spotify only while something is shown, a page listens, or up to 10 seconds after a question.

## Covers

Players often give a web address for the cover. usrdeck loads that picture from the internet over HTTPS and keeps the last 200 in `~/.local/state/usrutils/usrdeck/covers/`. This happens only while an action from this page is on the deck, or when a page asks for the cover.

When Spotify's DJ speaks between the songs ("Up Next" or DJ Ben), usrdeck shows a cover of its own and loads nothing. Its colors move slowly, on the cover and behind the widget, and come to a stop while Spotify pauses. **Move the DJ background** under Advanced turns that off.

usrdeck is not made, approved or supported by Spotify.
