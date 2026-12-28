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

Bundled icons have one color, and the settings Color and Icon color change it.

## Add your own pack

Open the icon search with "Choose icon…" and choose "Add icon pack…". usrdeck copies the pack, so you can delete the original afterwards. These work:

- a folder with SVG or PNG files
- a folder with a `pack.toml`
- an [Iconify](https://icon-sets.iconify.design) set
- a ZIP file with one of these

If there is a pack with the same name already, usrdeck asks before it replaces it. Your packs are at the end of the list, and "Remove pack" deletes the copy. Keys with an icon from a removed pack show no icon until you add the pack again.

An icon with one color takes the color from the settings of the key. Icons with several colors stay as they are.

### A folder with SVG or PNG files

The name of the folder is the name of the pack, and the names of the files are the names of the icons:

```
Games/
  sword.svg
  shield.png
```

usrdeck finds these as `games:sword` and `games:shield`. Folders inside are fine too. If two icons have the same name, the one further inside gets the name of its folder in front, such as `games:old-sword`.

### A folder with pack.toml

The file says who made the pack and which styles it has. Everything in it is optional:

```toml
name = "Berries"
author = "Mia"
license = "CC0-1.0"
url = "https://example.org/berries"

[[styles]]
name = "Line"
folder = "line"

[[styles]]
name = "Filled"
folder = "filled"
```

Icons beside `pack.toml` belong to every style. This is the format of [usrfm](https://fm.usrutils.org), so its packs work here as well. usrdeck ignores what they say about file types.

### An Iconify set

Iconify has most free icon sets in one format. Download the package `@iconify-json/<set>` from npm, for example [`@iconify-json/solar`](https://www.npmjs.com/package/@iconify-json/solar), and unpack it. Then add the unpacked folder or the `icons.json` in it. Icons that are only turned copies of others are left out.

### Limits

- An icon can have up to 1 MB, and a PNG up to 1024 × 1024 pixels.
- A style can have up to 20,000 icons, and a pack up to 256 MB when it is unpacked.
- Links that lead out of the folder and ZIP files with paths like `../` are refused.

usrdeck tells you which files it left out, and why.

### By hand

The packs are in `~/.local/share/usrutils/usrdeck/icons` ([on Windows](../reference/settings.md#folders)). A folder with SVG or PNG files that you put there is a pack too, without its subfolders.

## Use a single picture

Choose "Picture from a file…" or drop the file on the key. PNG, JPEG, WebP, GIF, BMP and SVG work. Of an animated picture, usrdeck shows the first frame.

usrdeck makes a copy, turns photos the right way, and scales large pictures down to what a deck can show. You can move or delete the original. If you use the same picture twice, there is only one copy.

The copies are in `~/.local/share/usrutils/usrdeck/pictures`. usrdeck never deletes one by itself. **Remove unused pictures** in the settings shows how many pictures no profile uses and how large they are, and deletes them when you agree. Pictures from the last hour stay. If one of your profiles cannot be read, nothing is deleted, because it may need some of them.

## Names

Everywhere in usrdeck, an icon is written as `pack:name`, such as `ph-bold:play`. The spelling of [Iconify](https://icon-sets.iconify.design) works too: `ph:play-bold` is the same icon.

## Good icons for a deck

A key has about 100 × 100 pixels, and you look at it from half a meter away. Bold and filled styles are easier to see than thin lines. SVG stays sharp at every size.

Icon packs that were made for other apps are not included, and usrdeck does not download them. Their authors decide where they may be used.
