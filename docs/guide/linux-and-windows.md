<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Linux and Windows

usrdeck is made on Linux, and most testing was there. The version for Windows is new. It is tested with a Stream Deck + XL and a Stream Deck XL. If something is wrong, please [write an issue](https://github.com/usrutils/usrdeck/issues).

Profiles are the same on both. You can [export](import-and-export.md) one on Linux and import it on Windows. What Windows does not have yet keeps its settings and works again on Linux.

## Not on Windows

[OpenXLR](openxlr.md) is not there, because OpenXLR itself is only for Linux.

[Notifications on the deck](decks.md#notifications) are not there either. Windows lets only programs from a signed package read the notifications of other apps, and usrdeck does not have one yet.

## What is different

| | Linux | Windows |
|---|---|---|
| Right to use the deck | A [udev rule](install.md#what-gets-installed) | Nothing to do |
| Another program has the deck | usrdeck says which one | usrdeck guesses it from the names of the running programs |
| [About the deck](decks.md#what-usrdeck-knows-about-a-deck) | With USB port and speed | Without them |
| Start at login | **Start with the session**, through systemd or the autostart folder | **Start with Windows** |
| Shortcuts, text and media keys | In all programs | Not in programs that run as administrator. Windows keeps ++ctrl+alt+delete++ and ++win+l++ for itself |
| Name of the ++win++ key | Super | Win |
| Run a command | With `sh` | With the Command Prompt or PowerShell, which you can choose |
| **Show the result** of a command | Yes | Yes, but a line that starts with `explorer.exe` can look failed, because Explorer always reports an error |
| Volume | Up to 150 % | Up to 100 % |
| Volume of an app | | The app is in the list as soon as it plays something |
| Music | Players with MPRIS, with their own volume | Players that Windows shows in its own media controls. The volume is the one of the app |
| [Visualizer](visualizer.md) of a single app | Yes | From Windows 10 version 2004 on. Before that it shows all sound |
| Temperature of the processor, in the system monitor and in [conditions](conditions.md) | Yes | No, because Windows tells it only to drivers |
| System monitor: temperature of the graphics card | Yes | If its driver tells it |
| [Condition](conditions.md) for a program | All programs | Not for a few entries of the Start menu that do not say which file they start. Type the name of the file then |
| [Native plugins](../customize/plugins.md) | A program or a script | A program that ends in `.exe` |
| [Plugins for other apps](../customize/other-plugins.md) | Programs for Linux, Node.js, HTML, and programs for Windows through Wine | Programs for Windows, HTML, and Node.js if it is installed |
| [HTML widgets](../customize/html-widgets.md), the widget Custom, and conditions in JavaScript | With WebKitGTK | With the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) from Microsoft, which works like Edge. Small things can look different, so try a widget on both before you share it |
| Portable version | No | [Yes](install.md#portable) |

The folders have other names too. [Settings and files](../reference/settings.md#folders) has both.
