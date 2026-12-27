<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Decks

usrdeck finds a deck when you plug it in. Only one program can use a deck at a time. If another one has it, usrdeck says so and takes the deck when that program ends.

## Models

usrdeck is tested on a real Stream Deck +, and on no other deck. The sizes of the others come from the documentation of the maker and from open source libraries, and are tried with decks in memory.

| Model | Keys | Dials | Strip | Tested on a real one |
|---|---|---|---|---|
| Stream Deck + | 8 | 4 | 800 × 100 | Yes |
| Stream Deck + XL | 36 | 6 | 1200 × 100 | No |
| Stream Deck, Stream Deck MK.2 | 15 | | | No |
| Stream Deck XL | 32 | | | No |
| Stream Deck Mini | 6 | | | No |
| Stream Deck Neo | 8, and 2 touch keys | | 248 × 58, not for touching | No |
| Stream Deck Pedal | 3, without pictures | | | No |
| Stream Deck modules with 6, 15 and 32 keys | 6, 15 or 32 | | | No |

The touch keys of the Neo have no screen. They light up in the average color of what is on them, and they turn pages while nothing is on them.

Not supported: Stream Deck Studio, Network Dock and the Corsair Galleon 100.

If you have one of the untested models, `usrdeckd --check-deck` shows a test picture on it for 20 seconds and prints what you press. Stop the running daemon first with `usrdeckctl quit`. Please [tell us](https://github.com/usrutils/usrdeck/issues) what you see.

## Several decks

With more than one deck, the name of the deck at the top right of the window is a menu. The window shows the deck that you choose there.

Each deck has its own open profile, page and brightness. usrdeck remembers them by serial number. The same profile can be open on two decks, on different pages. An item that is on both has the same settings on both.

An action that opens a page does that on the deck where you pressed it. If a plugin does it without a press, it is the deck that used the plugin last. Plugins only know the size of the first deck, the one that is connected for the longest time.

## Pictures per second

A key or the strip gets at most 30 pictures a second. You can choose 10, 15, 20, 30 or 60 in the settings. If the deck is slower than that, it gets the newest picture and the ones before it are left out, so nothing runs late.

On a Stream Deck +, one key takes about 5 ms and the whole strip about 30 ms. So a single widget can move at 30 pictures a second or more, and a slideshow over all keys and the strip gets 15 to 20.

**Fewer pictures when the computer is busy** goes down to 5 pictures a second while the processor is above a limit of 80 %. You can change both: 2, 5, 10, 15 or 20 pictures, and the limit. With 2, animations look like jumps. It starts after 3 seconds above the limit and ends after 5 seconds at more than 10 % below it. usrdeck only looks at the processor while this is on. Keys and dials react as before, but you can see the change on the deck a little later, at most half a second with 2 pictures.

## Fonts

The settings have a font for everything and one for the deck, and an item can have its own. The one of the item comes first, then the one of the deck. A wide font is drawn a little smaller, so that texts fit as before.

## What usrdeck knows about a deck

The settings show the model, serial number, firmware, USB port and picture formats, and how many pictures went to the deck and how long they took. `usrdeckctl deck info` prints the same. The serial number stays on your computer and is not in crash reports.

## Effects when you press, turn or touch { #effects }

The deck can light up where you use it. Choose the effect in the settings under Deck, one for keys and one for dials and touch. At first both are off.

| Effect | On a key | Above a dial | Below your finger |
|---|---|---|---|
| Ripple | Rings grow from the middle | Waves pass by in the direction you turn | Rings, and waves along a swipe |
| Glow | The edge lights up | A light runs along the edge | A soft light that follows |
| Push | The picture gets smaller, as if you pushed it in | The picture moves a little with the dial | The picture gives way |
| Sparks | Bright points fly away | Points fly in the direction you turn | Points along your swipe |

A key or dial that you hold stays lit until you let go. The effect of a dial shows on the part of the touch strip above it, also if the dial controls something else on the deck. Decks without a touch strip show only the effects of keys.

The color is the accent color, or the one you choose under **Color**. In the inspector under Advanced each item can have an effect of its own, or none.

There are no effects on top of an open menu, the bar of a timer, a flash or the [announcement of the time](clock.md#time-signal). They are part of the pictures that usrdeck sends, so the frame rate you chose and the lower one of a busy computer count for them too.
