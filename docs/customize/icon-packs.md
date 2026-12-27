<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

# Icon packs

usrdeck comes with these icon families. All of their styles are in the icon search, which opens with "Choose icon…".

| Family | Styles | Icons | License |
|---|---|---|---|
| [Phosphor](https://phosphoricons.com) | Regular, Thin, Light, Bold, Filled, Duotone | 1512 | MIT |
| [Tabler](https://tabler.io/icons) | Line, Filled | 5653 | MIT |
| [Lucide](https://lucide.dev) | Line | 2204 | ISC |
| [Hugeicons](https://hugeicons.com) | Line | 6114 | MIT |
| [Iconaut](https://www.iconaut.design/icons) | Line, Duotone, Filled | 1893 | MIT |
| [IconMind](https://iconmind.dev) | Regular, Thin, Bold, Duotone, Thin duotone, Bold duotone | 5287 | MIT |
| [Fluent UI](https://github.com/microsoft/fluentui-system-icons) | Line, Filled | 3018 | MIT |
| [MingCute](https://www.mingcute.com) | Line, Filled | 2263 | Apache-2.0 |
| [Remix Icon](https://remixicon.com) | Line, Filled | 1519 | Apache-2.0 |
| [Boxicons](https://boxicons.com) | Line, Filled | 1884 | MIT |
| [Majesticons](https://majesticons.com) | Line, Filled | 380 | MIT |
| [IconPark](https://iconpark.oceanengine.com) | Two-tone | 1944 | Apache-2.0 |
| [ProIcons](https://proicons.com) | Line | 544 | MIT |
| [Material Symbols Light](https://fonts.google.com/icons) | Line, Filled | 3441 | Apache-2.0 |
| [Qlementine](https://github.com/oclero/qlementine-icons) | Line | 728 | MIT |
| [Pixelarticons](https://pixelarticons.com) | Pixel | 1036 | MIT |
| [Simple Icons](https://simpleicons.org) | Logos | 3476 | CC0-1.0 |

Bundled icons have one color, and the setting Color changes it.

## Use your own

Make a folder in `~/.local/share/usrutils/usrdeck/icons` and put SVG or PNG files into it:

```
~/.local/share/usrutils/usrdeck/icons/
  games/
    sword.svg
    shield.png
```

The name of the folder is the name of the pack. usrdeck finds the icons as `games:sword` and `games:shield`. A pack can have up to 20,000 icons and cannot have the name of a bundled one.

An icon with one color takes the color from the settings of the key. Icons with several colors stay as they are.

For a single picture you need no pack: choose "Picture from a file…" or drop the file on the key.

## Names

Everywhere in usrdeck, an icon is written as `pack:name`, such as `ph-bold:play`. The spelling of [Iconify](https://icon-sets.iconify.design) works too: `ph:play-bold` is the same icon.

## Good icons for a deck

A key of the Stream Deck + has 120 × 120 pixels, and you look at it from half a meter away. Bold and filled styles are easier to see than thin lines. SVG stays sharp at every size.

Elgato's icon packs are not included and usrdeck does not download them. Their authors decide where they may be used.
