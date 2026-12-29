<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Clock

The clock fits on a key and on the touch strip.

| Style | Shows |
|---|---|
| Large digits | The time, as large as the space allows |
| Digits and date | The time with the date |
| Hands | A round clock |
| Digits and week | The time with the days of this week |
| Calendar page | The day like on a tear-off calendar. Beside it on the touch strip is the time, with the hours above the minutes where that makes it larger |

| Setting | |
|---|---|
| Hours | 12 hours with AM and PM, or 24 hours. At first it is the way of your system (`LC_TIME` on Linux, and **Regional format** in the settings of Windows) |
| Seconds | Off at first. On the calendar page they are a row of their own below hours and minutes |
| Time zone | Automatic is the time zone of your computer. The other zones have the name of a city |
| Time format, Date format | Your own way to write them, see [below](#formats) |
| Color | Of the parts that stand out. Empty means the accent color |
| Animation | How a digit becomes the next one: Flip, Roll up, Roll down, Fade or None. See [below](#animation) |
| First day of the week | Under Advanced. At first it is the one of your system |

For several cities, put several clocks next to each other and give each its time zone.

## Time and date formats { #formats }

**Time format** and **Date format** change how the clock writes the time and the date. Leave them empty for the format of the style. Codes start with `%`, everything else stays as you type it. The size follows the length of the text.

| Time | Shows | Date | Shows |
|---|---|---|---|
| `%H:%M` | 08:05 | `%A, %-d %B` | Friday, 4 September |
| `%-I:%M %p` | 8:05 AM | `%a %-d %b` | Fri 4 Sep |
| `%H:%M:%S` | 08:05:09 | `%d.%m.%Y` | 04.09.2026 |
| `%H.%M h` | 08.05 h | `%F` | 2026-09-04 |
| `%H:%M %Z` | 08:05 CEST | `Week %-V, day %-j` | Week 36, day 247 |

### Codes for the time { #time-codes }

| Code | | Example |
|---|---|---|
| `%H` | Hour, 00 to 23 | 08 |
| `%I` | Hour, 01 to 12 | 08 |
| `%p`, `%P` | Half of the day | AM, am |
| `%M` | Minute | 05 |
| `%S` | Second | 09 |
| `%R` | Short for `%H:%M` | 08:05 |
| `%T` | Short for `%H:%M:%S` | 08:05:09 |
| `%Z` | Time zone, short | CEST |
| `%Q` | Time zone, name | Europe/Berlin |
| `%:z` | Difference to UTC | +02:00 |

### Codes for the date { #date-codes }

| Code | | Example |
|---|---|---|
| `%A`, `%a` | Weekday, whole or short | Friday, Fri |
| `%d` | Day of the month | 04 |
| `%B`, `%b` | Month, whole or short | September, Sep |
| `%m` | Month as a number | 09 |
| `%Y`, `%y` | Year | 2026, 26 |
| `%V` | Week of the year | 36 |
| `%j` | Day of the year | 247 |
| `%q` | Quarter | 3 |
| `%F` | Short for `%Y-%m-%d` | 2026-09-04 |

### For both

| Code | |
|---|---|
| `%-d`, `%-H`, `%-I` | A `-` after the `%` leaves out the zero in front: 4 instead of 04 |
| `%^a` | A `^` writes in capitals: FRI |
| `%n` | Starts a new line where there is room for two |
| `%%` | A percent sign |

Names of days and months are in English. The clock wakes up every second only if a format shows seconds. If a code is wrong, the clock shows which format to correct.

The calendar page itself always shows month, day and weekday, and hands have no format. Your formats are for the text next to them. The style Large digits has no date.

## Animation { #animation }

With **Flip** the upper half of a digit falls over the line in its middle, like on a split-flap board. **Roll up** and **Roll down** push the old digit out, and **Fade** lets it go before the new one comes. Only the digits that change move, and the date does the same at midnight.

Under Advanced, each digit can have an animation of its own, for example Flip for the minutes and None for the last digit of the seconds. "Same as above" uses the one of the whole clock, and so do formats of your own. The timer and the stopwatch have one animation for all digits.

A change takes a third of a second. Between the changes the clock draws nothing. With the seconds and an animation it draws about ten more pictures each second, so without the seconds it is lighter.

## Announce the time { #time-signal }

usrdeck can show the time large on the deck shortly before an hour, as on television. Choose **Announce the time** in the settings under Deck: every hour, every half hour or every quarter. At first it is off.

Seven seconds before, the touch strip gets dark and shows the time. At the hour the digits change, and two seconds later everything is as before. **Seconds before** and **Seconds after** change that, and in a terminal each can have any number from 1 to 60, such as `usrdeckctl settings set time_signal_before 20`. A deck without a strip shows it on the key at the top right.

Keys, dials and the strip work as usual meanwhile. The announcement is left out while a menu, the bar of a timer or a flash covers the deck, while the brightness is 0, and in a black [standby](decks.md#standby). It goes by the clock of your computer, also when the clocks change. If the computer wakes up after the announcement should have begun, there is no announcement.

The time looks as your system writes it, in the accent color and the font of the deck. The digits can change like those of the [clock](#animation). **Show it now** plays it once, and so does `usrdeckctl show-time`.

## Title and icon

A title in the inspector takes the place of the date, for example the name of a city. Styles without a date show it below. An icon is dim behind the digits.

## Timer and stopwatch

Both start and pause with a press. Hold the key for a moment to reset them.

The timer has minutes, seconds and a name. Turn a linked dial to change the time. **Progress** chooses how the time left looks: a bar or ring, the background, a pie or nothing. At the end you get a notification of your desktop, unless you turn that off. Both go on while another page is open.

### Until a time of the day { #until }

With **Ends** set to "At a time of the day" and a time such as `16:00` or `4:30 PM`, a press starts a timer that ends then. Before it starts, the timer shows this time. While it runs, it shows how much is left and, where there is room, "Until 16:00". If the time is over for today, it means tomorrow. You can also choose such a time each time you start the timer, see [below](#set-time).

The timer ends when the clock of your computer shows that time, also if somebody sets the clock, the computer sleeps or the clocks change. After a pause, or if you add time with a dial, it goes on as a usual timer with the time that is left.

### Large view { #large-view }

Press a timer twice, or tap it twice, to see it over the whole touch strip: a bar with the time left, the whole time and the name. It works before the start, while the timer runs and while it is paused.

**Large view on a double press** says how long it stays: for some seconds, at first 5, or until you touch the strip. Another double press closes it too. Keys and dials work as usual meanwhile, and a touch only closes the view. When the time is up, it makes room for the alarm.

Because a second press could follow, a single one starts the timer a quarter of a second later. With "Off", or on a deck without a touch strip, it starts at once.

### Sound and flash at the end { #alarm }

**Sound at the end** has 20 sounds:

| | |
|---|---|
| Play once | Singing bowl, Wind chimes, Harp, Kalimba, Music box, Glass, Bell, Gong, Arcade, Buzzer |
| Repeat until you press, for up to 10 minutes | Glow, Waves, Marimba, Droplets, Birds, Wood blocks, Beeps, Pulse, Alarm clock, Siren |

Under Advanced you can set the volume and choose a sound file of your own.

Rest the mouse on a sound in the list for a moment to hear it quietly before you choose it.

**Flash the whole deck when time is up** lets the deck pulse in red until you touch it, for at most a minute.

While a timer calls, a press on it ends the sound and the flash and resets the timer, but does not start it. While the deck flashes, any touch does that. Another page changes nothing, because the time is still up. Another profile ends both, and so does deleting the timer.

Several timers call on their own: a press ends only that timer, but a touch of the flashing deck ends all that flash. A timer does not wake up the computer. If its time runs out while the computer sleeps, it calls as soon as the computer is awake.

### Set the time on the touch strip { #set-time }

With **A press** set to "Set the time on the touch strip", you choose the time each time you start the timer. While it is not running, it shows only its icon and name. A press opens a large bar over the whole strip.

| On the strip | |
|---|---|
| Tap the bar, or swipe to a place on it | Choose the nearest mark, from 1 minute to 4 hours. A wider strip has more marks, up to 24 hours |
| Turn the second dial | Change the time by a minute, or by your **Small step** |
| Turn another dial | Go to the next mark |
| Tap the time next to the bar | Change between "For" and "Until", see below |
| Tap "Edit" | Set each digit, see below |
| Tap "Done", or press a dial | Start the timer with this time |
| Tap the cross, or press the timer again | Close without a change |

With **Times on the touch strip** you choose the marks yourself, such as `2, 7, 25, 1h`. A number alone means minutes, and `30s`, `1:30` and `1h30` work too. If there are more than fit, the shortest ones are there. The other dials go through your times as well.

"Edit" shows the time in the middle of the strip, and the keys above each digit become arrows. The upper key counts up and the lower one down, and a held key repeats. The dial below a digit changes it too. All other keys are black until you are done.

A word with three dots says what the four digits are: "Minutes" for minutes and seconds, "Hours" for hours and minutes, or "Until" for a time of the day. Tap anywhere on the time for the next one, or swipe to the left or right. Seconds that do not show in hours and minutes still count, and stand below the word. From one hour, "Minutes" is left out.

With "Until", the timer ends at a time of the day, and you see how long that is, such as "in 26 min 14 s". It begins with the next quarter of an hour that is at least 5 minutes away. A time that is over for today is tomorrow. If your system shows 12 hours, tap AM or PM to change it. The bar has the next four quarters and full hours after them. Its second dial goes in minutes there, and **Times on the touch strip** are only for "For".

The timer remembers what you used last, and the next time it begins with that.

"Edit" needs a deck with at least four columns and two rows of keys.

After 15 seconds without a touch the bar closes and nothing changes. After "Done" the strip shows "Started" with the time you set, and fades back to your widgets after three seconds. A touch, a dial or the key closes that early, and with a timer of a few seconds it goes away before the time is up.

While the timer runs, a press pauses it as usual. To set a new time, hold the timer to reset it and press again. On a deck without a touch strip, a press starts and pauses.
