// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Icons of the interface: Phosphor in its bold style. `assets/icons.json` has only these.

use std::collections::HashMap;
use std::sync::LazyLock;

use gpui::{Rgba, Svg, prelude::*, px, svg};
use serde::Deserialize;

#[derive(Deserialize)]
struct Pack {
    icons: HashMap<String, String>,
}

static PACK: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let pack: Pack =
        serde_json::from_str(include_str!("../assets/icons.json")).expect("the file is bundled");
    pack.icons
});

macro_rules! icons {
    ($($icon:ident = $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $($icon,)*
        }

        impl Icon {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$icon,)*];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$icon => $name,)*
                }
            }
        }
    };
}

icons! {
    CaretDown = "caret-down",
    CaretRight = "caret-right",
    Plus = "plus",
    Minus = "minus",
    X = "x",
    GearSix = "gear-six",
    MagnifyingGlass = "magnifying-glass",
    Check = "check",
    Copy = "copy",
    Scissors = "scissors",
    ClipboardText = "clipboard-text",
    Trash = "trash",
    PencilSimple = "pencil-simple",
    ArrowCounterClockwise = "arrow-counter-clockwise",
    ArrowClockwise = "arrow-clockwise",
    LinkSimple = "link-simple",
    Image = "image",
    FolderOpen = "folder-open",
    DownloadSimple = "download-simple",
    UploadSimple = "upload-simple",
    Keyboard = "keyboard",
    SquaresFour = "squares-four",
    Info = "info",
    PuzzlePiece = "puzzle-piece",
    Warning = "warning",
    CursorClick = "cursor-click",
    Palette = "palette",
    ArrowLeft = "arrow-left",
    ArrowRight = "arrow-right",
    Browsers = "browsers",
    Stack = "stack",
    ArrowUp = "arrow-up",
    ArrowsDownUp = "arrows-down-up",
    ArrowDown = "arrow-down",
    ArrowSquareOut = "arrow-square-out",
    Rectangle = "rectangle",
    Circle = "circle",
    ArrowUUpLeft = "arrow-u-up-left",
    TextAa = "text-aa",
    ChartBar = "chart-bar",
    HardDrives = "hard-drives",
    Slideshow = "slideshow",
    Lightning = "lightning",
    ToggleRight = "toggle-right",
    ArrowsSplit = "arrows-split",
    DotsThree = "dots-three",
    PushPin = "push-pin",
    PushPinSlash = "push-pin-slash",
    CaretLeft = "caret-left",
    Play = "play",
    Stop = "stop",
    CircleNotch = "circle-notch",
}

impl Icon {
    pub fn draw(self, size: f32, color: Rgba) -> Svg {
        let data = PACK.get(self.name()).map_or("", String::as_str);
        svg()
            .data(data.as_bytes())
            .size(px(size))
            .flex_none()
            .text_color(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_bundled_and_used() {
        for icon in Icon::ALL {
            assert!(PACK.contains_key(icon.name()), "{}", icon.name());
        }
        assert_eq!(PACK.len(), Icon::ALL.len());
    }
}
