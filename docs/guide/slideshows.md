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

## When it changes

- **By itself**, after the seconds that you set. The time starts again when you change the slide by hand. It waits while the page is closed or the deck is away. A slide can have its own time, so an important one stays longer: open it and change the seconds in the bar. Its number then has the time beside it.
- **By hand**, with the action **Change slideshow** on a key or a dial: next slide, previous slide, or a certain one. On a dial it goes forward and back.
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
