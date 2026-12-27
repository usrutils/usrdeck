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
| Hours | 12 hours with AM and PM, or 24 hours. At first it is the way of your system (`LC_TIME`) |
| Seconds | |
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

## Title and icon

A title in the inspector takes the place of the date, for example the name of a city. Styles without a date show it below. An icon is dim behind the digits.

## Timer and stopwatch

Both start and pause with a press. Hold the key for a moment to reset them.

The timer has minutes, seconds and a name. Turn a linked dial to change the time. **Progress** chooses how the time left looks: a bar or ring, the background, a pie or nothing. At the end you get a notification of your desktop, unless you turn that off. Both go on while another page is open.

### Set the time on the touch strip { #set-time }

With **A press** set to "Set the time on the touch strip", a press on the timer opens a large bar over the whole strip.

| On the strip | |
|---|---|
| Tap the bar, or swipe on it | Choose the time at that place |
| Turn the second dial | Change the seconds |
| Turn another dial | Change the minutes |
| Tap "Done", or press a dial | Start the timer with this time |
| Tap the cross, or press the timer again | Close without a change |

Short times have as much room on the bar as long ones, and finer steps. After 15 seconds without a touch the bar closes and nothing changes.

While the timer runs, a press pauses it as usual. To set a new time, hold the timer to reset it and press again. On a deck without a touch strip, a press starts and pauses.
