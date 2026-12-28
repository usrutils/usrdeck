// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

// Types of the `usrdeck` object in the widget Custom and in HTML widgets.
// Put this file next to your script and start the script with:
//   /// <reference path="usrdeck.d.ts" />

declare namespace Usrdeck {
  interface Device {
    id: string;
    name: string;
    /** From 0 to 1. */
    level: number;
    muted: boolean;
    is_default: boolean;
  }
  interface Sound {
    outputs: Device[];
    inputs: Device[];
  }
  interface Player {
    player: string;
    title: string;
    artist: string;
    album: string;
    is_playing: boolean;
    /** Seconds. */
    position: number;
    /** Seconds. */
    length: number;
    /** From 0 to 1. */
    volume: number | null;
    /** A `data:` address. */
    cover: string | null;
  }
  interface System {
    /** Percent. */
    cpu: number | null;
    /** Percent. */
    memory: number | null;
    /** Bytes. */
    memory_used: number | null;
    /** Bytes. */
    memory_all: number | null;
    /** Degrees Celsius. */
    temperature: number | null;
    /** Percent. The five values of the graphics card are `null` if it does not report them. */
    gpu: number | null;
    /** Percent. */
    vram: number | null;
    /** Bytes. */
    vram_used: number | null;
    /** Bytes. */
    vram_all: number | null;
    /** Degrees Celsius. */
    gpu_temperature: number | null;
    /** Bytes per second. */
    download: number | null;
    /** Bytes per second. */
    upload: number | null;
  }
  interface Look {
    /** `#rrggbb` */
    accent: string;
    /** `null` is the font that comes with usrdeck. */
    font: string | null;
    units: { temperature: string; distance: string; data: string };
    /** Such as `de-DE`. */
    locale: string;
  }
  interface Profile {
    id: string;
    name: string;
    pages: { id: string; name: string; parent: string | null }[];
  }
  interface Point {
    x: number;
    y: number;
  }
  type Command =
    | { name: "next-page" | "previous-page" }
    | { name: "page" | "profile"; id: string }
    | { name: "brightness"; value: number }
    | { name: "change-brightness"; by: number }
    | { name: "standby"; is_on: boolean }
    /** Needs `actions`. */
    | { name: "routine"; id: string };

  /** Why a routine runs. Started by hand, `when` and `trigger` are `null`. */
  interface RoutineEvent {
    when: string | null;
    /** The id of the trigger. */
    trigger: string | null;
    /** The serial number of the deck. */
    deck: string | null;
    /** What the event was about, or `null`, also when the routine may not know it. */
    data: any;
  }
  /** A place on the deck, counted from 0. The strip is in pixels. */
  type Spot =
    | { key: number }
    | { dial: number }
    | { x: number; width: number; dials?: number[] }
    | { background: true };
  /** `null` takes one away. */
  interface ItemLook {
    title?: string | null;
    icon?: string | null;
    color?: string | null;
    icon_color?: string | null;
    background?: string | null;
    accent?: string | null;
    font?: string | null;
    effect?: string | null;
    hide_title?: boolean | null;
  }
  interface ShownItem {
    spot: Spot;
    id: string;
    action: string;
    look: ItemLook;
  }
  type Input =
    | { input: "key-down" | "key-up"; key: number }
    | { input: "dial-turn"; dial: number; steps: number }
    | { input: "dial-down" | "dial-up"; dial: number }
    | { input: "tap"; x: number; y: number; long: boolean }
    | { input: "swipe"; from: [number, number]; to: [number, number] };

  interface Events {
    settings: any;
    size: { width: number; height: number };
    keydown: {};
    keyup: {};
    turn: { dial: number; steps: number; pressed: boolean };
    dialdown: { dial: number };
    dialup: { dial: number };
    tap: { x: number; y: number; long: boolean };
    swipe: { from: Point; to: Point };
    system: System;
    player: Player | null;
    sound: Sound;
    look: Look;
    deck: any;
    input: any;
    profiles: any;
  }

  /** Functions of a plugin have the names from its manifest. */
  type Plugin = {
    on(event: string, run: (value: any) => void): () => void;
  } & Record<string, (value?: any) => Promise<any>>;

