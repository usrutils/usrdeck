#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
"""Writes assets/alarms: the alarm sounds, as Ogg Vorbis with one channel.

Usage: make-alarms.py [--wav DIR]
Needs numpy and ffmpeg with libvorbis. With --wav, the sounds are also written there as WAV.

Everything is computed here from sines, noise and strings of our own. There are no recordings, and
no melody or tone is taken from another program or device.

Sounds that loop are computed on a circle: what rings on at the end goes on at the start. All of
them start and end close to silence, so a file is also fine for a player that does not loop.
"""

import argparse
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np

RATE = 44100
FOLDER = Path(__file__).resolve().parent.parent / "assets" / "alarms"
# Of the loudest 0.4 seconds, in LUFS. The highest that all sounds can have without clipping.
LOUDNESS = -15.0
# Vorbis moves the peaks a little.
PEAK = 0.8


def time(seconds):
    return np.arange(round(seconds * RATE)) / RATE


def hertz(note):
    """69 is A with 440 Hz."""
    return 440 * 2 ** ((note - 69) / 12)


def rise(sound, seconds):
    count = min(len(sound), max(2, round(seconds * RATE)))
    sound[:count] *= 0.5 - 0.5 * np.cos(np.linspace(0, np.pi, count))
    return sound


def fall(sound, seconds):
    return rise(sound[::-1], seconds)[::-1]


def tone(seconds, pitch, phase=0.0):
    """A sine. The pitch may be a curve."""
    t = time(seconds)
    return np.sin(2 * np.pi * np.cumsum(np.broadcast_to(pitch, t.shape)) / RATE + phase)


def struck(pitch, seconds, partials, attack=0.002):
    """Something that is hit once. Partials are a factor of the pitch, a level and how long they
    ring, in seconds until they are at a third."""
    t = time(seconds)
    sound = np.zeros_like(t)
    for factor, level, ring in partials:
        if pitch * factor < 16000:
            sound += level * np.exp(-t / ring) * np.sin(2 * np.pi * pitch * factor * t)
    return fall(rise(sound, attack), 0.08)


def noise(random, seconds, low, high):
    """Noise between two pitches, with soft edges. It fits to its own start."""
    count = round(seconds * RATE)
    pitch = np.fft.rfftfreq(count, 1 / RATE)
    shape = 1 / (1 + (low / np.maximum(pitch, 1)) ** 4) / (1 + (pitch / high) ** 4)
    sound = np.fft.irfft(np.fft.rfft(random.standard_normal(count)) * shape, count)
    return sound / np.abs(sound).max()


def square(seconds, pitch, width=0.5, most=9000):
    """Only the overtones that fit, so nothing is mirrored back into the sound."""
    t = time(seconds)
    sound = np.zeros_like(t)
    for number in range(1, int(most / pitch) + 1):
        level = 2 / (number * np.pi) * np.sin(np.pi * number * width)
        sound += level * np.cos(2 * np.pi * pitch * number * t)
    return sound


def string(random, pitch, seconds, bright=0.5, ring=0.996):
    """A plucked string: a short noise that runs around and loses its edges."""
    length = RATE / pitch
    count = round(seconds * RATE)
    spectrum = np.fft.rfftfreq(count, 1 / RATE)
    burst = np.zeros(count)
    first = max(2, round(length))
    burst[:first] = random.uniform(-1, 1, first)
    burst[:first] -= burst[:first].mean()
    # A finger is soft, so the highest tones are missing.
    soft = 1 / (1 + (spectrum / 3200) ** 2)
    # The loop is a filter, so it can be computed at once and with a length between two samples.
    turn = np.exp(-2j * np.pi * spectrum / pitch)
    loss = ring * ((1 - bright / 2) + bright / 2 * np.cos(2 * np.pi * spectrum / RATE))
    # Far less than the end of the sound comes around to its start.
    sound = np.fft.irfft(np.fft.rfft(burst) * soft / (1 - loss * turn), count)
    return fall(rise(sound, 0.001), 0.3)


