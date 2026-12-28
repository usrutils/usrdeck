<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Slideshows

A slideshow is a group of places on a page that take turns in showing different things. It can have all keys and the whole touch strip, one row, or just two keys. The rest of the page stays as it is.

Each slide has its own keys and widgets, and they work like all others. For example, one part of the strip can change between processor, memory and network. A slide can also have a picture that lies behind all of its places together. It shows through keys and widgets without a background color of their own.

The places of a slideshow belong to it alone, so nothing else can be there.

## Make one

1. Select the places: click the first key, then the others with ++ctrl++. ++shift++ and a click take all keys between two. Widgets and free parts of the strip can be in it too.
2. Right-click one of them and choose **Make a slideshow**. What is there now is the first slide.
3. The bar above the settings has the slides. Click a number to open a slide, and fill it like any other part of the page. The plus adds one behind it.

The button with the three dots duplicates, moves and removes the open slide, and adds pictures as slides. **End slideshow, keep this slide** makes normal keys and widgets of it again. The gear opens the settings: name, time, transition and the picture behind the slide.

While you have a place of the slideshow selected, the window stays on your slide. Otherwise it goes along with the deck.

## Several widgets in one place

A place can have more than one widget, and a press changes between them. For example, a dial changes the volume of the microphone. Press it, and it changes the volume of the headphones. Press it again, and the microphone is back.

This is a slideshow that covers just this place and has no time:

- **Press**: the key, the dial of the widget, or a key or dial that is linked to it goes to the next widget. After the last one comes the first.
- **Tap**: a short tap on the touch strip does the same. Leave it off if the widget needs its taps.
- **Turn**: a dial always works for the widget that you see.

The press counts for all widgets there, also for those that you add later. What the widgets do with a press themselves, such as mute, is not used while it is on. If the tap changes them too, holding a finger on the widget still reaches it. Widgets without a dial or a link of their own share those of the others.

The widget that you chose is there again after a restart.

## Toggle { #toggle }

A toggle is off or on, and each press runs its action and switches the picture. It suits a shortcut that turns something on and off in another program, such as a microphone or a recording.

| | |
|---|---|
| Short press, or a tap on the strip | Runs the action when you let go, and switches |
| Long press | Only switches, and runs nothing. Use it when the picture and the other program no longer agree |

"Off" and "on" have the same action at first, because most shortcuts are the same for both. Each can have its own action, icon, picture, title and colors. Without a look of its own, "on" has the accent color.

The switch happens after 0.6 seconds of holding, so you see when it is enough. If a shortcut has to be held as long as the key, turn off **Long press only changes the state**. A long press then holds the action, and the toggle switches when you let go.

- usrdeck counts the presses. It does not know what the other program does, and a failed action switches too.
- The state is still there after a restart.
- In the editor, deleting the item of one state deletes the whole toggle while both do the same. Undo brings it back.
- A widget with a [menu on hold](touch-strip.md#menu) opens that menu, and a dial or key that belongs to it can switch with a long press.
- A toggle needs a key or a place on the touch strip. A dial controls one when it belongs to that widget or is linked to that key.
- If something on your computer can tell whether it is on, use a [condition](conditions.md) with two branches. The picture is always right then, and a long press switches nothing.

## When it changes

- **By itself**, after the seconds that you set. The time starts again when you change the slide by hand. It waits while the page is closed or the deck is away. A slide can have its own time, so an important one stays longer: open it and change the seconds in the bar. Its number then has the time beside it.
- **By hand**, with a press on the place itself, as above, or with the action **Change widget or slide** on a key or a dial: next slide, previous slide, or a certain one. On a dial it goes forward and back.
- **From a script**, with [`usrdeckctl slide next`](../reference/usrdeckctl.md#slideshows).

After the last slide comes the first one. When you come back to a page, the same slide is there as before.

Only actions on the open slide are running. The others rest until it is their turn.

## Transitions

| Transition | |
|---|---|
| None | The next slide is there at once |
| Fade | One becomes the other. This is the default |
| Slide left, right, up, down | The new slide pushes the old one away |
| Cover | The new slide comes from the right and covers the old one |
| Key by key | One place after the other fades, from the top left |
| Morph | What both slides have moves and grows from its old place to the new one, and the rest fades. It works best when both have the same kind of widget |

Going back turns the direction around. A slide moves over keys and strip as one piece, as if it were behind a grid.

A transition takes 300 milliseconds, or as long as you like up to 2 seconds. It takes half of the time between two slides at most. How smooth it looks depends on the number of places. If the deck cannot take more, it shows fewer pictures, and the transition still ends on time.

### Morph

On a key, both slides need the same action, or two that look alike. On the touch strip, a widget with the same action is found again at any place, so it can move to the other end and get wider or narrower on the way.

- Texts, icons, pictures, bars and backgrounds move and change their size and color.
- A number counts to the new one, for example from 20 % to 60 %.
- Other words, another icon and everything that only one slide has fade.
- With another font on the next slide, the whole item fades.

600 milliseconds or more look best.

## On all pages

A slideshow can also be [pinned](pages-and-profiles.md#pinned-items). It is then on each page where all of its places are free.