  interface SpotifyState {
    title: string;
    artist: string;
    album: string;
    is_playing: boolean;
    /** Seconds. */
    position: number;
    /** Seconds. */
    length: number;
    /** From 0 to 1. */
    volume: number | null;
    shuffle: boolean;
    repeat: "off" | "all" | "one";
  }
  /** Needs `plugin:spotify`. */
  interface Spotify {
    /** `null` when the app is not running. */
    state(): Promise<SpotifyState | null>;
    /** A `data:` address. */
    cover(): Promise<string | null>;
    play(): Promise<null>;
    pause(): Promise<null>;
    toggle(): Promise<null>;
    next(): Promise<null>;
    previous(): Promise<null>;
    /** Seconds from the start. */
    seek(to: number): Promise<null>;
    shuffle(on: boolean): Promise<null>;
    repeat(what: "off" | "all" | "one"): Promise<null>;
    /** From 0 to 1. */
    volume(level: number): Promise<null>;
    on(event: "change", run: (state: SpotifyState | null) => void): () => void;
  }

  /** Needs `plugin:tidal`. It has the same functions. */
  type Tidal = Spotify;

  interface OpenXLRState {
    channels: {
      id: string;
      name: string;
      volume: number;
      /** How much of it goes into each mix, by the id of the mix. */
      mixes: Record<string, number>;
      /** Ids of mixes. */
      muted_in: string[];
    }[];
    mixes: { id: string; name: string; volume: number; muted: boolean; is_heard: boolean }[];
    output: {
      volume: number;
      muted: boolean;
      devices: { id: string; name: string; is_on: boolean }[];
    };
    clips: { id: string; name: string; is_ready: boolean; is_playing: boolean }[];
  }
  /** Needs `plugin:openxlr`. All volumes go from 0 to 1. */
  interface OpenXLR {
    /** `null` when OpenXLR is not running. */
    state(): Promise<OpenXLRState | null>;
    /** Left and right, by id. */
    levels(): Promise<{
      channels: Record<string, [number, number]>;
      mixes: Record<string, [number, number]>;
    }>;
    /** Without `mix`, `muted` is for the mix that the user hears. */
    set_channel(change: { id: string; mix?: string; volume?: number; muted?: boolean }): Promise<null>;
    set_mix(change: { id: string; volume?: number; muted?: boolean }): Promise<null>;
    set_output(change: { volume?: number; muted?: boolean; devices?: string[] }): Promise<null>;
    play_clip(id: string): Promise<null>;
    release_clip(id: string): Promise<null>;
    stop_clips(): Promise<null>;
    on(event: "change", run: (state: OpenXLRState | null) => void): () => void;
  }

  interface DiscordState {
    connected: boolean;
    /** Why it is not connected, for people. */
    problem: string | null;
    muted: boolean | null;
    deafened: boolean | null;
    channel: {
      id: string;
      name: string;
      people: {
        name: string;
        is_me: boolean;
        muted: boolean;
        deafened: boolean;
        /** `null` unless somebody listens to `change`. */
        speaks: boolean | null;
      }[];
    } | null;
  }
  /** Needs `plugin:discord`. It shows the names of people in the call, so be careful with them. */
  interface Discord {
    state(): Promise<DiscordState>;
    mute(on: boolean): Promise<null>;
    deafen(on: boolean): Promise<null>;
    /** The id of a voice channel. `move` leaves another one for it. */
    join(channel: string | { id: string; move?: boolean }): Promise<null>;
    leave(): Promise<null>;
    on(event: "change", run: (state: DiscordState) => void): () => void;
  }

  /** In °C, mm and km/h. `code` is a WMO weather code. */
  interface WeatherNow {
    /** Seconds since 1970. */
    updated: number;
    temperature: number;
    feels_like: number | null;
    high: number | null;
    low: number | null;
    /** Of today, in percent. */
    rain_chance: number | null;
    rain: number | null;
    wind: number | null;
    code: number;
    is_day: boolean;
  }
  interface WeatherHour {
    /** Seconds since 1970. */
    time: number;
    temperature: number;
    rain_chance: number | null;
    rain: number | null;
    code: number;
    is_day: boolean;
  }
  interface WeatherDay {
    /** 0 is today at the place. */
    in_days: number;
    high: number;
    low: number;
    rain_chance: number | null;
    rain: number | null;
    code: number;
  }
  /** Needs `plugin:weather`. Name Open-Meteo.com where you show the data. */
  interface Weather {
    now(): Promise<WeatherNow>;
    hours(): Promise<WeatherHour[]>;
    days(): Promise<WeatherDay[]>;
    on(event: "change", run: (now: WeatherNow) => void): () => void;
  }