class Track:
    def __init__(self, seconds, loops=False):
        self.sound = np.zeros(round(seconds * RATE))
        self.loops = loops

    def add(self, start, sound, level=1.0):
        place = round(start * RATE)
        if self.loops:
            places = np.arange(place, place + len(sound)) % len(self.sound)
            np.add.at(self.sound, places, level * sound)
        else:
            part = self.sound[place:place + len(sound)]
            part += level * sound[:len(part)]
        return self


# Sounds that play once.

def bowl(random):
    """A metal bowl. Each partial is two that are almost the same, so it swings slowly."""
    partials = [(1, 1, 2.6), (1.004, 0.8, 2.6), (2.71, 0.5, 1.7), (2.718, 0.4, 1.7),
                (5.13, 0.2, 0.8), (5.15, 0.15, 0.8), (8.2, 0.05, 0.3)]
    return Track(6.5).add(0, struck(196, 6.5, partials, 0.02))


def glass(random):
    track = Track(3.2)
    partials = [(1, 1, 0.45), (2.32, 0.35, 0.25), (4.25, 0.12, 0.1)]
    for start, note, level in [(0, 88, 1), (0.28, 95, 0.8), (0.56, 93, 0.9), (1.12, 100, 0.6)]:
        track.add(start, struck(hertz(note), 2.0, partials), level)
    return track


def chimes(random):
    """Metal tubes in the wind."""
    track = Track(6)
    partials = [(1, 1, 1.1), (2.76, 0.6, 0.6), (5.4, 0.25, 0.25), (8.9, 0.08, 0.1)]
    start = 0.0
    for note in random.permutation([74, 76, 79, 81, 83, 86, 88, 76, 81, 74, 83]):
        track.add(start, struck(hertz(note), 3.2, partials), random.uniform(0.5, 1))
        start += random.uniform(0.1, 0.42)
    return track


def harp(random):
    track = Track(4.5)
    for number, note in enumerate([48, 55, 60, 62, 67, 69, 72, 74, 79, 81, 84]):
        track.add(number * 0.085, string(random, hertz(note), 3.2, 0.5, 0.997), 0.7)
    return track.add(1.25, string(random, hertz(60), 3.2)).add(1.25, string(random, hertz(76), 3.2))


def kalimba(random):
    """Metal tongues on wood: a clean tone, a short high one, and a knock."""
    track = Track(3.8)
    partials = [(1, 1, 0.5), (2, 0.08, 0.3), (5.9, 0.22, 0.06), (10.5, 0.06, 0.03)]
    notes = [(0, 65), (0.2, 72), (0.4, 69), (0.8, 76), (1.0, 72), (1.4, 77), (1.4, 65), (1.9, 81)]
    for start, note in notes:
        track.add(start, struck(hertz(note), 1.8, partials))
        track.add(start, struck(180, 0.1, [(1, 0.3, 0.015)]))
    return track


def music_box(random):
    """A small tune in three, on short metal teeth."""
    track = Track(5.4)
    partials = [(1, 1, 0.55), (3.01, 0.3, 0.22), (6.1, 0.16, 0.08), (9.7, 0.05, 0.04)]
    tune = [(0, 91), (1, 88), (2, 84), (3, 86), (4, 89), (5, 93), (6, 91), (8, 86), (9, 84),
            (0, 72), (3, 77), (6, 79), (9, 72)]
    for beat, note in tune:
        track.add(beat * 0.36, struck(hertz(note), 1.9, partials), 1 if note > 80 else 0.7)
    return track


def bell(random):
    """A large bell of a tower: its lowest tones are a hum, an octave and a small third."""
    partials = [(0.5, 0.55, 2.2), (1, 0.8, 1.6), (1.19, 0.65, 1.2), (1.5, 0.35, 0.9), (2, 0.9, 1.0),
                (2.52, 0.3, 0.5), (3.01, 0.25, 0.4), (4.17, 0.2, 0.25), (5.43, 0.1, 0.15)]
    track = Track(6)
    for start in (0, 1.6):
        track.add(start, struck(415, 4.4, partials))
    return track


