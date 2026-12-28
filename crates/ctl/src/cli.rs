// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! What usrdeckctl understands.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::LazyLock;

use clap::builder::PossibleValue;
use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};
use usrdeck_convert::Format;
use usrdeck_core::action::Place;
use usrdeck_core::catalog::EntryKind;
use usrdeck_core::model;
use usrdeck_core::show::{ChangeKind, Runs};
use usrdeck_core::sky;
use usrdeck_core::span::WHOLE;

use crate::complete;
use crate::spot::Spot;

fn version() -> &'static str {
    static VERSION: LazyLock<String> =
        LazyLock::new(|| usrdeck_core::version::version(env!("CARGO_PKG_VERSION")));
    &VERSION
}

/// Controls the usrdeck daemon.
#[derive(Debug, Parser)]
#[command(
    name = "usrdeckctl",
    version = version(),
    disable_help_subcommand = true,
    after_help = "\
Profiles and pages can be given by name or id. Keys and dials count from 1, from the top left.

Exit codes:
  0  It worked
  1  It did not work, and the reason is on standard error
  2  The command was not understood
  3  usrdeckd is not running"
)]
pub struct Cli {
    /// Print JSON for other programs, also for errors
    #[arg(long, global = true)]
    pub json: bool,
    /// Another deck than the first one, by name or serial number
    #[arg(long, global = true, add = complete::decks())]
    pub deck: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the deck, the open profile and the brightness
    Status,
    /// List the decks, or show everything about one
    #[command(subcommand)]
    Deck(DeckCommand),
    /// List, show, switch and change profiles
    #[command(subcommand)]
    Profile(ProfileCommand),
    /// List, switch and change pages
    #[command(subcommand)]
    Page(PageCommand),
    /// Put actions on keys, dials and the touch strip, and change them
    #[command(subcommand, after_help = PLACES)]
    Item(ItemCommand),
    /// List the actions that can be on the deck, and show their settings
    #[command(subcommand)]
    Action(ActionCommand),
    /// Places of the deck that take turns in showing several things
    #[command(subcommand)]
    Slideshow(SlideshowCommand),
    /// Switch and change the slides of a slideshow
    #[command(subcommand)]
    Slide(SlideCommand),
    /// Make a soundboard with files or the sounds of a plugin, and change it
    #[command(subcommand)]
    Soundboard(SoundboardCommand),
    /// Show which places depend on conditions, and why they show what they show
    #[command(subcommand)]
    Condition(ConditionCommand),
    /// Add, list and clean up your own pictures
    #[command(subcommand)]
    Picture(PictureCommand),
    /// Add and remove icon packs, and find icons
    #[command(subcommand)]
    Icons(IconsCommand),
    /// List the fonts for looks and settings
    Fonts,
    /// Show or change the settings of the daemon
    #[command(subcommand)]
    Settings(SettingsCommand),
    /// Show the time over the deck now, as the setting "time_signal" does before an hour
    ShowTime,
    /// Show on the deck for 5 seconds what it shows while usrdeck is closed, as the
    /// settings "closed" say. A press, turn or touch ends it earlier
    ShowClosed,
    /// Show an example of a notification on the deck, or list the apps that sent one
    #[command(subcommand)]
    Notification(NotificationCommand),
    /// Let it snow or rain over the deck for some seconds, to try it out. The settings "snow" say
    /// when it snows by itself
    ShowFall {
        #[arg(value_enum)]
        what: Fall,
    },
    /// Darken the deck now, wake it, or ask whether it is in standby. The settings
    /// "standby" say what it shows then
    Standby {
        #[arg(value_enum, default_value_t = Standby::Status)]
        what: Standby,
    },
    /// Show how the deck was used. It counts only when the setting "statistics" is on
    #[command(subcommand)]
    Statistics(StatisticsCommand),
    /// Show or change the brightness
    Brightness {
        /// Percent, or a change such as +10 or -10
        #[arg(allow_hyphen_values = true, value_parser = brightness)]
        value: Option<Brightness>,
    },
    /// Press and release a key
    Press {
        #[arg(value_parser = clap::value_parser!(u8).range(1..))]
        key: u8,
        /// Press this dial instead of a key
        #[arg(long)]
        dial: bool,
        /// How long to hold it, in milliseconds
        #[arg(long, value_name = "MS", default_value_t = 50)]
        hold: u64,
    },
    /// Turn a dial
    Turn {
        #[arg(value_parser = clap::value_parser!(u8).range(1..))]
        dial: u8,
        /// Clockwise is positive
        #[arg(allow_negative_numbers = true)]
        steps: i32,
    },
    /// Tap on the touch strip
    Tap {
        /// Pixels from the left
        x: u32,
        /// Pixels from the top
        #[arg(default_value_t = 50)]
        y: u32,
        /// A long tap
        #[arg(long)]
        long: bool,
    },
    /// Swipe over the touch strip, from one place to another
    Swipe {
        /// Pixels from the left where it starts
        from: u32,
        /// Pixels from the left where it ends
        to: u32,
    },
    /// List, install and reload plugins, and remove or set up those that come with usrdeck
    #[command(subcommand)]
    Plugin(PluginCommand),
    /// Items with code of their own: show and change it, and allow what it may do
    #[command(subcommand, after_help = PLACES)]
    Code(CodeCommand),
    /// What usrdeck does by itself, at a time or when something happens
    #[command(subcommand)]
    Routine(RoutineCommand),
    /// Write a profile to a file
    Export {
        #[arg(add = complete::profiles())]
        profile: String,
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
        /// Guessed from the ending of the file when it is left out
        #[arg(long, short, value_enum)]
        format: Option<ExportFormat>,
        /// Also put the sound files of the soundboard into it. Only for usrdeck
        #[arg(long)]
        with_sounds: bool,
    },
    /// Add the profiles of a file or folder: usrdeck, OpenDeck, mandoDeck or .streamDeckProfile
    Import {
        #[arg(value_hint = ValueHint::AnyPath)]
        path: PathBuf,
    },
    /// Print what happens until Ctrl+C
    Watch {
        /// With --json, also print the pictures as PNG in Base64
        #[arg(long)]
        pictures: bool,
    },
    /// List the crash reports of all usrdeck programs. This works without the daemon
    Crashes,
    /// Stop the daemon
    Quit,
    /// Try the deck for 20 seconds and print what helps with a problem, without anything private
    CheckDeck {
        /// Also save it in this file
        #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
        output: Option<std::path::PathBuf>,
    },
    /// Print the completions for a shell
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

const PLACES: &str = "\
Places are written like this:
  key3      The third key, from the top left
  dial2     The second dial
  strip200  The widget at 200 pixels from the left of the touch strip. A new widget starts there
  background
            Behind the whole strip
An id works too, wherever the item is. Extra actions and menu buttons have only an id.

Without --profile and --page it is the page that is open.";

#[derive(Debug, Subcommand)]
pub enum SoundboardCommand {
    /// Make one with all sounds in these files and folders
    #[command(after_help = "\
Without --to-page, --folder and --free it gets a profile of its own. Keys count from 1, from the top
left. The files stay where they are, unless there is --copy.")]
    Create(Box<CreateSoundboard>),
    /// List the soundboards of all profiles
    List,
    /// Put more sounds on the next free places. Those that are there already are left out
    Add {
        /// Its name or id
        soundboard: String,
        #[command(flatten)]
        sounds: Sounds,
    },
    /// Change how all of it looks, plays and turns its pages. What you have changed on a key
    /// yourself stays
    Change {
        /// Its name or id
        soundboard: String,
        #[command(flatten)]
        options: Box<SoundboardOptions>,
    },
}

#[derive(Args, Debug)]
pub struct CreateSoundboard {
    #[command(flatten)]
    pub sounds: Sounds,
    /// Of the soundboard, and of its profile if it gets one. Without it that of the first folder
    #[arg(long)]
    pub name: Option<String>,
    /// On new pages of a profile
    #[arg(long, conflicts_with_all = ["folder", "free"])]
    pub to_page: bool,
    /// In a folder, which is opened with this key
    #[arg(long, value_name = "KEY", conflicts_with = "free",
          value_parser = clap::value_parser!(u8).range(1..))]
    pub folder: Option<u8>,
    /// On the free keys of a page
    #[arg(long)]
    pub free: bool,
    /// Another profile than the open one, for --to-page, --folder and --free
    #[arg(long, value_name = "PROFILE", add = complete::profiles())]
    pub profile: Option<String>,
    /// Another page than the open one, for --folder and --free
    #[arg(long, value_name = "PAGE", add = complete::pages())]
    pub page: Option<String>,
    #[command(flatten)]
    pub options: SoundboardOptions,
    /// Only say what would be made
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct Sounds {
    /// OGG Vorbis, MP3, FLAC and WAV files, or folders with them
    #[arg(value_hint = ValueHint::AnyPath, required_unless_present = "from")]
    pub paths: Vec<PathBuf>,
    /// All sounds of a plugin instead of files, such as openxlr
    #[arg(long, value_name = "PLUGIN", conflicts_with_all = ["paths", "copy"])]
    pub from: Option<String>,
    /// Copy the files into the data folder of usrdeck, so moving the originals breaks nothing
    #[arg(long)]
    pub copy: bool,
}

