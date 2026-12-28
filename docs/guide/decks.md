<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Decks

usrdeck finds a deck when you plug it in. Only one program can use a deck at a time. If another one has it, usrdeck says so and takes the deck when that program ends.

## Models

usrdeck is tested on a real Stream Deck + on Linux, and on a real Stream Deck + XL and Stream Deck XL on Windows. The sizes of the others come from the documentation of the maker and from open source libraries, and are tried with decks in memory.

| Model | Keys | Dials | Strip | Tested on a real one |
|---|---|---|---|---|
| Stream Deck + | 8 | 4 | 800 × 100 | On Linux |
| Stream Deck + XL | 36 | 6 | 1200 × 100 | On Windows |
| Stream Deck, Stream Deck MK.2 | 15 | | | No |
| Stream Deck XL | 32 | | | On Windows |
| Stream Deck Mini | 6 | | | No |
| Stream Deck Neo | 8, and 2 touch keys | | 248 × 58, not for touching | No |
| Stream Deck Pedal | 3, without pictures | | | No |
| Stream Deck modules with 6, 15 and 32 keys | 6, 15 or 32 | | | No |

The touch keys of the Neo have no screen. They light up in the average color of what is on them, and they turn pages while nothing is on them.

Not supported: Stream Deck Studio, Network Dock and the Corsair Galleon 100.

## Check a deck { #check }

If you have one of the untested models, or a deck that does not work, this shows a test picture on it for 20 seconds and prints what you press. Close the window of usrdeck first:

```sh
usrdeckctl quit
usrdeckctl check-deck --output deck.txt
```

