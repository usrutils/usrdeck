<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Touch strip and dials

The touch strip is one screen, for example of 800 × 100 pixels. In usrdeck a widget can be anywhere on it and have any width from 40 pixels up. It does not have to stay above one dial.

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

## Dials for keys, and keys for widgets { #links }

A dial that does nothing on this page can control a key. Then you turn it to change the volume of a key with **Volume**, for example, and the key itself works as before.

1. Select the key.
2. At **Dial**, click one of the circles. Filled ones are taken, and their tooltip says by what.

It also works the other way round. Select a widget, and at **Key** click a free key. Pressing that key does the same as pressing the dial of the widget, and the key shows its icon in a dim color. A key is also free when it only shows something, such as **Picture or text**.

What is on a dial or a key itself always comes first. If you put something there later, the link stays saved and works again when the place is free. A small link sign marks items that have one, and an empty place says what it controls when you select it.

With a dial, a key has **Own actions** for its turns and presses.

## Own actions { #own-actions }

A dial, a widget and a key with a dial can have other actions for each thing that you do with them: press, double press, turn, press and turn, tap and swipe. **Press and turn** means that you hold the dial down while you turn it. Without an action of its own, it counts as a turn, or does what the action itself has for it. If there is one, actions for **Press** wait until you release the dial, and do not run after a turn.

### Double press { #double-press }

A **Double press** is two presses of a key or a dial within a quarter of a second, or two short taps on a widget. Every key can have an action for it, also without a dial.

Where a double press does something, a single one waits for a quarter of a second, because a second one may follow. So it runs a little later there. Everywhere else, nothing waits. If you hold a key or a dial down, that is no double press, and the action begins after a quarter of a second.

## Touch

A tap does the same as pressing the dial, for most actions. A swipe over an empty part of the strip changes the [page](pages-and-profiles.md). Widgets get swipes that start on them.

## Menu for holding { #menu }

A widget can have a small menu. Hold a finger on it, and three large buttons come up over the widget. The deck does not say when a finger goes up again, so let go first and then tap a button, or swipe to the left or right for one of the outer buttons.

To turn it on, select the widget and use the switch at **Menu on hold**. You choose the actions for the left and the right button there. The one in the middle closes the menu. It also closes after 5 seconds without a touch, and when the page changes. The outer buttons leave it open, so you can skip several songs.

The widget of Spotify and Tidal starts with this menu, with the previous and the next song. Others get it when you turn it on. A widget with a menu does not get long taps itself.

## Large controls { #panel }

Some actions can use the whole strip for a moment. A [timer](clock.md#set-time) shows a bar to set its time, for example. While such a control is open, all touches and dials belong to it, and slideshows wait. It can also use the keys. Then the keys that it does not need are black, and your own come back when it closes.

It closes with its own button, when you go to another page, and after 15 seconds without a touch. The deck does not report a finger while it moves, only where it went down and up. So tap a place on a bar, swipe to it, or turn a dial.

## When the deck flashes { #flash }

An action such as a timer can make the whole deck pulse in a color when its time is up. Any press, tap or turn ends it and does nothing else, so you do not start something by accident. It ends by itself after a minute. A very dark deck gets brighter while it flashes.

Fast flashing, above all in red, can trigger seizures. So the deck pulses only once in two seconds and changes softly. No action or plugin can make it faster.

## Background

An item can lie behind the whole strip. To put one there, right-click a free part of the strip and choose **Behind the touch strip…**, or click a free part and use the button in its settings. It shows through widgets without a background color of their own. It has no touch and takes no place, so the strip above it stays free. A [visualizer](visualizer.md) is made for this place. To take it away again, right-click the strip or a widget and choose **Remove what is behind the strip**.