def gong(random):
    """Deep, and brighter only after the hit."""
    t = time(6.5)
    sound = np.zeros_like(t)
    for _ in range(60):
        pitch = 70 * random.uniform(1, 5) ** 1.6
        late = min(pitch / 2500, 0.35)
        swell = 1 - np.exp(-t / (0.01 + late))
        level = random.uniform(0.3, 1) * (70 / pitch) ** 0.45
        phase = random.uniform(0, 2 * np.pi)
        sound += level * swell * np.exp(-t / (2.0 * (70 / pitch) ** 0.35)) * tone(6.5, pitch, phase)
    sound += 3 * np.exp(-t / 1.8) * tone(6.5, 73)
    return Track(6.5).add(0, fall(rise(sound, 0.004), 1.2))


def arcade(random):
    """Up in small steps, like a game of the eighties."""
    track = Track(1.9)
    for number, note in enumerate([60, 66, 63, 69, 66, 72, 69, 75, 78]):
        part = square(0.085, hertz(note), 0.25)
        track.add(number * 0.09, fall(rise(part, 0.002), 0.01))
    for number in range(8):
        part = square(0.055, hertz(84 if number % 2 else 81), 0.25)
        track.add(0.85 + number * 0.06, fall(rise(part, 0.002), 0.01), 0.95 ** (number * 2))
    return track.add(1.33, fall(square(0.45, hertz(84), 0.25), 0.42), 0.6)


def buzzer(random):
    """The one of a kitchen timer."""
    track = Track(2.6)
    for start, length in [(0, 0.55), (0.75, 0.55), (1.5, 1.0)]:
        part = square(length, 118, 0.5, 5000) + 0.7 * square(length, 121.5, 0.3, 4000)
        part *= 1 + 0.4 * square(length, 59, 0.5, 600)
        track.add(start, fall(rise(part, 0.008), 0.03))
    return track


# Sounds that loop.

def glow(random):
    """A soft chord that breathes."""
    length = 8.0
    t = time(length)
    breath = np.sin(np.pi * t / length) ** 1.5
    sound = np.zeros_like(t)
    for note, level in [(50, 1), (57, 0.8), (62, 0.7), (66, 0.6), (69, 0.45), (76, 0.25)]:
        for shift in (-0.35, 0, 0.35):
            pitch = hertz(note) + shift
            for number, part in [(1, 1), (2, 0.25), (3, 0.08)]:
                phase = random.uniform(0, 2 * np.pi)
                sound += level * part * breath ** number * tone(length, pitch * number, phase)
    return Track(length, True).add(0, sound)


def waves(random):
    """The sea: two waves, each brighter when it breaks."""
    track = Track(9, True)
    for start, length, level in [(0, 5.4, 1), (4.3, 5.6, 0.85)]:
        t = time(length) / length
        swell = np.sin(np.pi * t ** 0.75) ** 2
        low = noise(random, length, 90, 500)
        high = noise(random, length, 900, 5500)
        track.add(start, swell * low + 0.8 * swell ** 3 * high, level)
    return track


def droplets(random):
    """Water in a cave. A drop goes up in pitch while its bubble closes."""
    track = Track(4, True)
    drops = [(0.0, 620), (0.45, 940), (0.62, 1250), (1.4, 700), (2.0, 1100), (2.2, 820),
             (2.95, 1400), (3.3, 560)]
    for start, pitch in drops:
        t = time(0.22)
        drop = np.exp(-t / 0.045) * tone(0.22, pitch * (1 + 1.6 * (t / 0.22) ** 1.2))
        drop = fall(rise(drop, 0.003), 0.03)
        for echo, level in [(0, 1), (0.13, 0.28), (0.21, 0.16), (0.34, 0.09)]:
            track.add(start + echo, drop, level)
    return track


def marimba(random):
    """Wooden bars with an even beat."""
    track = Track(3.2, True)
    partials = [(1, 1, 0.2), (3.93, 0.3, 0.06), (9.6, 0.1, 0.02)]
    beats = [(0, 57), (1, 64), (2, 69), (3, 64), (4, 71), (6, 69), (7, 64),
             (8, 55), (9, 62), (10, 67), (11, 62), (12, 71), (14, 67)]
    for beat, note in beats:
        track.add(beat * 0.2, struck(hertz(note), 0.9, partials), 1.1 if beat % 8 == 0 else 0.9)
    return track


