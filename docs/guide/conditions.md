<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Conditions

A place on a page can show something else as long as a condition is true. For example, a key opens a program, and mutes the microphone while a certain profile is open.

usrdeck goes through the list from the top and shows the first branch whose condition is true. If none is, it shows the one under **Otherwise**.

## Add a condition

1. Right-click a key, a dial, a widget or a free part of the touch strip, point at **Show something else if…** and choose a condition. Several keys and widgets can be selected, and then change together.
2. What was there is now under **Otherwise**, and the new branch is open and empty. Set what the condition needs, such as the page.
3. Put an action on the place, as always. You can also drop one on a row of the list.

A sign beside the place shows that it depends on conditions.

## The list

The list above the settings reads like a sentence. Click a row to open that branch here and on the deck, whether its condition is true or not. Its item has the usual settings below. When you select another place, the deck follows the conditions again.

A small square marks the row that fits right now. Below the condition you see whether it is true, and why if usrdeck does not know. A condition that is not known counts as not true.

- The plus adds a branch behind the open one. There can be 8.
- The three dots duplicate, move and remove a branch. **Remove all conditions, keep this item** makes a normal place of it again, with what is on this branch.
- The gear has the transition for keys and widgets. They are the same as for [slideshows](slideshows.md#transitions).

Without a branch under **Otherwise**, the place stays empty when nothing fits. If something is [pinned](pages-and-profiles.md#pinned-items) there, it shows through.

## More than one condition

**Not true** turns a condition around. **Combine…** adds another one to the same branch, with **And** or **Or**. They are a group then: **All of** needs every condition, **Any of** needs one. A condition in a group can be combined again, up to 3 groups inside each other and 16 conditions in a branch.

## Limits

- Conditions do not work on the slides of a slideshow, and a slideshow does not work inside of a branch.
- An item on all pages has to be unpinned first.