#[derive(Args, Clone, Debug, Default)]
pub struct SoundboardOptions {
    #[arg(long, value_enum)]
    pub order: Option<SoundOrder>,
    /// Each folder of files gets pages of its own
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, default_missing_value = "yes",
          value_parser = yes_or_no)]
    pub pages_by_folder: Option<bool>,
    /// The keys for sounds, such as 1,2,3,9, or "all"
    #[arg(long, value_name = "KEYS")]
    pub keys: Option<String>,
    /// Take the names from the title inside of the files
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, default_missing_value = "yes",
          value_parser = yes_or_no)]
    pub names_from_tags: Option<bool>,
    /// Behind all sounds: #rrggbb, "folder" for one color for each folder, or "none"
    #[arg(long)]
    pub color: Option<String>,
    /// Of sounds without a cover, such as ph-bold:music-note, or "none"
    #[arg(long)]
    pub icon: Option<String>,
    /// Show the covers that are inside of the files
    #[arg(long, value_name = "YES|NO", value_parser = yes_or_no)]
    pub covers: Option<bool>,
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, default_missing_value = "yes",
          value_parser = yes_or_no)]
    pub hide_titles: Option<bool>,
    /// What a press does while the sound plays
    #[arg(long, value_enum)]
    pub press: Option<SoundPress>,
    /// Percent, for all sounds
    #[arg(long, value_parser = clap::value_parser!(u8).range(..=100))]
    pub volume: Option<u8>,
    /// Another setting of "Play a sound" for all, such as fade_out=1.5
    #[arg(long, value_name = "NAME=VALUE")]
    pub set: Vec<String>,
    /// Play all about equally loud. This reads all files from start to end
    #[arg(long, value_name = "YES|NO", num_args = 0..=1, default_missing_value = "yes",
          value_parser = yes_or_no)]
    pub even: Option<bool>,
    /// No keys or dials that turn the pages
    #[arg(long, conflicts_with_all = ["previous", "next", "number", "back", "stop", "dial", "wrap"])]
    pub no_paging: bool,
    /// The key for the previous page, or "none"
    #[arg(long, value_name = "KEY", value_parser = position)]
    pub previous: Option<Position>,
    /// The key for the next page, or "none"
    #[arg(long, value_name = "KEY", value_parser = position)]
    pub next: Option<Position>,
    /// The key that shows the number of the page, or "none"
    #[arg(long, value_name = "KEY", value_parser = position)]
    pub number: Option<Position>,
    /// The key that leaves the folder, or "none"
    #[arg(long, value_name = "KEY", value_parser = position)]
    pub back: Option<Position>,
    /// The key that stops all sounds, or "none"
    #[arg(long, value_name = "KEY", value_parser = position)]
    pub stop: Option<Position>,
    /// The dial that turns the pages, or "none". The strip shows the number of the page there
    #[arg(long, value_name = "DIAL", value_parser = position)]
    pub dial: Option<Position>,
    /// Whether the first page comes after the last one
    #[arg(long, value_name = "YES|NO", value_parser = yes_or_no)]
    pub wrap: Option<bool>,
}

