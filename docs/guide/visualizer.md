<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Visualizer

The visualizer shows the sound that plays as moving bars, with the deep tones on the left. It does not change the sound.

You can use it in these places:

- As a widget on the touch strip or on a key.
- Over several keys, for example a whole row, as [one large picture](#keys).
- As the background of the whole touch strip of a page. The other widgets lie over it.
- Behind the widget of Spotify and Tidal, with its setting **Background**. See [Spotify](spotify.md).

| Setting | |
|---|---|
| Listen to | Everything on the default output, or one app. An app is in the list once it has played something |
| Color of the visualizer | One color, or [the colors of the cover](#cover-colors) |
| Color | For one color. Empty means the accent color |
| Cover of the song | The cover of what plays, dim behind the bars. Off at first |
| Shape of the visualizer | Bars, mirrored bars or a wave |
| Strength | How much of the color you see, in percent. 0 chooses it: 25 behind other widgets, so text over it stays readable, and 85 for a widget of its own. With the colors of the cover it is 35 and 100, because none of them is as bright as white. A widget as wide as the whole strip counts as a background, a row of keys does not |

The bars use their whole height for quiet music too. The volume of the player makes little difference.

## Over several keys { #keys }

Select the key with the visualizer. The setting **Keys** shows a small deck: click the last key it should cover, or **Whole row**. The bars then go on from key to key, and what would be between two keys is hidden, so nothing is squeezed. It can also be several rows high.

You can also drag it in the picture of the deck: the selected visualizer has a mark on its right edge, on its bottom edge and in the corner. Drag one of them over the keys it should cover.

It starts at the key it is on and covers keys to the right and below. Keys that have something else cannot be chosen. If you put something on one of the covered keys later, the visualizer gets narrower. On a deck with fewer keys in a row it ends with the row.

Every covered key is the visualizer: click any of them to select it, and drag it to move all of it.

In a terminal it is `usrdeckctl item resize key1 --columns all`, or `--columns 3 --rows 2`. In a file for the software of another manufacturer, it is on one key only.

## Cover behind the bars { #cover }

With **Cover of the song** the bars lie over the cover, on a key, in a widget and behind the whole strip. It is the cover of the app you listen to. For the default output it is that of the player that plays.

usrdeck gets the cover from the player, as for the Spotify widget, so this works with players that tell what they play (MPRIS). Without a cover the background stays black. The picture changes only with the song.

## Colors of the cover { #cover-colors }

With **Color of the visualizer** set to "From the cover", the bars have two or three colors of the cover, which run softly from left to right. Dark colors get lighter and nearly white ones a little darker, so you can see the bars and read the text over them. A cover in black and white gives a light gray. When the next song starts, the colors change with the cover in half a second.

This works for this widget and for the ones of [Spotify](spotify.md) and Tidal. Without a cover, the bars have the accent color or the one you chose. While Spotify's DJ speaks, they have the colors of its background.

usrdeck works the colors out on your computer, once for each cover. The widgets of Spotify and Tidal show the cover anyway, so nothing more is loaded for them. This widget does not start with the colors of the cover, because it has to load the cover for them.

## What it listens to { #privacy }

usrdeck listens to a copy of what your apps play. It never opens a microphone, and it does not change where the sound goes, how loud it is or its format.

The sound becomes 48 numbers in memory for each picture, and nothing else. usrdeck does not save it, send it or write it to a log. It listens only while a visualizer is on the deck or in the editor and something plays. When you pause, it stops.

With **Listen to** set to one app, usrdeck gets only the sound of that app.

This works with PipeWire, and with PulseAudio 15 and newer. Mixers of the desktop may list usrdeck under the apps that record.

## Pictures and processor

There are at most 25 pictures a second while something plays, and none when it is quiet. The setting for pictures per second can lower that. A visualizer behind the whole strip or over many keys changes nearly all of that each time, so it sends much more to the deck than a narrow one. The picture of the deck in the window changes at most 20 times a second, so it looks less smooth than the deck.
