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
| Calendar page | The day like on a tear-off calendar |

| Setting | |
|---|---|
| 12 hours | 1 to 12 with AM and PM |
| Seconds | |
| Time zone | Automatic is the time zone of your computer. The other zones have the name of a city |
| Time format, Date format | Your own way to write them, see [below](#formats) |
| Color | Of the parts that stand out. Empty means the accent color |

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

These codes are for the time:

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

And these for the date:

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

A few codes help with the rest:

| Code | |
|---|---|
| `%-d`, `%-H`, `%-I` | A `-` after the `%` leaves out the zero in front: 4 instead of 04 |
| `%^a` | A `^` writes in capitals: FRI |
| `%n` | Starts a new line where there is room for two |
| `%%` | A percent sign |

Names of days and months are in English. The clock wakes up every second only if a format shows seconds. If a code is wrong, the clock shows which format to correct.

The calendar page itself always shows month, day and weekday, and hands have no format. Your formats are for the text next to them. The style Large digits has no date.

## Timer and stopwatch

Both start and pause with a press. Hold the key for a moment to reset them.

The timer has minutes, seconds and a name. Turn a linked dial to change the time. At the end you get a notification of your desktop, unless you turn that off. Both go on while another page is open.
