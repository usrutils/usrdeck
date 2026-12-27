// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! The pictures and icon packs of the user. They are files, so this works without the daemon.

use serde_json::{Value, json};
use usrdeck_pictures::packs::{self, Pack};
use usrdeck_pictures::{Picture, Store};

use crate::cli::{Cli, IconsCommand, PictureCommand};
use crate::{Problem, print};

fn picture_json(picture: &Picture) -> Value {
    json!({
        "name": picture.name, "original": picture.original,
        "width": picture.width, "height": picture.height, "size": picture.size,
        "added": picture.added, "used": picture.used,
    })
}

fn kib(size: u64) -> String {
    format!("{} KiB", size.div_ceil(1024))
}

pub fn picture(cli: &Cli, command: &PictureCommand) -> Result<(), Problem> {
    let store = Store::default();
    match command {
        PictureCommand::Add { file } => {
            let name = store.add_file(file)?;
            print(cli, &json!({ "name": name }), &name)
        }
        PictureCommand::List => {
            let all = store.all()?;
            let lines = all.iter().map(|picture| {
                let Picture { width, height, .. } = picture;
                let size = kib(picture.size);
                let line = format!("{}  {width} x {height}, {size}", picture.name);
                format!("{line}  {}", picture.original)
                    .trim_end()
                    .to_owned()
            });
            let text = lines.collect::<Vec<_>>().join("\n");
            print(cli, &all.iter().map(picture_json).collect(), &text)
        }
        PictureCommand::Clean { yes } => {
            let (count, size) = if *yes {
                let removed = store.remove_unused([])?;
                (removed.count, removed.size)
            } else {
                let unused = store.unused([])?;
                (
                    unused.len(),
                    unused.iter().map(|picture| picture.size).sum(),
                )
            };
            let what = format!("{count} unused pictures, {}", kib(size));
            let text = match (count, yes) {
                (0, _) => "All pictures are used.".into(),
                (_, true) => format!("Deleted {what}."),
                (_, false) => format!("{what}. Delete them with --yes."),
            };
            let value = json!({ "count": count, "size": size, "deleted": yes });
            print(cli, &value, &text)
        }
    }
}

fn pack_json(pack: &Pack) -> Value {
    let styles = pack.styles.iter();
    let styles: Vec<_> = styles
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect();
    json!({
        "family": pack.family, "name": pack.name, "author": pack.author,
        "license": pack.license, "url": pack.url, "icons": pack.icons, "styles": styles,
    })
}

/// True when the daemon has to read the packs again.
pub fn icons(cli: &Cli, command: &IconsCommand) -> Result<bool, Problem> {
    match command {
        IconsCommand::Add { source, replace } => {
            let added = packs::add(source, *replace).map_err(|problem| match problem {
                packs::Problem::Exists(_) => format!("{problem} Replace it with --replace."),
                problem => problem.to_string(),
            })?;
            let mut value = pack_json(&added.pack);
            value["notes"] = json!(added.notes);
            let heading = format!("{}: {} icons", added.pack.family, added.pack.icons);
            let lines = [heading].into_iter().chain(added.notes);
            print(cli, &value, &lines.collect::<Vec<_>>().join("\n"))?;
            Ok(true)
        }
        IconsCommand::Remove { family } => {
            packs::remove(family)?;
            print(cli, &json!({ "ok": true }), "")?;
            Ok(true)
        }
        IconsCommand::List => {
            let own = packs::own();
            let lines = own.iter().map(|pack| {
                let ids: Vec<_> = pack.styles.iter().map(|(id, _)| id.as_str()).collect();
                let (family, name) = (&pack.family, &pack.name);
                let (icons, ids) = (pack.icons, ids.join(", "));
                format!("{family}  {name}, {icons} icons: {ids}")
            });
            let text = lines.collect::<Vec<_>>().join("\n");
            print(cli, &own.iter().map(pack_json).collect(), &text)?;
            Ok(false)
        }
        IconsCommand::Find { pack, search } => {
            let names = usrdeck_render::icon_names(pack, search.as_deref().unwrap_or_default());
            let names: Vec<_> = names.iter().map(|name| full(pack, name)).collect();
            print(cli, &json!(names), &names.join("\n"))?;
            Ok(false)
        }
    }
}

fn full(pack: &str, name: &str) -> String {
    match name.contains(':') {
        true => name.into(),
        false => format!("{pack}:{name}"),
    }
}