`--output` also saves the text in a file. Please send it with [an issue](https://github.com/usrutils/usrdeck/issues) and write what you saw on the deck. usrdeck leaves out the serial number, your user name, the name of the computer and your home folder. Names of one or two letters stay, so read the file before you send it.

## Several decks

With more than one deck, the name of the deck at the top right of the window is a menu. The window shows the deck that you choose there.

Each deck has its own open profile, page and brightness. usrdeck remembers them by serial number. The same profile can be open on two decks, on different pages. An item that is on both has the same settings on both.

An action that opens a page does that on the deck where you pressed it. If a plugin does it without a press, it is the deck that used the plugin last. Plugins only know the size of the first deck, the one that is connected for the longest time.

## Pictures per second

A key or the strip gets at most 30 pictures a second. You can choose 10, 15, 20, 30 or 60 in the settings. If the deck is slower than that, it gets the newest picture and the ones before it are left out, so nothing runs late.

On a Stream Deck +, one key takes about 5 ms and the whole strip about 30 ms. So a single widget can move at 30 pictures a second or more, and a slideshow over all keys and the strip gets 15 to 20.

**Fewer pictures when the computer is busy** goes down to 5 pictures a second while the processor is above a limit of 80 %. You can change both: 2, 5, 10, 15 or 20 pictures, and the limit. With 2, animations look like jumps. It starts after 3 seconds above the limit and ends after 5 seconds at more than 10 % below it. usrdeck only looks at the processor while this is on. Keys and dials react as before, but you can see the change on the deck a little later, at most half a second with 2 pictures.

## Standby

After some time without use, a deck can get dark and show only a clock, or nothing. Turn on **Standby** in the settings under Deck. At first it is off.

| Setting | |
|---|---|
| After | 1 minute to 24 hours without use, at first 10 minutes. With **Only by button** it never starts by itself |
| Shows | A clock, black or another profile |
| Brightness in standby | At first 15 %. A deck that is darker in normal use stays as it is |
| Items work in standby | Only with another profile, see below |
| Only for this deck | Gives this deck its own settings, at first a copy of the ones for all decks |

**Start standby** shows at once how it looks, also while the switch is off.

The clock is large on the touch strip. On a deck without a strip it is on the keys of a row in the middle. It moves a little every minute, so that no part of the screen always shows the same.

Every key, dial or touch wakes the deck, and does nothing else that time. The profile, page, folder and brightness are the ones from before.

Presses, turns and touches count as use, and so do a change in the window and a profile, page or slide that you change with the tray icon or `usrdeckctl`. Songs, slideshows and [conditions](conditions.md) do not. The standby waits while a timer rings, the deck flashes, or a menu or the bar of a timer is open. When a timer in the open profile ends, it wakes the deck.

With **Another profile**, the deck shows the first page of a profile that you choose. **Make one with a clock** adds one to start with, which you can change like any other. If you turn on **Items work in standby**, its keys, dials and widgets do what they always do, and a touch on an empty place wakes the deck. A clock without an action counts as an empty place. Without a profile, or when it is deleted, the deck shows the clock.

The window goes on showing the normal page, and you can edit it. A note above the deck says that it is in standby, and has a button to wake it. What only that page needs rests as on a page that is not open, unless the window is open. A new brightness during the standby is forgotten when the deck wakes. After a restart the deck is awake.

The action **Standby** starts it with a key, also when it does not start by itself. In a terminal:

```sh
usrdeckctl standby on
usrdeckctl settings set standby.on on
usrdeckctl settings set standby.minutes 30
usrdeckctl settings set standby.minutes never
usrdeckctl settings set standby.shows black
```

With several decks, each goes into standby on its own. In a terminal, the settings of one deck have its serial number in their names, which `usrdeckctl deck list` prints:

```sh
usrdeckctl settings set decks.AL12H1A00001.standby.minutes 60
usrdeckctl settings reset decks.AL12H1A00001.standby
```

## Notifications { #notifications }

On Linux, the deck can show the notifications of your computer. Turn on **Notifications on the deck** in the settings under Deck. One fades in over the touch strip with the name of the app, its picture, the title and two lines of text, and goes after 5 seconds. Your desktop shows it as always.

Everybody who sees the deck can read it. With **Only the app**, it says only who sent it.

- A tap closes a notification, and a swipe closes all. A dial, or a touch in its first moment, is still for what lies below, and the notification makes room.
- Notifications wait while a timer or a large control has the strip, the deck flashes or the time is announced. They come one after the other, urgent ones first, and several of one app are put together. After 2 minutes they are not shown any more.
- In standby none come, unless you turn on **Wake the deck**.
- On a deck without a touch strip, they come only if you turn on **On a key too**, with the picture and the title.
- Under **Leave out** you choose apps that never come up on the deck. An app is in the list after its first notification.
- While "do not disturb" is on in KDE Plasma or GNOME, none come. On other desktops usrdeck may not notice it.

A tap does not open the app, because there is no way for that which works with all desktops. Some apps for GNOME send their notifications in a way of their own, and those do not come.

What a notification says stays in memory until it was shown. It is not saved and not in logs, and plugins do not get it. In a terminal:

```sh
usrdeckctl settings set notices.on on
usrdeckctl settings set notices.seconds 8
usrdeckctl settings set notices.private on
usrdeckctl notification try
```

## When usrdeck is closed { #closed }

You can choose what a deck shows while no program uses it: after you quit usrdeck, and after you log out or shut down. Nothing changes while usrdeck or another program uses the deck. For a pause while usrdeck runs, there is the [standby](#standby).

| Shows | |
|---|---|
| Logo | The logo of the deck, as at first |
| Black | Nothing, and the deck is dark |
| Picture | One picture over all keys and the strip. It fills the deck, so its edges can be cut off, and the parts between the keys are hidden |
| Last page | What was there last. It does not move, so a clock stands still |

For a picture and the last page you can choose a brightness of their own. The next start of usrdeck brings back the normal one. **Show on the deck**, or `usrdeckctl show-closed`, shows your choice for 5 seconds, and a press, turn or touch ends it earlier. In a terminal:

```sh
usrdeckctl settings set closed.shows picture
usrdeckctl settings set closed.picture ~/Pictures/mountains.jpg
usrdeckctl settings set closed.brightness 20
```

One deck can have settings of its own, with names such as `decks.AL12H1A00001.closed.shows`.

There are limits:

- While the computer starts, the deck shows its own logo until usrdeck runs. There is no documented way to change that logo, so usrdeck does not try.
- usrdeck sends the picture when it ends, and the deck keeps it only as long as it has power. If the USB port loses its power while the computer is off, the picture is gone.
- After a crash, usrdeck cannot send anything, so what you chose does not come.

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

## Snow { #snow }

It can snow over the whole deck, as if it were one window: a flake goes behind the gap between two keys and comes out again below. In the settings under Deck, or with [`usrdeckctl`](../reference/usrdeckctl.md), you choose when. At first it is off.

| Setting | |
|---|---|
| `snow.when` | `off`, `in-winter` or `always` |
| `snow.amount` | `little`, `medium` or `much` |
| `snow.half` | `auto`, `north` or `south`, for the winter |

```sh
usrdeckctl settings set snow.when in-winter
usrdeckctl show-fall snow
```

`show-fall` lets it snow, or rain with `rain`, for eight seconds, to see how it looks.

Winter is from December to February in the north and from June to August in the south. With `auto` usrdeck takes the place in the settings of the [Weather plugin](weather.md), or else the time zone of your computer. Nothing is sent anywhere for this. Less than 15 degrees from the equator there is no winter, and a time zone such as UTC does not say where you are. Choose `always`, `north` or `south` there.

The Weather plugin can also let the [real rain and snow](weather.md#rain-and-snow) of your place fall over the deck. That goes before the snow of the winter, so there is never both.

Nothing falls in standby, while the deck is dark, or while a menu, the bar of a timer or a flash is open. The keys and the touch strip get at most eight pictures a second for it, six on a deck with many keys, or fewer if you chose a lower frame rate or a lower one for a busy computer. Everything else on the deck goes first.