def birds(random):
    """Two small birds that answer each other."""
    track = Track(4.8, True)

    def call(start, base, level, shape):
        for number, (reach, length) in enumerate(shape):
            t = time(length) / length
            pitch = base * (1 + reach * np.sin(np.pi * t)) * (1 + 0.03 * np.sin(2 * np.pi * 38 * t * length))
            chirp = np.sin(np.pi * t) ** 0.8 * tone(length, pitch)
            track.add(start + number * 0.135, chirp + 0.12 * chirp ** 2, level)

    call(0.0, 2700, 1, [(0.35, 0.1), (0.35, 0.1), (0.5, 0.12)])
    call(1.0, 3600, 0.7, [(-0.25, 0.08), (-0.25, 0.08), (-0.25, 0.08), (-0.3, 0.09), (0.2, 0.13)])
    call(2.4, 2700, 1, [(0.35, 0.1), (-0.2, 0.12), (0.5, 0.12), (0.5, 0.12)])
    call(3.5, 3900, 0.6, [(0.2, 0.07), (-0.25, 0.08), (0.2, 0.07), (-0.25, 0.08)])
    return track


def wood(random):
    """Two wooden blocks, ticking faster than a clock."""
    track = Track(2, True)
    for number in range(8):
        pitch = 1050 if number % 2 == 0 else 780
        block = struck(pitch, 0.25, [(1, 1, 0.035), (1.51, 0.6, 0.022), (2.7, 0.25, 0.01)], 0.001)
        knock = fall(noise(random, 0.02, 700, 5000), 0.018)
        track.add(number * 0.25, block, 1 if number % 4 == 0 else 0.8)
        track.add(number * 0.25, knock, 0.25)
    return track


def beeps(random):
    """A digital watch: short, high and even."""
    track = Track(1.6, True)
    for start in (0, 0.14, 0.28, 0.8, 0.94, 1.08):
        beep = tone(0.075, 2430) + 0.3 * tone(0.075, 2430 * 3)
        track.add(start, fall(rise(beep, 0.003), 0.004))
    return track


def clock(random):
    """A clock with two bells on top and a hammer between them, and a rest after each ring."""
    track = Track(2.4, True)
    partials = [(1, 1, 0.12), (1.48, 0.7, 0.1), (2.31, 0.6, 0.07), (3.42, 0.45, 0.05),
                (4.9, 0.25, 0.03)]
    for number in range(38):
        start = number * 0.042 + random.uniform(0, 0.002)
        pitch = 1510 if number % 2 == 0 else 1695
        track.add(start, struck(pitch, 0.6, partials, 0.001), random.uniform(0.8, 1))
        track.add(start, fall(noise(random, 0.012, 1500, 9000), 0.01), 0.3)
    return track


def pulse(random):
    """A deep synthesizer that opens and gets faster."""
    track = Track(3, True)
    starts = [0, 0.5, 1, 1.25, 1.5, 1.75, 2, 2.125, 2.25, 2.375, 2.5, 2.625, 2.75, 2.875]
    for number, start in enumerate(starts):
        length = 0.4 if start < 1 else 0.22 if start < 2 else 0.115
        note = hertz(45 if number % 4 else 48)
        part = np.zeros_like(time(length))
        open_to = 700 + 260 * number
        for overtone in range(1, 40):
            pitch = note * overtone
            part += tone(length, pitch) / overtone / (1 + (pitch / open_to) ** 4)
        t = time(length)
        track.add(start, fall(rise(part * np.exp(-t / (length * 0.6)), 0.004), 0.03))
    return track


def siren(random):
    """Sweeps up twice and hammers at the top."""
    track = Track(2.4, True)
    for start in (0, 0.8):
        t = time(0.72) / 0.72
        pitch = 520 * 2.9 ** (t ** 1.3)
        sweep = sum(tone(0.72, pitch * number) / number ** 1.2 for number in range(1, 8))
        track.add(start, fall(rise(sweep, 0.015), 0.04))
    for number in range(6):
        part = square(0.09, 1480 if number % 2 else 1180, 0.4)
        track.add(1.62 + number * 0.12, fall(rise(part, 0.003), 0.008), 1.2)
    return track


