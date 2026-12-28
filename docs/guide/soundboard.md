<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Soundboard

A key can play a sound, and usrdeck can make a whole soundboard out of a folder of files.

## Play a sound

The action **Play a sound** plays an OGG Vorbis, MP3, FLAC or WAV file. The key shows the name and how much is over. Long files are read bit by bit while they play, so a recording of many hours needs no more memory than a short one. A sound goes on when you open another page.

| Setting | |
|---|---|
| Pressed while it plays | Starts again, stops, plays once more on top, or plays only while the key is held |
| Repeat until it is stopped | |
| Volume | Turning a dial on the sound changes it |
| When it starts, stop | Nothing, the sounds of the same **Group**, or all others |
| Output | The one of the system, or another one |
| Start at, End at | Under Advanced. Leaves out the beginning or the end, such as `0:12` or `1:30.5` |
| Fade in, Fade out | Under Advanced, in seconds. It also fades out when it is stopped |
| Louder or quieter | Under Advanced, in dB. Evens out files that are more or less loud |
| Show the time left | Under Advanced |
| Picture over the whole key | Under Advanced. For a cover |

Name, icon, colors and progress can be [changed as everywhere](levels.md#look). When the file is gone, the key says so.

**Stop all sounds** stops everything or only one group. **Volume of the soundboard** changes all sounds together. Up to 32 sounds play at once, then the oldest one ends.

## In a call { #in-a-call }

Others in a call hear only your microphone. For them to hear the sounds too, they need to go to a virtual device that your call app uses as its microphone. [OpenXLR](openxlr.md) makes such devices, and there are other programs for it. Choose the device as **Output**. usrdeck itself does not make one.

## Which soundboard

**Soundboard** says who plays the sound: usrdeck itself, [OpenXLR](openxlr.md), or a plugin that [offers a soundboard](../customize/plugins.md#offer-a-soundboard). OpenXLR and plugins play their own sounds, and settings such as the fades are then made there. OpenXLR has no volume for all clips together.

If OpenXLR is not running or the plugin was removed, the choice stays and the key says that it is not there.

## Make a soundboard from files

`usrdeckctl` makes one with all sounds in a folder and in the folders inside it:

```bash
usrdeckctl soundboard create ~/Sounds
```

It gets a new profile. To put it somewhere else:

| Option | |
|---|---|
| `--to-page` | On new pages of the open profile |
| `--folder 4` | In a folder that key 4 opens |
| `--free` | On the free keys of the open page |

`--dry-run` only says how many sounds and pages it would be.

The files stay where they are, and moving them breaks their keys. With `--copy`, usrdeck keeps copies in its data folder.

### Look and order

| Option | |
|---|---|
| `--order name` | Or `folder`, `date` with the newest first, and `added` |
| `--pages-by-folder` | Each folder starts a page of its own |
| `--keys 1,2,3,5,6,7` | Only these keys get sounds |
| `--names-from-tags` | The title in the file in place of the file name |
| `--color "#3f6b35"` | Behind all of them. `folder` gives each folder a color |
| `--icon ph-bold:music-note` | For sounds without a cover |
| `--covers no` | Leaves out the covers from the files |
| `--hide-titles` | |
| `--press stop` | Or `again`, `on-top` and `hold` |
| `--volume 60` | |
| `--even` | Makes all about equally loud. usrdeck reads every file from start to end for that |
| `--set fade_out=1.5` | Any other setting of **Play a sound** |

Names come from the file names without numbers in front and without underscores: `03 - air_horn.mp3` becomes `air horn`.

### Turning pages

At first a deck with dials turns the pages with its last dial, and the touch strip shows which page it is. Other decks get keys in the last row. You choose the places:

| Option | |
|---|---|
| `--previous 5`, `--next 8` | Keys that turn the pages |
| `--number 6` | A key that shows the page number |
| `--stop 7` | A key that stops all sounds |
| `--back 1` | A key that leaves the folder |
| `--dial 4` | The dial for the pages |
| `--wrap no` | The keys end at the last page instead of starting over |
| `--no-paging` | None of these. The pages are still there, and a swipe or your own keys open them |

`none` leaves out a single one, such as `--stop none`.

### Change it later

```bash
usrdeckctl soundboard add Sounds ~/Downloads/new.mp3
```

New sounds go on the next free places. Files that are there already are left out.

```bash
usrdeckctl soundboard change Sounds --color folder --press stop
```

This changes all of its keys together, but not what you have changed on a key yourself. Sounds that you have deleted stay away. When the order or the pages change, the sounds are put down again.

`usrdeckctl soundboard list` shows all of them.

### From OpenXLR or a plugin

```bash
usrdeckctl soundboard create --from openxlr
```

It makes keys for all clips that are there now. Do the same with `soundboard add` when there are new ones.

## Many sounds

One soundboard with 5000 short sounds has 179 pages on a deck with 32 keys. On a desktop computer from the last years, with other programs busy at the same time:

| What | Result |
|---|---|
| Read the sounds and make all pages | 0.4 seconds |
| Start usrdeck with this profile | 0.3 seconds |
| Memory of usrdeck in the background | 74 MB, in place of 22 MB with an empty profile |
| Size of the profile | 4.3 MB |

Pictures from tags, equal loudness and copies take longer, because usrdeck then has to read or write much more. Up to 32 sounds play at once.
