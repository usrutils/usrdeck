<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Discord

usrdeck can mute you in Discord, change volumes and show who is in your voice channel. It talks to the Discord app on your computer. Discord in a browser does not work.

| Action | |
|---|---|
| Voice channel | A widget with the channel, the people in it and who speaks. Tap the icons at the right to mute or deafen yourself. A dial changes the call volume |
| Mute | Turns your microphone in Discord off and on. While you are deafened it is off, and a press turns on both the microphone and the sound |
| Deafen | Turns the sound of the call off and on |
| Microphone volume | Turn for the volume in Discord, press to mute |
| Call volume | Turn for the volume in Discord, up to 200 %, press to deafen |
| Volume of a person | How loud you hear somebody in your channel. Nobody else hears the change |
| Push to talk | Changes between push to talk and voice activity. Set the key for it in Discord |
| Join a channel | Goes into a voice channel that you choose |
| Leave the channel | Ends the call for you |
| Share screen | Starts and stops your screen share. Discord asks what you want to share. You have to [turn it on](#sharing) first |
| Camera | Turns your camera off and on. You have to [turn it on](#sharing) first |

The settings for names, progress and colors above 100 % are the same as for [other levels](levels.md#look). The hold menu of the widget is off at first. When you turn it on, it has buttons for mute and leave.

## Make an application { #application }

Discord lets a program control the voice settings only with an application that is registered there. Until Discord has approved an application, only its owner and up to 50 people whom the owner invited as testers can use it. usrdeck has no approved application, so you make one for yourself.

1. Open the [Discord Developer Portal](https://discord.com/developers/applications) and sign in with the account that you use in the Discord app.
2. Create a new application. The name is up to you. You see it when you sign in, so choose one that you recognize, such as "My deck".
3. Open the page **OAuth2** of the application and switch on **Public Client**. Without it you would have to sign in again after some days.
4. On the same page, add `http://127.0.0.1` as a redirect and save.
5. Go back to the page **General Information** and copy the **Application ID** there. Leave the client secret alone: usrdeck never asks for it.
6. In usrdeck, open the settings of the Discord plugin, enter the Application ID and press **Connect**.
7. Discord opens a window that says what the application may do. Confirm it.

!!! note "About the redirect"

    Discord's documentation does not say if a sign-in inside of the app needs a redirect. usrdeck first tries without it, and names this address only if Discord asks for one. Nothing has to run at the address.

The window in Discord opens only when you press **Connect**, never by itself.

## Muted from the deck

!!! warning "You can be heard again when usrdeck ends"

    Discord puts your voice settings back to what they were as soon as the program that changed them disconnects. If you muted yourself from the deck and `usrdeckd` then stops, crashes or restarts after an update, **you are no longer muted**.

    The same happens when you sign out or remove the plugin. If it matters, mute yourself in Discord too.

usrdeck does what it can about this:

- It stays connected when you change to a page without Discord.
- It shows only what Discord reports, not what you pressed. If you mute yourself in Discord, the deck shows that too.
- Without a connection, every item says "Not connected" instead of the last state.

When usrdeck connects again, Discord can bring back the settings that usrdeck had made before. Look at the deck or at Discord before you speak.

Discord also lets only one program change the voice settings at a time. After usrdeck has changed one, other programs that use the same way cannot change them until usrdeck disconnects. The other way around, usrdeck shows an error when another program was first.

## Screen share and camera { #sharing }

The actions **Share screen** and **Camera** need more permissions than the rest, so they are off at first.

1. Open the settings of the Discord plugin and turn on **Screen share and camera**.
2. Press **Connect** and confirm the window in Discord once more. usrdeck connects again for this, so a mute from the deck ends.

!!! warning "Discord does not document this"

    The commands for it are not in Discord's documentation. They are known from what other people found out, and nobody has tested them with usrdeck and the real Discord yet. They may not work with your version, and Discord may take them away at any time.

If Discord does not give the permissions, usrdeck says so and goes on with your old sign-in. Turn the switch off again, and everything is as before.

Both only work while you are in a voice channel. The deck shows "On" or "Off" when Discord has reported it. Discord reports changes, so after a connection the deck can say "State unknown" until the first one. A press works then too: it turns around whatever is true, so look at Discord if it matters.

usrdeck cannot choose the window for you, and it does not see your screen or your camera.

## Join a channel

The list has the voice channels of your servers while Discord is connected. If you are in another channel, a press does nothing but show an error. Turn on **Leave the other channel** if a press should move you.

## In your own widgets

A page in the widget Custom, an [HTML widget](../customize/html-widgets.md) or a plugin can use Discord with the permission `plugin:discord`.

!!! warning "A page sees the names of people"

    With `plugin:discord` a page sees who is in your call and who speaks. If you also allow it `network:…`, it can send that to the server named there. Think of the others in the call before you allow both.

```js
const { discord } = usrdeck.plugins;
const show = (state) => (text.textContent = state.connected ? (state.muted ? "Muted" : "On") : state.problem);
show(await discord.state());
discord.on("change", show);
```

| | |
|---|---|
| `state()` | `connected`, `problem` as a text, `muted`, `deafened`, and `channel` with `id`, `name` and `people`. `null` stands for something that Discord has not told |
| `mute(true)`, `deafen(true)` | `false` turns it off again. `muted` is also true while you are deafened, and `mute(false)` ends both |
| `join(id)` | Goes into a voice channel. `join({ id, move: true })` leaves another one for it. In Discord, turn on the developer mode to copy the id of a channel |
| `leave()` | |
| `on("change", run)` | Gets the state after a change |

Each of the `people` has `name`, `is_me`, `muted`, `deafened` and `speaks`. `speaks` is `null` unless a page listens to `change` or the widget Voice channel is shown.

Pages never get your sign-in, the Application ID or the ids of people, and they cannot sign you in or out. What is said under [Muted from the deck](#muted-from-the-deck) counts for them too.

## What is saved

- Your sign-in is in `discord.json` in the [state folder](../reference/settings.md). Only your user can read the file. It is not in profiles, exports, logs, crash reports or the output of `usrdeckctl`.
- Profiles have the number of the channel or person that you chose, not the name.
- The names of the channels and people that you chose are in `discord-names.json` next to it, so items have a name while Discord is closed. usrdeck does not save or log any other names.

usrdeck asks Discord for the permissions `rpc`, `rpc.voice.read` and `rpc.voice.write`. That covers the list of your servers and channels, and your voice settings. usrdeck does not read messages.

With **Screen share and camera** on, it also asks for `rpc.screenshare.read`, `rpc.screenshare.write`, `rpc.video.read` and `rpc.video.write`. Discord then tells usrdeck the name of the program that you share. usrdeck does not show, save or log it. When you turn the switch off, usrdeck no longer uses these permissions, but the sign-in keeps them until you sign out.

**Sign out** deletes both files and ends the sign-in at Discord. If Discord cannot be reached at that moment, usrdeck says so. Then remove the application in the settings of Discord, under Authorized Apps.

## When it does not work

| usrdeck says | |
|---|---|
| Discord is not running | Start the Discord app. usrdeck finds the usual packages, Flatpak and Snap, and tries again by itself |
| Discord does not know this Application ID | Compare the number with the one in the Developer Portal |
| The sign-in was not confirmed in Discord | The window was closed, or your account is neither the owner nor a tester of the application |
| Switch on Public Client for your application | See step 3 above, then press **Connect** |
| Discord did not allow screen share and camera | Discord refused the permissions, or the window was closed. The rest works. Press **Connect** to try again, or turn the switch off |
| Turn on in the settings of Discord, or "Not turned on" on a key | See [Screen share and camera](#sharing) |
| This version of Discord does not offer this | Discord has no command for the screen share or the camera, or has removed it |
| Discord refused this. Maybe another app controls it | Close other programs that control Discord, such as another program for a deck |

usrdeck is not made, approved or supported by Discord. Discord is a trademark of its owner. See [License and trademarks](../project/license.md#trademarks).