# From calm to urgent.
SOUNDS = [glow, waves, bowl, chimes, harp, kalimba, music_box, marimba, droplets, birds, glass,
          bell, gong, wood, arcade, beeps, pulse, clock, buzzer, siren]


def heard(sound, loops):
    """Loudness of each 0.4 seconds in LUFS, as in ITU-R BS.1770."""
    if loops:
        sound = np.concatenate([sound, sound])
    count = len(sound)
    z = np.exp(-2j * np.pi * np.fft.rfftfreq(count))

    def stage(pitch, quality, gain):
        k = np.tan(np.pi * pitch / RATE)
        if gain is None:
            under = 1 + k / quality + k * k
            return (1 - 2 * z + z * z) / (1 + 2 * (k * k - 1) / under * z
                + (1 - k / quality + k * k) / under * z * z)
        high = 10 ** (gain / 20)
        middle = high ** 0.4996667741545416
        under = 1 + k / quality + k * k
        top = ((high + middle * k / quality + k * k) + 2 * (k * k - high) * z
            + (high - middle * k / quality + k * k) * z * z) / under
        return top / (1 + 2 * (k * k - 1) / under * z + (1 - k / quality + k * k) / under * z * z)
    shape = stage(1681.974450955533, 0.7071752369554196, 3.999843853973347)
    shape = shape * stage(38.13547087602444, 0.5003270373238773, None)
    power = np.fft.irfft(np.fft.rfft(sound) * shape, count) ** 2
    window = round(0.4 * RATE)
    total = np.concatenate([[0], np.cumsum(np.pad(power, (0, max(0, window - count))))])
    means = (total[window:] - total[:-window]) / window
    return -0.691 + 10 * np.log10(np.maximum(means[::441], 1e-12))


def finish(track):
    """The same loudness for all. What is above the peak is rounded off, not cut."""
    sound = track.sound - track.sound.mean()
    if not track.loops:
        sound = fall(sound, 0.25)
    for _ in range(12):
        sound = sound * 10 ** ((LOUDNESS - heard(sound, track.loops).max()) / 20)
        over = np.abs(sound) > PEAK / 2
        soft = PEAK / 2 + PEAK / 2 * np.tanh((np.abs(sound) - PEAK / 2) / (PEAK / 2))
        sound = np.where(over, np.sign(sound) * soft, sound)
    return sound


def write(path, sound):
    with wave.open(str(path), "wb") as file:
        file.setparams((1, 2, RATE, 0, "NONE", ""))
        file.writeframes((np.clip(sound, -1, 1) * 32767).round().astype("<i2").tobytes())


def main():
    options = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    options.add_argument("--wav", type=Path)
    wav = options.parse_args().wav
    FOLDER.mkdir(parents=True, exist_ok=True)
    whole = 0
    with tempfile.TemporaryDirectory() as folder:
        for number, make in enumerate(SOUNDS):
            name = make.__name__.replace("_", "-")
            # Each has its own, so a change to one leaves the others as they are.
            track = make(np.random.default_rng(sum(name.encode())))
            sound = finish(track)
            source = Path(folder, f"{name}.wav")
            write(source, sound)
            if wav:
                write(wav / f"{name}.wav", sound)
            target = FOLDER / f"{name}.ogg"
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", source, "-map_metadata", "-1",
                "-fflags", "+bitexact", "-flags", "+bitexact", "-serial_offset", str(number),
                "-c:a", "libvorbis", "-q:a", "3", target], check=True)
            size = target.stat().st_size
            whole += size
            kind = "loops" if track.loops else "once"
            print(f"{name:10} {kind:5} {len(sound) / RATE:4.1f} s {size:6} bytes, "
                f"peak {np.abs(sound).max():.2f}, {heard(sound, track.loops).max():.1f} LUFS, "
                f"ends at {abs(sound[0]):.3f} and {abs(sound[-1]):.3f}")
    print(f"{len(SOUNDS)} sounds, {whole} bytes")


if __name__ == "__main__":
    sys.exit(main())
