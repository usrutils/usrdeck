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
    | { name: "change-brightness"; by: number };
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

  interface Api {
    readonly place: "key" | "dial" | "strip";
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
    readonly plugins: Record<string, Plugin>;
  }
}

declare const usrdeck: Usrdeck.Api;
