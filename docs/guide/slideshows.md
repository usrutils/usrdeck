<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Slideshows

A slideshow is a group of places on a page that take turns in showing different things. It can have all keys and the whole touch strip, one row, or just two keys. The rest of the page stays as it is.

Each slide has its own keys and widgets, and they work like all others. For example, one part of the strip can change between processor, memory and network. A slide can also have a picture that lies behind all of its places together. It shows through keys and widgets without a background color of their own.

The places of a slideshow belong to it alone, so nothing else can be there.

## When it changes

- **By itself**, after the seconds that you set. The time starts again when you change the slide by hand. It waits while the page is closed or the deck is away. A slide can have its own time, so an important one stays longer.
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

Going back turns the direction around. A slide moves over keys and strip as one piece, as if it were behind a grid.

A transition takes 300 milliseconds, or as long as you like up to 2 seconds. It takes half of the time between two slides at most. How smooth it looks depends on the number of places. If the deck cannot take more, it shows fewer pictures, and the transition still ends on time.

## On all pages

A slideshow can also be [pinned](pages-and-profiles.md#pinned-items). It is then on each page where all of its places are free.
