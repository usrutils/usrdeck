<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# usrdeckctl

`usrdeckctl` controls the daemon from a terminal or a script. `usrdeckctl --help` has all of this too.

| Command | |
|---|---|
| `status` | The deck, the open profile and the brightness |
| `profile list` | All profiles |
| `profile show [PROFILE]` | What is on the pages of a profile, or of the open one |
| `profile switch PROFILE` | Open a profile |
| `page list`, `page switch PAGE` | Pages of the open profile |
| `page next`, `page previous` | |
| `brightness [VALUE]` | Show it, set it with `40`, or change it with `+10` and `-10` |
| `press KEY` | Press and release a key |
| `press DIAL --dial` | The same for a dial |
| `turn DIAL STEPS` | Turn a dial. Clockwise is positive |
| `tap X [Y]` | Tap on the touch strip, with `--long` for a long tap |
| `swipe FROM TO` | Swipe over the strip |
| `plugin list`, `plugin reload` | |
| `import PATH` | Add the profiles of a file or folder |
| `export PROFILE FILE` | Write a profile. `--format` takes `usrdeck`, `opendeck`, `mandodeck` or `elgato` |
| `watch` | Print what happens until ++ctrl+c++ |
| `quit` | Stop the daemon |
| `completions SHELL` | Completions for `bash`, `zsh` or `fish` |

Profiles and pages can be given by name or id. Keys and dials count from 1, from the top left.

`press`, `turn`, `tap` and `swipe` do what the real deck would do. `press 3 --hold 800` holds a key for 800 milliseconds.

## In scripts

`--json` prints JSON, also for errors.

| Exit code | |
|---|---|
| 0 | It worked |
| 1 | It did not work, and the reason is on standard error |
| 2 | The command was not understood |
| 3 | `usrdeckd` is not running |

Open another profile while a program runs:

```sh
usrdeckctl profile switch Games
some-game
usrdeckctl profile switch Default
```

## Completions

The packages and the [install script](../guide/install.md) bring them along. If you built usrdeck yourself without `tools/install-linux.sh`, make them like this:

=== "fish"

    ```sh
    usrdeckctl completions fish > ~/.config/fish/completions/usrdeckctl.fish
    ```

=== "bash"

    ```sh
    usrdeckctl completions bash > ~/.local/share/bash-completion/completions/usrdeckctl
    ```

=== "zsh"

    ```sh
    usrdeckctl completions zsh > "${fpath[1]}/_usrdeckctl"
    ```

## The socket

`usrdeckctl` and the window talk to the daemon over `$XDG_RUNTIME_DIR/usrutils/usrdeck/usrdeckd.sock`. Your own programs can do that too. Every line is one JSON message:

```json
{"id": 1, "call": "command", "with": {"name": "next-page"}}
```

The reply has the same `id`, and a `result` with either `ok` or `error`. The messages are in [`crates/core/src/ipc.rs`](https://github.com/usrutils/usrdeck/blob/main/crates/core/src/ipc.rs). They can change with a new release.
