<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Touch strip and dials

The touch strip of the Stream Deck + is one screen of 800 × 100 pixels. In usrdeck a widget can be anywhere on it and have any width from 40 pixels up. It does not have to stay above one dial.

## Place a widget

Drag an action onto the strip. Then:

| | |
|---|---|
| Move it | Drag it, or ++alt+left++ and ++alt+right++ |
| Change its width | Drag its left or right edge, or ++alt+shift+left++ and ++alt+shift+right++ |
| Place it freely | Hold ++shift++ while dragging, so it does not snap |
| Set exact numbers | "Left edge" and "Width" in its settings |

Edges snap to other widgets and to the four parts above the dials. Widgets cannot overlap.

Many actions show more when they are wider. The [clock](clock.md) is one of them.

## Link dials

The lines between dials and widgets show what belongs together. A linked dial sends its turns and presses to the widget.

- A new widget is linked to the dials below it, and the links follow when you move it.
- To change a link, select the widget and click the link sign above a dial.
- One widget can have several dials. A dial belongs to one widget at most.

You can also put an action on a dial alone. It then has no picture. If a widget is linked to the same dial, the widget wins.

## Touch

A tap does the same as pressing the dial, for most actions. A swipe over an empty part of the strip changes the [page](pages-and-profiles.md). Widgets get swipes that start on them.

## Menu for holding { #menu }

A widget can have a small menu. Hold a finger on it, and three large buttons come up over the widget. The deck does not say when a finger goes up again, so let go first and then tap a button, or swipe to the left or right for one of the outer buttons.

You choose the actions for the left and the right button. The one in the middle closes the menu. It also closes after 5 seconds without a touch, and when the page changes. The outer buttons leave it open, so you can skip several songs.

The Spotify widget starts with this menu, with the previous and the next song. Others get it when you turn it on. A widget with a menu does not get long taps itself.

## Background

An item can lie behind the whole strip, such as a picture. It shows through widgets without a background color of their own. It has no touch and takes no place, so the strip above it stays free. An [equalizer](equalizer.md) is made for this place.