  interface Api {
    readonly place: "key" | "dial" | "strip" | "condition" | "routine";
    /** Only in the script of a routine, `null` elsewhere. */
    readonly event: RoutineEvent | null;
    /** Pixels of the deck. */
    readonly width: number;
    readonly height: number;
    readonly settings: any;
    /** Saves them in the profile. It cannot change the code or its permissions. */
    setSettings(settings: unknown): void;
    /** Shows for a moment that it worked. */
    done(): void;
    /** Shows for a moment that it did not work. */
    fail(message: string): void;
    /** Only in a condition: whether it is true, or `null` if that is unknown, and why. */
    answer(value: boolean | null, why?: string): void;
    /** The function that comes back ends it. */
    on<Name extends keyof Events>(name: Name, run: (event: Events[Name]) => void): () => void;

    look(): Promise<Look>;
    /** The SVG text of an icon, such as `ph-bold:heart`. */
    icon(name: string): Promise<string>;
    /** Stays on this computer, 1 MiB for each item. */
    readonly storage: {
      /** `null` if there is nothing. */
      get(key: string): Promise<any>;
      set(key: string, value: unknown): Promise<null>;
      delete(key: string): Promise<null>;
      keys(): Promise<string[]>;
      clear(): Promise<null>;
    };

    /** Needs `system`. */
    system(): Promise<System>;
    /** Needs `player`. */
    readonly player: {
      get(): Promise<Player | null>;
      toggle(): Promise<null>;
      next(): Promise<null>;
      previous(): Promise<null>;
      /** Seconds from the start. */
      seek(to: number): Promise<null>;
    };
    /** Needs `sound`. */
    readonly sound: {
      get(): Promise<Sound>;
      /** Without `id` it is the usual output. */
      set(change: { id?: string; level?: number; muted?: boolean }): Promise<null>;
    };
    /** Needs `notify`. */
    notify(title: string, text?: string): Promise<null>;
    /** Needs `open`. */
    open(address: string): Promise<null>;
    /** Needs `commands`. Starts a program without a shell and does not wait for it. */
    run(program: string, ...parts: unknown[]): Promise<null>;
    /** Needs `actions`. Starts another routine and does not wait for it. */
    runRoutine(id: string): Promise<null>;
    /** Needs `commands`. */
    runAction(action: string, settings?: object): Promise<null>;
    /** Needs `deck`, and `input` needs `actions`. */
    readonly deck: {
      status(): Promise<any>;
      list(): Promise<any[]>;
      pages(): Promise<Profile[]>;
      command(command: Command): Promise<null>;
      openPage(id: string): Promise<null>;
      openProfile(id: string): Promise<null>;
      nextPage(): Promise<null>;
      previousPage(): Promise<null>;
      input(input: Input): Promise<null>;

      // Only in the script of a routine. The changes are only for now, see `keep`.
      /** What is on the deck, without settings. */
      items(): Promise<ShownItem[]>;
      /** Changes how something looks. */
      look(spot: Spot, look: ItemLook): Promise<null>;
      /** Takes something away. */
      clear(spot: Spot): Promise<null>;
      /** Puts something there. Needs `commands`. */
      put(spot: Spot, item: { action: string; settings?: object; look?: ItemLook }): Promise<null>;
      /** Takes all changes back. */
      restore(): Promise<null>;
      /** Saves the changes in the profile. Needs `profiles`. */
      keep(): Promise<null>;

      /** In percent. */
      brightness(value: number): Promise<null>;
      standby(on: boolean): Promise<null>;
    };
    /** Needs `profiles`. */
    readonly profiles: {
      list(): Promise<any[]>;
      save(profile: object): Promise<null>;
      delete(id: string): Promise<null>;
      settings(): Promise<any>;
      saveSettings(settings: object): Promise<null>;
    };
    /** Needs `network:<server>`. Works like `fetch`, also with servers that do not allow pages. */
    fetch(address: string | URL, options?: RequestInit): Promise<Response>;
    /** `usrdeck.plugins.lights.set(…)` needs `plugin:lights`. */
    readonly plugins: {
      readonly spotify: Spotify;
      readonly tidal: Tidal;
      readonly openxlr: OpenXLR;
      readonly discord: Discord;
      readonly weather: Weather;
    } & Record<string, Plugin>;
  }
}

declare const usrdeck: Usrdeck.Api;
