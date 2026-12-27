<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Keys

All shortcuts of the window are in **Settings > Shortcuts**.

- To find one, type a part of its name or its keys, such as `ctrl+d`. With **Find by keys** you press the shortcut instead.
- To change one, click it and press the new keys. <kbd>Esc</kbd> cancels.
- To add another one to the same command, click the plus behind it.
- To remove one, move the mouse over it and click the cross. With the keyboard, press <kbd>Enter</kbd> on it and then <kbd>Backspace</kbd>.
- To get the usual keys back, click the arrow at the end of the row, or **Reset all**.

usrdeck tells you when another command already has the keys. **Use here** takes them from it. Changes work at once, in all windows of usrdeck.

These shortcuts work while a window of usrdeck has the focus. They do not change what the keys on your deck do.

Keys inside of text fields and open menus always do the same and are not in the list. A letter without <kbd>Ctrl</kbd> or <kbd>Alt</kbd> can be a shortcut too, and works only where you are not typing.

## In the settings file

```toml
[keys]
search = ["ctrl-f", "f3"]
new-page = ["g n"]
rename-page = []
```

The table is in `~/.config/usrutils/usrdeck/editor.toml` and has only what you changed. A line replaces all keys of that command. An empty list means no shortcut. `g n` is a sequence: first `g`, then `n`. usrdeck reads the file when it starts.

Write the modifiers as `ctrl`, `alt`, `shift` and `super`, joined with `-`. Named keys are `enter`, `space`, `escape`, `tab`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`, `up`, `down`, `left`, `right`, `menu` and `f1` to `f35`. All other keys are the character itself.

When usrdeck cannot read a line, the command keeps its usual keys, and the page says what is wrong. Names that your version does not know stay in the file.

## All commands

<!-- commands -->

### Find

| Command | Name in the file | Keys |
|---|---|---|
| Search actions, pages and profiles | `search` | `ctrl-k` |
| Find an action for the selected place | `find-action` | `ctrl-f` |

### Pages

| Command | Name in the file | Keys |
|---|---|---|
| New page | `new-page` | `ctrl-t` |
| Next page | `next-page` | `ctrl-tab` or `ctrl-pagedown` |
| Previous page | `previous-page` | `ctrl-shift-tab` or `ctrl-pageup` |
| Rename the page | `rename-page` | `f2` |

### Edit

| Command | Name in the file | Keys |
|---|---|---|
| Undo | `undo` | `ctrl-z` |
| Redo | `redo` | `ctrl-shift-z` or `ctrl-y` |
| Edit the selected item | `edit-item` | `enter` |
| Open the menu of the item | `item-menu` | `shift-f10` or `menu` |
| Copy | `copy` | `ctrl-c` |
| Cut | `cut` | `ctrl-x` |
| Paste | `paste` | `ctrl-v` |
| Duplicate | `duplicate` | `ctrl-d` |
| Delete | `delete` | `delete` or `backspace` |

### Select

| Command | Name in the file | Keys |
|---|---|---|
| Select left | `select-left` | `left` |
| Select right | `select-right` | `right` |
| Select up | `select-up` | `up` |
| Select down | `select-down` | `down` |
| Extend selection left | `extend-left` | `shift-left` |
| Extend selection right | `extend-right` | `shift-right` |
| Extend selection up | `extend-up` | `shift-up` |
| Extend selection down | `extend-down` | `shift-down` |
| Select all | `select-all` | `ctrl-a` |
| Select nothing, or go back | `select-none` | `escape` |

### Move

| Command | Name in the file | Keys |
|---|---|---|
| Move left | `move-left` | `alt-left` |
| Move right | `move-right` | `alt-right` |
| Move up | `move-up` | `alt-up` |
| Move down | `move-down` | `alt-down` |
| Make a widget narrower | `narrower` | `alt-shift-left` |
| Make a widget wider | `wider` | `alt-shift-right` |

### Window

| Command | Name in the file | Keys |
|---|---|---|
| Open or close the settings | `settings` | `ctrl-,` |
| Close the window | `close-window` | `ctrl-w` or `ctrl-q` |

### Window for code

| Command | Name in the file | Keys |
|---|---|---|
| Apply the code | `code-apply` | `ctrl-s` |
| Find in the code | `code-find` | `ctrl-f` |
| Next part | `code-next` | `ctrl-tab` or `ctrl-pagedown` |
| Previous part | `code-previous` | `ctrl-shift-tab` or `ctrl-pageup` |

<!-- /commands -->

### Mouse

| | |
|---|---|
| Select more | <kbd>Ctrl</kbd> or <kbd>Shift</kbd> and click |
| Copy instead of move | <kbd>Ctrl</kbd> while dragging |
| Place without snapping | <kbd>Shift</kbd> while dragging |
