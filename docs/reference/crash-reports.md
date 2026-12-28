<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Crash reports

When a program of usrdeck crashes, it writes a text file into the folder `~/.local/state/usrutils/usrdeck/crashes` ([on Windows](settings.md#folders)). It sends nothing. The newest 20 reports are kept.

The name of the file has the time and the program: `usrdeck` is the window, `usrdeckd` the daemon, `usrdeckctl` the command, and `usrdeck-web` shows HTML.

A report has

- the message of the crash and the place in the code
- the time
- the version of usrdeck, and your system, kernel and desktop
- for the window, also what it says about your graphics card and the window itself
- the functions that were running

Profiles are not in it. The message can still have a text in it that usrdeck was working on, such as a title. Read the report before you attach it to an [issue](https://github.com/usrutils/usrdeck/issues).

If built-in actions crash, the daemon goes on without them until it starts again. The same crash gets one report in that time.

Plugins are programs of their own and have no crash reports. What they print is in their [log](settings.md).