/// A key or dial, from 0. None: it is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position(pub Option<u8>);

fn position(text: &str) -> Result<Position, String> {
    if text == "none" {
        return Ok(Position(None));
    }
    let number = text.parse::<u8>().ok().filter(|number| *number > 0);
    let number = number.ok_or("a number from 1, or none")?;
    Ok(Position(Some(number - 1)))
}

fn yes_or_no(text: &str) -> Result<bool, String> {
    match text {
        "yes" | "true" => Ok(true),
        "no" | "false" => Ok(false),
        _ => Err("yes or no".into()),
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SoundOrder {
    Name,
    Folder,
    /// The newest first
    Date,
    /// As they were given
    Added,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SoundPress {
    /// Play it from the start
    Again,
    /// Stop it
    Stop,
    /// Play it once more on top
    OnTop,
    /// It plays only while the key is held
    Hold,
}

#[derive(Debug, Subcommand)]
pub enum PictureCommand {
    /// Keep a copy of a picture and print its name for looks and slides
    Add { file: PathBuf },
    /// List the pictures that usrdeck keeps
    List,
    /// Count the pictures that no profile uses. New ones stay for an hour
    Clean {
        /// Delete them
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum IconsCommand {
    /// Add a folder, a ZIP file or an Iconify set
    Add {
        source: PathBuf,
        /// If there is a pack with this name already
        #[arg(long)]
        replace: bool,
    },
    /// List the packs that you added
    List,
    /// Delete a pack that you added
    Remove {
        /// The first word of its line in the list
        family: String,
    },
    /// List the icons of a pack
    Find {
        /// Such as ph-bold
        pack: String,
        /// Only names with these words
        search: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DeckCommand {
    /// List the decks that are plugged in
    List,
    /// Show the size, the connection and the speed of the deck
    Info,
}

#[derive(Debug, Subcommand)]
pub enum ProfileCommand {
    /// List all profiles
    List,
    /// Show what is on the pages of a profile, or of the open one
    Show {
        #[arg(add = complete::profiles())]
        profile: Option<String>,
    },
    /// Open a profile
    Switch {
        #[arg(add = complete::profiles())]
        profile: String,
    },
    /// Add a profile with one empty page, and print its id
    New { name: String },
    /// Give a profile another name
    Rename {
        #[arg(add = complete::profiles())]
        profile: String,
        name: String,
    },
    /// Copy a profile with everything in it, and print the id of the copy
    Duplicate {
        #[arg(add = complete::profiles())]
        profile: String,
        /// The name of the copy
        name: Option<String>,
    },
    /// Delete a profile. The last one stays
    Delete {
        #[arg(add = complete::profiles())]
        profile: String,
    },
}

#[derive(Args, Debug, Default)]
pub struct InProfile {
    /// Another profile than the open one
    #[arg(long, value_name = "PROFILE", add = complete::profiles())]
    pub profile: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum PageCommand {
    /// List the pages
    List {
        #[command(flatten)]
        at: InProfile,
    },
    /// Open a page of the open profile
    Switch {
        #[arg(add = complete::pages())]
        page: String,
    },
    /// Open the next page. After the last one comes the first
    Next,
    /// Open the page before this one
    Previous,
    /// Go out of a folder, to the page that it is on
    Parent,
    /// Add an empty page, and print its id
    New {
        name: Option<String>,
        /// Make it a folder on this page
        #[arg(long = "in", value_name = "PAGE", add = complete::pages())]
        inside: Option<String>,
        #[command(flatten)]
        at: InProfile,
    },
    /// Give a page another name
    Rename {
        #[arg(add = complete::pages())]
        page: String,
        name: String,
        #[command(flatten)]
        at: InProfile,
    },
    /// Copy a page with everything on it, and print the id of the copy
    Duplicate {
        #[arg(add = complete::pages())]
        page: String,
        /// The name of the copy
        name: Option<String>,
        #[command(flatten)]
        at: InProfile,
    },
    /// Move a page to another position or folder
    Move {
        #[arg(add = complete::pages())]
        page: String,
        /// Among the pages next to it, from 1. Without it the page goes to the end
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        position: Option<u16>,
        /// Make it a folder on this page
        #[arg(long = "in", value_name = "PAGE", add = complete::pages(), conflicts_with = "out")]
        inside: Option<String>,
        /// Take it out of all folders
        #[arg(long)]
        out: bool,
        #[command(flatten)]
        at: InProfile,
    },
    /// Delete a page. The last one stays
    Delete {
        #[arg(add = complete::pages())]
        page: String,
        /// Also delete the folders on it
        #[arg(long)]
        with_folders: bool,
        #[command(flatten)]
        at: InProfile,
    },
}

#[derive(Args, Clone, Debug, Default)]
pub struct OnPage {
    /// Another profile than the open one
    #[arg(long, value_name = "PROFILE", add = complete::profiles())]
    pub profile: Option<String>,
    /// Another page than the open one
    #[arg(long, value_name = "PAGE", add = complete::pages(), conflicts_with = "pinned")]
    pub page: Option<String>,
    /// What is pinned to all pages
    #[arg(long)]
    pub pinned: bool,
}

/// Where a place such as `key3` is.
#[derive(Args, Clone, Debug, Default)]
pub struct Where {
    #[command(flatten)]
    pub page: OnPage,
    /// In a slideshow of the page
    #[arg(long, value_name = "SLIDESHOW", add = complete::slideshows(), requires = "slide")]
    pub slideshow: Option<String>,
    /// The number of the slide, from 1
    #[arg(long, value_name = "NUMBER", requires = "slideshow",
          value_parser = clap::value_parser!(u16).range(1..))]
    pub slide: Option<u16>,
}

/// Where a moved or copied item goes. Without all of this it stays on its page or slide.
#[derive(Args, Clone, Debug, Default)]
pub struct Target {
    /// To another page of the profile
    #[arg(long, value_name = "PAGE", add = complete::pages(), conflicts_with = "to_pinned")]
    pub to_page: Option<String>,
    /// Pin it to all pages
    #[arg(long)]
    pub to_pinned: bool,
    /// Into a slideshow
    #[arg(long, value_name = "SLIDESHOW", add = complete::slideshows(), requires = "to_slide")]
    pub to_slideshow: Option<String>,
    /// The number of the slide, from 1
    #[arg(long, value_name = "NUMBER", requires = "to_slideshow",
          value_parser = clap::value_parser!(u16).range(1..))]
    pub to_slide: Option<u16>,
}

/// How a new action is set up.
#[derive(Args, Clone, Debug, Default)]
pub struct New {
    /// Its settings, such as step=5. `action show` lists them
    #[arg(value_name = "NAME=VALUE", value_parser = pair, add = complete::fields())]
    pub settings: Vec<Pair>,
    /// Its look, such as title=Hello. Can be used several times
    #[arg(long, value_name = "NAME=VALUE", value_parser = pair, add = complete::looks())]
    pub look: Vec<Pair>,
    /// Take settings and actions that no running plugin has. Values are JSON or text
    #[arg(long)]
    pub unchecked: bool,
}

#[derive(Debug, Subcommand)]
pub enum ItemCommand {
    /// List what is on the page
    List {
        #[command(flatten)]
        at: Where,
    },
    /// Show one item with its settings, look, extra actions and menu
    Show {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[command(flatten)]
        at: Where,
    },
    /// Put an action on a key, a dial or the touch strip, and print its id
    Add {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        /// The id of an action, such as builtin/clock. `action list` lists them
        #[arg(add = complete::actions())]
        action: String,
        #[command(flatten)]
        new: New,
        /// Width on the strip
        #[arg(long, value_name = "PIXELS")]
        width: Option<u32>,
        #[command(flatten)]
        size: Size,
        /// The dials that belong to the widget, such as 1,2, or none. Without this it gets the
        /// free ones below it
        #[arg(long)]
        dials: Option<Numbers>,
        /// Take away what is there
        #[arg(long)]
        replace: bool,
        #[command(flatten)]
        at: Where,
    },
    /// Move an item. Two items change places
    Move {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        from: Spot,
        /// Such as key3, dial2 or strip200
        #[arg(add = complete::places())]
        to: Spot,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: Where,
    },
    /// Copy an item, and print the id of the copy
    Copy {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        from: Spot,
        /// Such as key3, dial2 or strip200
        #[arg(add = complete::places())]
        to: Spot,
        /// Take away what is there
        #[arg(long)]
        replace: bool,
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        at: Where,
    },
    /// Write what is on some places to a file, to pass it on
    ///
    /// Of a slideshow or a place with conditions it takes all of it, and of a folder also the pages
    /// inside. With --slideshow and --slide it is only the item on that slide.
    Export {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(required = true, add = complete::places())]
        places: Vec<Spot>,
        /// Such as clock.usrdeckitem
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
        /// What it is called for others. Without this it is the name of the file
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        at: Where,
    },
    /// Put what is in a file of `item export` on a page
    ///
    /// Several items keep their arrangement: the first key goes on the place, or the left edge of
    /// the widgets.
    Import {
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
        /// Such as key3, dial2 or strip200
        #[arg(add = complete::places())]
        place: Spot,
        /// Take away what is there
        #[arg(long)]
        replace: bool,
        #[command(flatten)]
        at: Where,
    },
    /// Take items off the deck
    Remove {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(required = true, add = complete::places())]
        places: Vec<Spot>,
        #[command(flatten)]
        at: Where,
    },
    /// Change settings, such as step=5. `action show` lists them
    Set {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[arg(value_name = "NAME=VALUE", value_parser = pair, add = complete::fields())]
        settings: Vec<Pair>,
        /// Put a setting back to its default. Can be used several times
        #[arg(long, value_name = "NAME")]
        reset: Vec<String>,
        /// Take settings that the action does not name. Values are JSON or text
        #[arg(long)]
        unchecked: bool,
        #[command(flatten)]
        at: Where,
    },
    /// Change the title, the icon and the colors, such as title=Hello
    ///
    /// The names are title, icon, color, icon-color, background, accent, font, effect and
    /// hide-title. An icon is pack:name, such as ph-bold:play, or a picture file. Colors are #rrggbb. Effects are off,
    /// ripple, glow, push and sparks.
    Look {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[arg(value_name = "NAME=VALUE", value_parser = pair, add = complete::looks())]
        looks: Vec<Pair>,
        /// Leave this to the action again. Can be used several times
        #[arg(long, value_name = "NAME")]
        reset: Vec<String>,
        #[command(flatten)]
        at: Where,
    },
    /// Change the size and the dials of a widget, or how many keys an item covers
    Resize {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        /// Left edge
        #[arg(long, value_name = "PIXELS")]
        x: Option<u32>,
        #[arg(long, value_name = "PIXELS")]
        width: Option<u32>,
        /// Such as 1,2, or none
        #[arg(long)]
        dials: Option<Numbers>,
        #[command(flatten)]
        size: Size,
        #[command(flatten)]
        at: Where,
    },
    /// Make a toggle of an item, and print the id of its slideshow
    ///
    /// The first slide is off and the second one is on, with the same action. `--slide 2` with
    /// the other commands changes the action or the look of on. Without a look of its own it has
    /// the accent color.
    Toggle {
        /// Such as key3 or strip200
        #[arg(add = complete::places())]
        place: Spot,
        /// Hold the action as long as the key, for example for a shortcut. A long press does not
        /// switch without the action then
        #[arg(long)]
        held: bool,
        #[command(flatten)]
        at: OnPage,
    },
    /// Switch a toggle on the open page without running its action
    Flip {
        /// Such as key3 or strip200
        #[arg(add = complete::places())]
        place: Spot,
    },
    /// Let a free dial control what is on a key, or a free key press a widget
    ///
    /// It works while nothing on the page has the dial or key itself. A key that only shows
    /// something counts as free.
    Link {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        /// Such as dial2 for what is on a key, or key5 for a widget
        #[arg(add = complete::places())]
        to: Spot,
        #[command(flatten)]
        at: Where,
    },
    /// Take the linked dial or key away from an item
    Unlink {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[command(flatten)]
        at: Where,
    },
    /// Own actions for pressing, turning, tapping and swiping
    #[command(subcommand)]
    Extra(ExtraCommand),
    /// The buttons that come up when somebody holds a finger on a widget
    #[command(subcommand)]
    Menu(MenuCommand),
}

#[derive(Debug, Subcommand)]
pub enum ExtraCommand {
    /// Add an action to a dial or widget, and print its id
    ///
    /// It replaces what the item itself does with this gesture. Several actions for one gesture
    /// all run. Change them later with `item set` and the id.
    Add {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        gesture: Gesture,
        /// The id of an action, such as builtin/clock. `action list` lists them
        #[arg(add = complete::actions())]
        action: String,
        #[command(flatten)]
        new: New,
        #[command(flatten)]
        at: Where,
    },
    /// Change the order of the actions for one gesture
    Move {
        id: String,
        /// From 1
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        position: u16,
    },
    /// Remove an extra action
    Remove { id: String },
}

#[derive(Debug, Subcommand)]
pub enum MenuCommand {
    /// Put an action on a button, and print its id. The button in the middle closes the menu
    ///
    /// Give it an icon and a title with --look, or later with `item look` and the id.
    Set {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        side: Side,
        /// The id of an action, such as builtin/clock. `action list` lists them
        #[arg(add = complete::actions())]
        action: String,
        #[command(flatten)]
        new: New,
        #[command(flatten)]
        at: Where,
    },
    /// Use the buttons that the action of the widget suggests
    Suggested {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[command(flatten)]
        at: Where,
    },
    /// Remove one button, or the whole menu
    Remove {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        side: Option<Side>,
        #[command(flatten)]
        at: Where,
    },
}

#[derive(Debug, Subcommand)]
pub enum ActionCommand {
    /// List all actions, or those with a text in their name, id or category
    List {
        search: Option<String>,
        /// Only those that fit there
        #[arg(long)]
        place: Option<Kind>,
    },
    /// Show the settings of an action and their values
    Show {
        /// The id of an action, such as builtin/clock. `action list` lists them
        #[arg(add = complete::actions())]
        action: String,
    },
}

/// What a slideshow is like.
#[derive(Args, Clone, Debug, Default)]
pub struct ShowOptions {
    /// Its keys, such as 1,2,5, or none
    #[arg(long)]
    pub keys: Option<Numbers>,
    /// Its part of the strip. A width of 0 is none
    #[arg(long, num_args = 2, value_names = ["X", "WIDTH"])]
    pub strip: Option<Vec<u32>>,
    /// Seconds until the next slide. With 0 it changes only by hand
    #[arg(long, value_name = "SECONDS")]
    pub every: Option<u32>,
    /// What goes to the next slide, such as press,tap. The items on it do not get it then
    #[arg(long, value_delimiter = ',', value_name = "GESTURES")]
    pub on: Option<Vec<ShowGesture>>,
    /// Whether that also runs the action of the open slide, as a toggle does
    #[arg(long, value_name = "HOW")]
    pub run: Option<RunName>,
    /// How one slide becomes the next
    #[arg(long)]
    pub change: Option<ChangeName>,
    /// How long that takes, in milliseconds
    #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u32).range(0..=2000))]
    pub ms: Option<u32>,
}

#[derive(Debug, Subcommand)]
pub enum SlideshowCommand {
    /// List the slideshows of the page
    List {
        #[command(flatten)]
        at: OnPage,
    },
    /// Show what is on the slides
    Show {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[command(flatten)]
        at: OnPage,
    },
    /// Make a slideshow, and print its id. What is in its places goes on the first slide
    New {
        name: Option<String>,
        #[command(flatten)]
        options: ShowOptions,
        /// How many slides it starts with
        #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u16).range(1..=100))]
        slides: u16,
        #[command(flatten)]
        at: OnPage,
    },
    /// Change a slideshow
    Set {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        options: ShowOptions,
        #[command(flatten)]
        at: OnPage,
    },
    /// Delete a slideshow with its slides
    Delete {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        /// Leave what is on this slide on the page
        #[arg(long, value_name = "SLIDE", value_parser = clap::value_parser!(u16).range(1..))]
        keep: Option<u16>,
        #[command(flatten)]
        at: OnPage,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConditionCommand {
    /// List the places of the page that depend on conditions
    List {
        #[command(flatten)]
        at: OnPage,
    },
    /// Show the conditions of a place, whether they are true, and what each shows
    Show {
        /// A place such as `key1`, or the name or id from the list
        place: String,
        #[command(flatten)]
        at: OnPage,
    },
    /// List the kinds of conditions there are
    Kinds {
        /// Only those with this in the name, category or id
        search: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum SlideCommand {
    /// Show the next slide on the deck, of one slideshow or of all on the open page
    Next {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: Option<String>,
    },
    /// Show the slide before this one
    Previous {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: Option<String>,
    },
    /// Show the slide with this number, from 1
    Switch {
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        slide: u32,
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: Option<String>,
    },
    /// Add a slide at the end
    New {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        /// One picture over all places of the slideshow
        #[arg(long, value_hint = ValueHint::FilePath)]
        picture: Option<PathBuf>,
        #[command(flatten)]
        at: OnPage,
    },
    /// Copy a slide. The copy comes after it
    Duplicate {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        slide: u16,
        #[command(flatten)]
        at: OnPage,
    },
    /// Move a slide to another position
    Move {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        slide: u16,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        position: u16,
        #[command(flatten)]
        at: OnPage,
    },
    /// Set how long a slide stays. Without a time it stays as long as the slideshow says
    Time {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        slide: u16,
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        seconds: Option<u32>,
        #[command(flatten)]
        at: OnPage,
    },
    /// Set the picture of a slide. Without a file it is taken away
    Picture {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        slide: u16,
        /// A file, or a name from `picture list`
        #[arg(value_hint = ValueHint::FilePath)]
        picture: Option<PathBuf>,
        #[command(flatten)]
        at: OnPage,
    },
    /// Delete a slide. The last one stays
    Delete {
        /// Its name or id
        #[arg(add = complete::slideshows())]
        slideshow: String,
        #[arg(value_parser = clap::value_parser!(u16).range(1..))]
        slide: u16,
        #[command(flatten)]
        at: OnPage,
    },
}

#[derive(Debug, Subcommand)]
pub enum NotificationCommand {
    /// Show an example now, also when the setting "notices.on" is off
    Try,
    /// List the apps that sent one since usrdeck started. "notices.without" leaves out some of them
    Apps,
}

#[derive(Debug, Subcommand)]
pub enum SettingsCommand {
    /// List all settings and their values
    List,
    /// Print one setting
    Get {
        #[arg(add = complete::settings())]
        name: String,
    },
    /// Change a setting. Switches take on and off
    Set {
        #[arg(add = complete::settings())]
        name: String,
        value: String,
    },
    /// Put a setting back to its default
    Reset {
        #[arg(add = complete::settings())]
        name: String,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Fall {
    Snow,
    Rain,
}

impl Fall {
    pub fn kind(self) -> sky::Kind {
        match self {
            Self::Snow => sky::Kind::Snow,
            Self::Rain => sky::Kind::Rain,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Standby {
    On,
    Off,
    Status,
}

#[derive(Debug, Subcommand)]
pub enum StatisticsCommand {
    /// Show the numbers of a year
    Show {
        /// Without it this year
        year: Option<i16>,
    },
    /// Delete the statistics of all years
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

#[derive(Debug, Args)]
pub struct ConsentOptions {
    /// Do not ask
    #[arg(long)]
    pub yes: bool,
    /// Together with --yes for programs and for other sources: you trust the author
    #[arg(long, requires = "yes")]
    pub trust: bool,
}

#[derive(Debug, Subcommand)]
pub enum SourceCommand {
    /// Show the address of the list
    Show,
    /// Use the list of somebody else. Nobody from usrutils has looked at what is there
    Set {
        /// Such as https://example.org/index.json
        #[arg(value_name = "URL")]
        address: String,
        /// Do not ask
        #[arg(long)]
        yes: bool,
    },
    /// Use the collection of usrutils again
    Reset,
}

#[derive(Debug, Subcommand)]
pub enum PluginCommand {
    /// List all plugins
    List,
    /// Stop all plugins and start the ones that are installed now
    Reload,
    /// Install a plugin from a folder, a ZIP file or a .streamDeckPlugin file, or a newer version
    /// of it. Shows what is in it and asks first
    Install {
        #[arg(value_name = "FILE")]
        path: PathBuf,
        #[command(flatten)]
        consent: ConsentOptions,
    },
    /// Show whether the plugin browser is on, or turn it on or off. While it is off, usrdeck loads
    /// nothing for it
    Browser { state: Option<OnOff> },
    /// List the plugins of the plugin browser
    Browse {
        /// Words that have to be in the name, the description, the author or the tags
        #[arg(long, value_name = "TEXT")]
        search: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long, value_parser = EntryKind::ALL.map(EntryKind::id))]
        kind: Option<String>,
    },
    /// Show everything about a plugin of the plugin browser
    Info { id: String },
    /// Install a plugin or icon pack from the plugin browser, or a newer version of it. Shows what
    /// it is and asks first
    Get {
        id: String,
        /// The new folder for code for the widget Custom. Without it one with the id as its name
        #[arg(long, value_name = "FOLDER")]
        out: Option<PathBuf>,
        #[command(flatten)]
        consent: ConsentOptions,
    },
    /// Show whether there are newer versions of what came from the plugin browser. Installs nothing
    Updates,
    /// Where the plugin browser has its list from
    Source {
        #[command(subcommand)]
        command: SourceCommand,
    },
    /// Show a plugin with its settings, its buttons and what it may do
    Show {
        #[arg(add = complete::plugins())]
        plugin: String,
    },
    /// Take away a plugin that comes with usrdeck or was made for another app, with its folder.
    /// Items of it stay, but do nothing
    Remove {
        #[arg(add = complete::plugins())]
        plugin: String,
        /// Do not ask when the plugin has a warning
        #[arg(long)]
        yes: bool,
    },
    /// Bring back a plugin that was removed, or its own files when they were changed. The changed
    /// folder is kept with the ending .old
    Add {
        #[arg(add = complete::plugins())]
        plugin: String,
    },
    /// Change settings of a plugin itself. `plugin show` lists them
    Set {
        #[arg(add = complete::plugins())]
        plugin: String,
        #[arg(value_name = "NAME=VALUE", required = true, value_parser = pair)]
        options: Vec<Pair>,
    },
    /// Press one of the buttons that `plugin show` lists
    Press {
        #[arg(add = complete::plugins())]
        plugin: String,
        button: String,
    },
    /// Allow a plugin what it asks for, or only a part of it
    Allow {
        #[arg(add = complete::plugins())]
        plugin: String,
        /// Such as system or network:example.org. Without it everything that it asks for
        only: Vec<String>,
        /// Do not ask
        #[arg(long)]
        yes: bool,
    },
    /// Take back everything that a plugin may do
    Forbid {
        #[arg(add = complete::plugins())]
        plugin: String,
    },
    /// Open the settings page that a plugin has for an item
    Settings {
        /// Such as key3, dial2, strip200, background or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[command(flatten)]
        at: Where,
    },
}

#[derive(Debug, Subcommand)]
pub enum CodeCommand {
    /// List code that needs permission, and what it may do
    List,
    /// Print the HTML, CSS or JavaScript of an item, or all of it
    Show {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[arg(value_enum)]
        part: Option<CodePart>,
        #[command(flatten)]
        at: Where,
    },
    /// Replace code with the content of files. - is the standard input
    Set {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[arg(long, value_name = "FILE", value_hint = ValueHint::FilePath)]
        html: Option<PathBuf>,
        #[arg(long, value_name = "FILE", value_hint = ValueHint::FilePath)]
        css: Option<PathBuf>,
        #[arg(long, value_name = "FILE", value_hint = ValueHint::FilePath)]
        js: Option<PathBuf>,
        /// What the code asks for, such as system,network:example.org, or none
        #[arg(long, value_delimiter = ',')]
        wants: Option<Vec<String>>,
        #[command(flatten)]
        at: Where,
    },
    /// Let the code run, with what it asks for or only a part of it
    Allow {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        /// Such as system or network:example.org. Without it everything that it asks for
        only: Vec<String>,
        /// Do not ask
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        at: Where,
    },
    /// Stop the code, until you allow it again
    Forbid {
        /// Such as key3, strip200 or an id
        #[arg(add = complete::places())]
        place: Spot,
        #[command(flatten)]
        at: Where,
    },
}

#[derive(Debug, Subcommand)]
pub enum RoutineCommand {
    /// List the routines, and why one does not run
    List,
    /// Show what starts a routine and what it does
    Show {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Run a routine once, also when it is off
    Run {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Stop a routine that runs now
    Stop {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Let a routine start by itself
    On {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Start a routine only by hand from now on
    Off {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Add a routine from a file as `show --json` prints it, or replace the one with its id. - is
    /// the standard input
    Save {
        #[arg(value_hint = ValueHint::FilePath)]
        file: PathBuf,
    },
    /// Print the JavaScript of a routine, or replace it
    Script {
        #[arg(add = complete::routines())]
        routine: String,
        /// The new script. - is the standard input
        #[arg(long, value_name = "FILE", value_hint = ValueHint::FilePath)]
        js: Option<PathBuf>,
        /// What the script asks for, such as deck,system, or none
        #[arg(long, value_delimiter = ',')]
        wants: Option<Vec<String>>,
    },
    /// Delete a routine
    Delete {
        #[arg(add = complete::routines())]
        routine: String,
    },
    /// Let the script of a routine run, with what it asks for or only a part of it
    Allow {
        #[arg(add = complete::routines())]
        routine: String,
        /// Such as deck or network:example.org. Without it everything that it asks for
        only: Vec<String>,
        /// Do not ask
        #[arg(long)]
        yes: bool,
    },
    /// Stop the script of a routine, until you allow it again
    Forbid {
        #[arg(add = complete::routines())]
        routine: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CodePart {
    Html,
    Css,
    Js,
}

impl CodePart {
    pub fn name(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Css => "css",
            Self::Js => "js",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Gesture {
    Press,
    /// Two presses of the key or the dial, or two taps
    PressTwice,
    Turn,
    /// Turning while the dial is held down
    TurnPressed,
    Tap,
    Swipe,
}

impl From<Gesture> for model::Gesture {
    fn from(gesture: Gesture) -> Self {
        match gesture {
            Gesture::Press => Self::Press,
            Gesture::PressTwice => Self::PressTwice,
            Gesture::Turn => Self::Turn,
            Gesture::TurnPressed => Self::TurnPressed,
            Gesture::Tap => Self::Tap,
            Gesture::Swipe => Self::Swipe,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RunName {
    /// A short press runs it, and a long one only goes to the next slide
    Short,
    /// It is held as long as the key
    Held,
    None,
}

impl From<RunName> for Runs {
    fn from(name: RunName) -> Self {
        match name {
            RunName::Short => Self::Short,
            RunName::Held => Self::Held,
            RunName::None => Self::No,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ShowGesture {
    /// Pressing the key, or the dial of the widget
    Press,
    /// A short tap on the strip
    Tap,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Kind {
    Key,
    Dial,
    Strip,
}

impl From<Kind> for Place {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Key => Self::Key,
            Kind::Dial => Self::Dial,
            Kind::Strip => Self::Strip,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeName(pub ChangeKind);

impl ChangeName {
    /// As in the profile files.
    pub fn name(self) -> &'static str {
        match self.0 {
            ChangeKind::None => "none",
            ChangeKind::Fade => "fade",
            ChangeKind::SlideLeft => "slide-left",
            ChangeKind::SlideRight => "slide-right",
            ChangeKind::SlideUp => "slide-up",
            ChangeKind::SlideDown => "slide-down",
            ChangeKind::Cover => "cover",
            ChangeKind::KeyByKey => "key-by-key",
            ChangeKind::Morph => "morph",
        }
    }
}

impl ValueEnum for ChangeName {
    fn value_variants<'a>() -> &'a [Self] {
        const ALL: [ChangeName; 9] = [
            ChangeName(ChangeKind::None),
            ChangeName(ChangeKind::Fade),
            ChangeName(ChangeKind::SlideLeft),
            ChangeName(ChangeKind::SlideRight),
            ChangeName(ChangeKind::SlideUp),
            ChangeName(ChangeKind::SlideDown),
            ChangeName(ChangeKind::Cover),
            ChangeName(ChangeKind::KeyByKey),
            ChangeName(ChangeKind::Morph),
        ];
        &ALL
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.name()))
    }
}

/// For actions that can cover several keys with one picture, such as the visualizer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Args)]
pub struct Size {
    /// Keys next to each other that it covers, or `all` up to the end of the row
    #[arg(long, value_name = "KEYS", value_parser = count)]
    pub columns: Option<u8>,
    /// Rows of keys that it covers, or `all` down to the last one
    #[arg(long, value_name = "KEYS", value_parser = count)]
    pub rows: Option<u8>,
}

fn count(text: &str) -> Result<u8, String> {
    if text == "all" {
        return Ok(WHOLE);
    }
    let count = text.parse().ok();
    let count = count.filter(|count| (1..=WHOLE).contains(count));
    count.ok_or_else(|| "use a number from 1, or all".into())
}

/// Numbers of keys or dials. In here they count from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbers(pub Vec<u8>);

impl FromStr for Numbers {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if text == "none" {
            return Ok(Self(Vec::new()));
        }
        let number = |part: &str| part.trim().parse::<u8>().ok()?.checked_sub(1);
        let numbers: Option<Vec<_>> = text.split(',').map(number).collect();
        let mut numbers = numbers.ok_or("use numbers from 1 such as 1,2, or none")?;
        numbers.sort_unstable();
        numbers.dedup();
        Ok(Self(numbers))
    }
}

/// `name=value`
pub type Pair = (String, String);

fn pair(text: &str) -> Result<Pair, String> {
    let (name, value) = text.split_once('=').ok_or("write it as NAME=VALUE")?;
    Ok((name.trim().into(), value.into()))
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportFormat(pub Format);

impl ValueEnum for ExportFormat {
    fn value_variants<'a>() -> &'a [Self] {
        const ALL: [ExportFormat; 4] = [
            ExportFormat(Format::Usrdeck),
            ExportFormat(Format::OpenDeck),
            ExportFormat(Format::MandoDeck),
            ExportFormat(Format::Elgato),
        ];
        &ALL
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.0.id()).help(self.0.name()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brightness {
    Set(u8),
    Change(i8),
}

fn brightness(text: &str) -> Result<Brightness, String> {
    let wrong = || "use a number from 0 to 100, or a change such as +10".to_owned();
    let text = text.strip_suffix('%').unwrap_or(text);
    let number: i8 = text.parse().map_err(|_| wrong())?;
    if !(-100..=100).contains(&number) {
        return Err(wrong());
    }
    Ok(if text.starts_with(['+', '-']) {
        Brightness::Change(number)
    } else {
        Brightness::Set(number.unsigned_abs())
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_commands_fit_together() {
        Cli::command().debug_assert();
        assert_eq!(ExportFormat::value_variants().len(), Format::ALL.len());
    }

    #[test]
    fn reads_brightness() {
        assert_eq!(brightness("40"), Ok(Brightness::Set(40)));
        assert_eq!(brightness("100%"), Ok(Brightness::Set(100)));
        assert_eq!(brightness("+5"), Ok(Brightness::Change(5)));
        assert_eq!(brightness("-10"), Ok(Brightness::Change(-10)));
        for wrong in ["101", "x", "", "-101"] {
            assert!(brightness(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn takes_negative_numbers() {
        let read = |args: &[&str]| Cli::try_parse_from([&["usrdeckctl"], args].concat());
        assert!(matches!(
            read(&["turn", "2", "-3"]).unwrap().command,
            Command::Turn { dial: 2, steps: -3 }
        ));
        assert!(matches!(
            read(&["brightness", "-10"]).unwrap().command,
            Command::Brightness {
                value: Some(Brightness::Change(-10))
            }
        ));
        assert!(read(&["status", "--json"]).unwrap().json);
        assert!(read(&["press", "0"]).is_err());
        assert!(read(&["item", "set", "key1", "step"]).is_err());
        assert!(read(&["item", "list", "--slide", "1"]).is_err());
    }

    #[test]
    fn reads_numbers() {
        assert_eq!("2,1,2".parse(), Ok(Numbers(vec![0, 1])));
        assert_eq!("none".parse(), Ok(Numbers(vec![])));
        for wrong in ["", "0", "1,,2", "1-2"] {
            assert!(wrong.parse::<Numbers>().is_err(), "{wrong}");
        }
    }
}
