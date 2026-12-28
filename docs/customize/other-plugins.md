<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Plugins made for other apps

usrdeck can run plugins that were made for the Stream Deck app. They are folders with the ending `.sdPlugin`. Not every plugin works, because some need Windows, macOS or parts of Elgato's app.

usrdeck is not made, approved or supported by Elgato. If a plugin does not work here, please ask usrdeck and not its author or Elgato.

## Install one

Get the plugin from its author, for example from the releases of its project. It is a file that ends in `.streamDeckPlugin`. Open **Settings > Plugins** and press **Install…**, or drop the file on the window of usrdeck. usrdeck shows the name, the version and the author, and asks before it installs anything. If you have an older version, the new one replaces it, and your keys keep their settings.

In a terminal it is:

```sh
usrdeckctl plugin install NAME.streamDeckPlugin
```

If the plugin needs something that your computer does not have, such as Node.js, the question already says it.

usrdeck puts the plugin into the [plugin folder](../reference/settings.md#folders). `usrdeckctl plugin install` also takes the folder of a plugin that another program on your computer has already. The name of the folder has to end in `.sdPlugin`. If you copy a folder there yourself, press **Reload**. **Open folder** beside it opens the plugin folder. **Remove…** next to a plugin deletes it with its folder. Its keys stay, but do nothing until you install it again.

The license of a plugin decides whether you may use it outside of the Stream Deck app. Some licenses do not allow it. usrdeck cannot check that for you.

A plugin runs with the rights of your user, like any program you start. Install only what you trust.

## What works

| Plugin | Needs |
|---|---|
| JavaScript for Node.js | Node.js. usrdeck uses the one of your system |
| HTML | WebKitGTK on Linux, the WebView2 Runtime on Windows |
| A program for Linux | Linux. The manifest names it in `CodePaths` or `CodePathLin`, as for OpenDeck |
| A program for Windows | Windows. On Linux it needs Wine, and many of them work only partly |
| A program for macOS | Does not work |

Titles, pictures, states, settings, dials and the layouts of the touch strip are supported. "Open settings…" shows the settings page of a plugin in a window of its own. On Linux it needs WebKitGTK. On Windows it needs the WebView2 Runtime from Microsoft, which is a part of Windows 11 and of most computers with Windows 10. If it is missing, usrdeck says so.

A dial action becomes a widget on the [touch strip](../guide/touch-strip.md). Its layout is made for 200 × 100 pixels.

## What does not work

- **[Protected plugins](#protected).** This is most of what is new in Elgato's Marketplace.
- **Elgato's own actions** that are part of its app.
- **Downloads from the Marketplace.** usrdeck has no store and does not connect to Elgato.

## Protected plugins { #protected }

A protected plugin is encrypted, so that only the Stream Deck app can run it. usrdeck does not run these plugins and does not get around the protection. It tells you when you install one, and does not install it. It knows them by their files, which are not readable. A file that is damaged can look the same.

[Elgato's documentation](https://docs.elgato.com/streamdeck/sdk/introduction/distribution) calls this DRM. It says that Elgato's tool for making plugins turns it on by default since version 1.6. So expect that a current plugin from the Marketplace does not run here. Plugins that their authors give out themselves, for example on GitHub, are often not protected.

Wave Link is one example. usrdeck has no actions of its own for it. Elgato has a plugin for Wave Link in its Marketplace, which nobody has tried with usrdeck. If it is protected, it does not run here. It also needs Wave Link on the same computer, and Wave Link does not exist for Linux.

## For authors

A plugin runs on Linux without changes if it is written in JavaScript and does not call programs of Windows or macOS. For a compiled program, add one of these to the manifest:

```json
{
  "CodePaths": {
    "x86_64-unknown-linux-gnu": "bin/plugin-x86_64",
    "aarch64-unknown-linux-gnu": "bin/plugin-aarch64"
  }
}
```

These keys are not from Elgato's documentation. A [native plugin](plugins.md) can use the whole touch strip and needs no SDK.
