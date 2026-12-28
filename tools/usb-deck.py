#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
"""A deck on USB that does not exist, for tests in a virtual machine.

QEMU shows it to the guest as a real USB device, through the usbredir protocol. So the driver, the
library and usrdeckd of the guest are tested as they are, also on Windows. It draws what the guest
sends as the deck would, and complains about everything that a real one could refuse.

    tools/usb-deck.py --model plus-xl --folder target/deck

waits at target/deck/usb.sock for QEMU, which needs its module for usb-redir:

    -device qemu-xhci -chardev socket,id=deck,path=target/deck/usb.sock,reconnect-ms=500
    -device usb-redir,chardev=deck,id=deck

or, while it runs, with `chardev-add` and `device_add` over QMP. Several decks can be there, each with
a folder of its own.

Commands come from the standard input or from another terminal. Keys and dials count from 1:

    tools/usb-deck.py --folder target/deck --send key 1

    key N [MS]          press and release a key         key-down N, key-up N
    dial N [MS]         press and release a dial        dial-down N, dial-up N
    turn N STEPS        less than 0 is to the left
    tap X Y, hold X Y   touch the strip, short or long
    swipe X Y X2 Y2
    plug, unplug        the cable
    picture [FILE]      save the whole deck as PNG      keys [FOLDER]: each key and the strip
    status              what the guest did, as JSON
    problems            everything that was wrong
    clear               forget the counters and problems
    quit

The numbers are from https://docs.elgato.com/streamdeck/hid/ and the layout of the USB descriptors
is the one of a Stream Deck +. Nobody published those of the + XL, so it has the same ones here.
"""

import argparse
import io
import json
import queue
import socket
import struct
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageDraw

VENDOR = 0x0FD9
INPUT, OUTPUT, FEATURE = 512, 1024, 32


@dataclass(frozen=True)
class Model:
    name: str
    product: int
    columns: int
    rows: int
    key: int
    dials: int
    screen: tuple
    strip: tuple
    strip_at: tuple
    lefts: tuple
    tops: tuple
    # How much the guest has to turn pictures to the left before it sends them.
    turned: int
    tap_length: int
    release: int = 0x0130

    @property
    def keys(self):
        return self.columns * self.rows


def places(start, size, gaps):
    result = [start]
    for gap in gaps:
        result.append(result[-1] + size + gap)
    return tuple(result)


MODELS = {
    "plus": Model(
        name="Stream Deck Plus", product=0x0084, columns=4, rows=2, key=120, dials=4,
        screen=(800, 480), strip=(800, 100), strip_at=(0, 380),
        lefts=places(13, 120, [99] * 3), tops=places(12, 120, [40]),
        turned=0, tap_length=0x0A,
    ),
    "plus-xl": Model(
        name="Stream Deck + XL", product=0x00C6, columns=9, rows=4, key=112, dials=6,
        screen=(1280, 800), strip=(1200, 100), strip_at=(40, 674),
        lefts=places(11, 112, [31, 32] * 4), tops=places(32, 112, [32, 30, 32]),
        turned=90, tap_length=0x10,
    ),
}


def report_descriptor():
    """One report in, one out, and features with 31 bytes each."""
    def values(count):
        return bytes([0x0A, 0x00, 0xFF, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x96]) + struct.pack("<H", count)

    result = bytes([0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01])
    result += values(OUTPUT - 1) + bytes([0x85, 0x02, 0x91, 0x02])
    result += values(INPUT - 1) + bytes([0x85, 0x01, 0x81, 0x02])
    for report in (3, 7, 5, 4, 6, 8, 9, 10, 11, 12):
        result += values(FEATURE - 1) + bytes([0x85, report, 0xB1, 0x04])
    return result + b"\xc0"


class Deck:
    """What is behind the cable."""

    def __init__(self, model, serial):
        self.model, self.serial = model, serial
        self.lock = threading.RLock()
        self.keys, self.dials = [0] * model.keys, [0] * model.dials
        self.screen = Image.new("RGB", model.screen)
        self.changed = 0.0
        self.clear()
        self.logo()

    def clear(self):
        with self.lock:
            self.count = {
                "keys": 0, "strips": 0, "parts": 0, "bytes": 0, "resets": 0, "features_read": 0,
            }
            self.brightness = None
            self.problems = []
            self.drawn = set()
            self.pending = {}

    def problem(self, text):
        with self.lock:
            if len(self.problems) < 1000:
                self.problems.append(text)
        print(f"wrong: {text}", flush=True)

    def logo(self):
        self.screen.paste((40, 40, 44), (0, 0, *self.model.screen))
        ImageDraw.Draw(self.screen).text((20, 20), "the logo of the deck", fill="white")
        self.changed = time.monotonic()

    def key_box(self, key):
        model = self.model
        left, top = model.lefts[key % model.columns], model.tops[key // model.columns]
        return left, top, left + model.key, top + model.key

    # Input

    def report(self, command, payload, length=None):
        data = struct.pack("<BBH", 1, command, len(payload) if length is None else length) + payload
        return data.ljust(INPUT, b"\0")

    def key(self, key, down):
        self.keys[key] = int(down)
        return self.report(0, bytes(self.keys))

    def dial(self, dial, down):
        self.dials[dial] = int(down)
        return self.report(3, b"\0" + bytes(self.dials))

    def turn(self, dial, steps):
        payload = [0] * self.model.dials
        payload[dial] = steps
        return self.report(3, struct.pack(f"<B{len(payload)}b", 1, *payload))

    def touch(self, kind, *places):
        length = {1: self.model.tap_length, 2: 0x0A, 3: 0x0E}[kind]
        return self.report(2, struct.pack(f"<BB{len(places)}H", kind, 0, *places), length)

    # Feature reports

    def get_feature(self, report):
        self.count["features_read"] += 1
        model = self.model
        if report in (4, 5, 7):
            data = bytes([report, 12]) + struct.pack("<I", 0x12345678) + b"1.00.000"
        elif report == 6:
            data = bytes([report, len(self.serial)]) + self.serial.encode()
        elif report == 8:
            data = struct.pack(
                "<BBBHHHHBBBBBB", report, model.rows, model.columns, model.key, model.key,
                *model.screen, 24, 0, 0, 0, 0, 0,
            )
        elif report == 10:
            data = struct.pack("<BBi", report, 4, 7200)
        elif report in (3, 9, 11, 12):
            data = bytes([report])
        else:
            self.problem(f"feature report {report} was asked for, which it does not have")
            return None
        return data.ljust(FEATURE, b"\0")

    def set_feature(self, report, data):
        if report != 3 or len(data) != FEATURE or data[0] != report:
            self.problem(f"feature report {report} with {len(data)} bytes: {data[:8].hex(' ')}")
            return
        command = data[1]
        with self.lock:
            if command == 2:
                self.count["resets"] += 1
                self.logo()
            elif command == 5:
                self.screen.paste(tuple(data[2:5]), (0, 0, *self.model.screen))
            elif command == 6 and data[2] < self.model.keys:
                self.screen.paste(tuple(data[3:6]), self.key_box(data[2]))
            elif command == 8 and data[2] <= 100:
                self.brightness = data[2]
            elif command != 13:
                self.problem(f"unknown feature command: {data[:8].hex(' ')}")
            self.changed = time.monotonic()

    # Pictures

    def output(self, data):
        with self.lock:
            self.count["bytes"] += len(data)
            if len(data) != OUTPUT:
                self.problem(f"an output report with {len(data)} bytes and not {OUTPUT}")
                return
            if data[0] != 2:
                self.problem(f"output report {data[0]}")
                return
            command = data[1]
            if command in (7, 8, 11):
                _, _, what, done, size, index = struct.unpack_from("<BBBBHH", data)
                chunk, target = data[8:8 + size], (command, what)
                room = OUTPUT - 8
            elif command == 12:
                _, _, *place, done, index, size, _ = struct.unpack_from("<BBHHHHBHHB", data)
                chunk, target = data[16:16 + size], (command, *place)
                room = OUTPUT - 16
            else:
                self.problem(f"unknown output command {command}")
                return
            if size > room or size == 0:
                self.problem(f"a chunk with {size} bytes, there is room for {room}")
                return
            self.chunk(target, index, done, chunk)

    def chunk(self, target, index, done, chunk):
        # A real one has one place for each command, so pictures that are mixed get lost.
        command = target[0]
        if index == 0:
            if command in self.pending:
                self.problem(f"a new picture for {target} before the last one was complete")
            self.pending[command] = (target, 0, bytearray())
        if command not in self.pending:
            self.problem(f"chunk {index} for {target} without a first one")
            return
        begun, expected, data = self.pending[command]
        if begun != target or expected != index:
            self.problem(f"chunk {index} for {target}, but {expected} for {begun} is next")
            del self.pending[command]
            return
        data += chunk
        if done == 0:
            self.pending[command] = (target, index + 1, data)
            return
        del self.pending[command]
        self.show(target, bytes(data))

    def show(self, target, data):
        model, (command, *place) = self.model, target
        try:
            picture = Image.open(io.BytesIO(data))
            kind, picture = picture.format, picture.convert("RGB")
        except OSError as error:
            self.problem(f"the picture for {target} is broken: {error}")
            return
        if kind != "JPEG":
            self.problem(f"the picture for {target} is {kind} and not JPEG")
            return
        picture = picture.rotate(-model.turned, expand=True)
        if command == 7:
            size, name = (model.key, model.key), "keys"
            if place[0] >= model.keys:
                self.problem(f"a picture for key {place[0] + 1} of {model.keys}")
                return
            at = self.key_box(place[0])[:2]
            self.drawn.add(place[0])
        elif command == 8:
            size, at, name = model.screen, (0, 0), "parts"
        else:
            name = "strips" if command == 11 else "parts"
            left, top, *size = place if command == 12 else (0, 0, *model.strip)
            size = tuple(size)
            if left + size[0] > model.strip[0] or top + size[1] > model.strip[1]:
                self.problem(f"a part of {size} at {left}, {top} does not fit on the strip")
                return
            if size == model.strip:
                name = "strips"
            at = (model.strip_at[0] + left, model.strip_at[1] + top)
        if picture.size != size:
            self.problem(f"the picture for {target} has {picture.size} after turning, not {size}")
            return
        self.screen.paste(picture, at)
        self.count[name] += 1
        self.changed = time.monotonic()

    def save(self, path):
        with self.lock:
            picture = self.screen.copy()
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        new = path.with_name(f".{path.name}.new")
        picture.save(new, "PNG", compress_level=1)
        new.replace(path)
        return path

    def save_parts(self, folder):
        folder = Path(folder)
        folder.mkdir(parents=True, exist_ok=True)
        (left, top), (width, height) = self.model.strip_at, self.model.strip
        with self.lock:
            for key in range(self.model.keys):
                self.screen.crop(self.key_box(key)).save(folder / f"key-{key + 1:02}.png")
            self.screen.crop((left, top, left + width, top + height)).save(folder / "strip.png")
        return folder

    def status(self):
        with self.lock:
            return {
                "model": self.model.name, **self.count, "different_keys": len(self.drawn),
                "brightness": self.brightness, "problems": len(self.problems),
                "quiet_for": round(time.monotonic() - self.changed, 2),
            }


# The numbers of usbredir packets.
HELLO, CONNECT, DISCONNECT, RESET, INTERFACES, ENDPOINTS = range(6)
SET_CONFIGURATION, GET_CONFIGURATION, CONFIGURATION, SET_ALT, GET_ALT, ALT = range(6, 12)
START_INTERRUPT, STOP_INTERRUPT, INTERRUPT_STATUS = 15, 16, 17
CANCEL, FILTER_REJECT, FILTER, DISCONNECT_ACK = 21, 22, 23, 24
CONTROL, BULK, ISO, INTERRUPT = 100, 101, 102, 103
SUCCESS, CANCELLED, INVALID, IO_ERROR, STALL = range(5)
CAP_VERSION, CAP_ACK, CAP_PACKET_SIZE, CAP_64, CAP_LONG_BULK = 1, 3, 4, 5, 6
# QEMU does not take a device to USB 3 without the last one, also when nothing here is bulk.
CAPS = 1 << CAP_VERSION | 1 << CAP_ACK | 1 << CAP_PACKET_SIZE | 1 << CAP_64 | 1 << CAP_LONG_BULK
IN, OUT = 0x81, 0x02


class Cable:
    """One connection with QEMU. All of it runs on one thread, except `send` with its lock."""

    def __init__(self, deck, connection):
        self.deck, self.socket = deck, connection
        self.lock = threading.Lock()
        self.caps = 0
        self.has_said_hello = False
        self.is_plugged = False
        self.is_listening = False
        self.waits_for_ack = False
        self.configuration = 1
        self.next_input = 0

    # Sending

    def send(self, kind, number=0, body=b""):
        id_format = "Q" if self.has(CAP_64) and kind != HELLO else "I"
        with self.lock:
            self.socket.sendall(struct.pack(f"<II{id_format}", kind, len(body), number) + body)

    def has(self, cap):
        return bool(self.caps >> cap & 1)

    def hello(self):
        self.send(HELLO, body=b"usb-deck.py 1".ljust(64, b"\0") + struct.pack("<I", CAPS))

    def describe(self):
        """Endpoints first, 16 out and then 16 in."""
        kinds, intervals, interfaces, sizes = [255] * 32, [0] * 32, [0] * 32, [0] * 32
        for index, kind, interval, size in [(0, 0, 0, 64), (16, 0, 0, 64), (OUT, 3, 1, 1024), (17, 3, 1, 512)]:
            kinds[index], intervals[index], sizes[index] = kind, interval, size
        body = bytes(kinds) + bytes(intervals) + bytes(interfaces)
        if self.has(CAP_PACKET_SIZE):
            body += struct.pack("<32H", *sizes)
        self.send(ENDPOINTS, body=body)
        one = bytes([3]).ljust(32, b"\0")
        self.send(INTERFACES, body=struct.pack("<I", 1) + bytes(32) + one + bytes(64))

    def plug(self):
        if self.is_plugged:
            return
        self.is_plugged, self.is_listening, self.next_input = True, False, 0
        self.describe()
        model = self.deck.model
        body = struct.pack("<BBBBHH", 2, 0, 0, 0, VENDOR, model.product)
        if self.has(CAP_VERSION):
            body += struct.pack("<H", model.release)
        self.send(CONNECT, body=body)
        with self.deck.lock:
            self.deck.logo()

    def unplug(self):
        if not self.is_plugged:
            return
        self.is_plugged = self.is_listening = False
        self.waits_for_ack = self.has(CAP_ACK)
        self.send(DISCONNECT)
        with self.deck.lock:
            self.deck.pending.clear()
            self.deck.keys = [0] * self.deck.model.keys
            self.deck.dials = [0] * self.deck.model.dials

    def input(self, report):
        if not self.is_listening:
            return False
        self.send(INTERRUPT, self.next_input, struct.pack("<BBH", IN, SUCCESS, len(report)) + report)
        self.next_input += 1
        return True

    # Receiving

    def run(self):
        self.hello()
        while True:
            packet = self.receive()
            if packet is None:
                return
            self.handle(*packet)

    def receive_all(self, size):
        data = bytearray()
        while len(data) < size:
            part = self.socket.recv(size - len(data))
            if not part:
                return None
            data += part
        return bytes(data)

    def receive(self):
        wide = self.has(CAP_64)
        head = self.receive_all(16 if wide else 12)
        if head is None:
            return None
        kind, length, number = struct.unpack("<IIQ" if wide else "<III", head)
        if length > 1 << 20:
            raise ValueError(f"a packet of {length} bytes")
        body = self.receive_all(length)
        return None if body is None else (kind, number, body)

    def handle(self, kind, number, body):
        if kind == HELLO:
            words = struct.unpack(f"<{(len(body) - 64) // 4}I", body[64:])
            self.caps = words[0] & CAPS if words else 0
            self.has_said_hello = True
            print(f"connected to {body[:64].split(bytes(1))[0].decode(errors='replace')}", flush=True)
            self.plug()
        elif kind == DISCONNECT_ACK:
            self.waits_for_ack = False
        elif kind == RESET:
            self.is_listening = False
        elif kind == SET_CONFIGURATION:
            self.configuration = body[0]
            self.is_listening = False
            self.describe()
            status = SUCCESS if body[0] <= 1 else STALL
            self.send(CONFIGURATION, number, bytes([status, body[0]]))
        elif kind == GET_CONFIGURATION:
            self.send(CONFIGURATION, number, bytes([SUCCESS, self.configuration]))
        elif kind == SET_ALT:
            self.describe()
            self.send(ALT, number, bytes([SUCCESS if body[1] == 0 else STALL, body[0], body[1]]))
        elif kind == GET_ALT:
            self.send(ALT, number, bytes([SUCCESS, body[0], 0]))
        elif kind == START_INTERRUPT:
            is_right = body[0] == IN
            if is_right:
                self.is_listening, self.next_input = True, 0
            self.send(INTERRUPT_STATUS, number, bytes([SUCCESS if is_right else INVALID, body[0]]))
        elif kind == STOP_INTERRUPT:
            self.is_listening = False
            self.send(INTERRUPT_STATUS, number, bytes([SUCCESS, body[0]]))
        elif kind == CONTROL:
            self.control(number, body)
        elif kind == INTERRUPT:
            endpoint, _, length = struct.unpack_from("<BBH", body)
            status = SUCCESS if endpoint == OUT else INVALID
            self.send(INTERRUPT, number, struct.pack("<BBH", endpoint, status, length))
            if status == SUCCESS:
                self.deck.output(body[4:])
        elif kind == CANCEL:
            pass  # Everything is answered at once, so the answer is on its way already.
        elif kind in (FILTER, FILTER_REJECT):
            if kind == FILTER_REJECT:
                print("QEMU does not want this device", flush=True)
        else:
            print(f"unknown packet {kind}", flush=True)

    def control(self, number, body):
        _, request, kind, _, value, index, length = struct.unpack_from("<BBBBHHH", body)
        data = body[10:]
        answer = self.answer(kind, request, value, index, length, data)
        status = STALL if answer is None else SUCCESS
        answer = (answer or b"")[:length] if kind & 0x80 else b""
        sent = len(answer) if kind & 0x80 else (length if status == SUCCESS else 0)
        self.send(
            CONTROL, number,
            struct.pack("<BBBBHHH", body[0], request, kind, status, value, index, sent) + answer,
        )

    def answer(self, kind, request, value, index, length, data):
        """None: the deck refuses."""
        high, low = value >> 8, value & 0xFF
        if (kind, request) in ((0x80, 6), (0x81, 6)):
            return self.descriptor(high, low)
        if (kind, request) == (0x80, 0):  # Status: powered by the bus
            return b"\0\0"
        if (kind, request) in ((0x81, 0), (0x82, 0)):
            return b"\0\0"
        if kind == 0xA1 and request == 1:  # GET_REPORT
            return self.deck.get_feature(low) if high == 3 else None
        if kind == 0x21 and request == 9:  # SET_REPORT
            if high == 3:
                self.deck.set_feature(low, data)
                return b""
            if high == 2:
                self.deck.problem("an output report on the control endpoint")
            return None
        if kind == 0x21 and request == 10:  # SET_IDLE
            return b""
        if kind in (0x00, 0x01, 0x02) and request in (1, 3):  # Features such as a halt
            return b""
        return None

    def descriptor(self, kind, index):
        deck, model = self.deck, self.deck.model
        report = report_descriptor()
        hid = struct.pack("<BBHBBBH", 9, 0x21, 0x0110, 0, 1, 0x22, len(report))

        def configuration(which):
            parts = bytes([9, 4, 0, 0, 2, 3, 0, 0, 0]) + hid
            parts += struct.pack("<BBBBHB", 7, 5, IN, 3, INPUT if which == 2 else 64, 1)
            parts += struct.pack("<BBBBHB", 7, 5, OUT, 3, OUTPUT if which == 2 else 64, 1)
            return struct.pack("<BBHBBBBB", 9, which, 9 + len(parts), 1, 1, 0, 0xA0, 250) + parts

        if kind == 1:
            return struct.pack(
                "<BBHBBBBHHHBBBB", 18, 1, 0x0200, 0, 0, 0, 64, VENDOR, model.product,
                model.release, 1, 2, 3, 1,
            )
        if kind == 2 and index == 0:
            return configuration(2)
        if kind == 3:
            words = {1: "Elgato", 2: model.name, 3: deck.serial}
            text = b"\x09\x04" if index == 0 else words.get(index, "").encode("utf-16-le")
            return bytes([2 + len(text), 3]) + text if text else None
        if kind == 6:  # At full speed
            return struct.pack("<BBHBBBBBB", 10, 6, 0x0200, 0, 0, 0, 64, 1, 0)
        if kind == 7 and index == 0:
            return configuration(7)
        if kind == 0x21:
            return hid
        if kind == 0x22:
            return report
        return None


class Tool:
    def __init__(self, deck, folder):
        self.deck, self.folder = deck, folder
        self.cable = None
        self.is_wanted = True

    def usb(self, listener):
        while True:
            connection, _ = listener.accept()
            cable = self.cable = Cable(self.deck, connection)
            if not self.is_wanted:
                cable.plug = lambda: None
            try:
                cable.run()
            except (OSError, ValueError, struct.error) as error:
                print(f"lost QEMU: {error}", flush=True)
            self.cable = None
            connection.close()
            print("QEMU is gone", flush=True)

    def pictures(self):
        """The file is always the newest, but not written for each key."""
        saved = 0.0
        while True:
            time.sleep(0.2)
            changed = self.deck.changed
            if changed != saved:
                saved = changed
                self.deck.save(self.folder / "deck.png")

    def input(self, *reports, pause=0.0):
        cable = self.cable
        if cable is None or not cable.is_plugged:
            raise ValueError("it is not plugged in")
        for number, report in enumerate(reports):
            if number:
                time.sleep(pause)
            if not cable.input(report):
                raise ValueError("nobody in the guest listens to it")

    def command(self, words):
        """An answer in words. ValueError and IndexError are problems of the one who asks."""
        deck, model = self.deck, self.deck.model
        name, *rest = words
        numbers = []
        if name not in ("picture", "keys"):
            numbers = [int(word) for word in rest]

        def one_of(count, what):
            if not 1 <= numbers[0] <= count:
                raise ValueError(f"it has {count} {what}")
            return numbers[0] - 1

        def on_strip(*places):
            for x, y in zip(places[::2], places[1::2], strict=True):
                if not (0 <= x < model.strip[0] and 0 <= y < model.strip[1]):
                    raise ValueError(f"the strip has {model.strip[0]} x {model.strip[1]}")
            return places

        pause = (numbers[1] if len(numbers) > 1 else 50) / 1000
        match name:
            case "key":
                key = one_of(model.keys, "keys")
                self.input(deck.key(key, True), deck.key(key, False), pause=pause)
            case "key-down" | "key-up":
                self.input(deck.key(one_of(model.keys, "keys"), name == "key-down"))
            case "dial":
                dial = one_of(model.dials, "dials")
                self.input(deck.dial(dial, True), deck.dial(dial, False), pause=pause)
            case "dial-down" | "dial-up":
                self.input(deck.dial(one_of(model.dials, "dials"), name == "dial-down"))
            case "turn":
                self.input(deck.turn(one_of(model.dials, "dials"), numbers[1]))
            case "tap" | "hold":
                x, y = on_strip(*numbers)
                self.input(deck.touch(1 if name == "tap" else 2, x, y))
            case "swipe":
                x, y, to_x, to_y = on_strip(*numbers)
                self.input(deck.touch(3, x, y, to_x, to_y))
            case "unplug":
                self.is_wanted = False
                if self.cable:
                    self.cable.unplug()
            case "plug":
                self.is_wanted = True
                cable = self.cable
                if cable is None:
                    return "QEMU is not connected yet, it comes with it"
                cable.__dict__.pop("plug", None)
                start = time.monotonic()
                while cable.waits_for_ack and time.monotonic() - start < 5:
                    time.sleep(0.01)
                cable.plug()
            case "picture":
                return str(deck.save(rest[0] if rest else self.folder / "deck.png"))
            case "keys":
                return str(deck.save_parts(rest[0] if rest else self.folder / "keys"))
            case "status":
                cable = self.cable
                state = {
                    "qemu": cable is not None,
                    "plugged": bool(cable and cable.is_plugged),
                    "listening": bool(cable and cable.is_listening),
                }
                return json.dumps(state | deck.status())
            case "problems":
                return "\n".join(deck.problems) or "none"
            case "clear":
                deck.clear()
            case _:
                raise ValueError(f"unknown command {name}, see --help")
        return "ok"

    def answer(self, line):
        """The answer, and whether it worked."""
        try:
            return self.command(line.split()), True
        except IndexError:
            return "a number is missing, see --help", False
        except (ValueError, OSError) as error:
            return str(error), False

    def control(self, listener):
        while True:
            connection, _ = listener.accept()
            with connection, connection.makefile("rw") as lines:
                line = lines.readline().strip()
                if line == "quit":
                    lines.write("0ok")
                    self.done.put(None)
                elif line:
                    text, is_good = self.answer(line)
                    lines.write(("0" if is_good else "1") + text)

    def stdin(self):
        for line in sys.stdin:
            if line.strip() == "quit":
                self.done.put(None)
                return
            if line.strip():
                print(self.answer(line)[0], flush=True)

    def run(self):
        self.done = queue.Queue()
        self.folder.mkdir(parents=True, exist_ok=True)
        sockets = [self.folder / "usb.sock", self.folder / "control.sock"]
        jobs = [(self.stdin,), (self.pictures,)]
        for path, job in zip(sockets, (self.usb, self.control), strict=True):
            if path.exists() and is_used(path):
                raise SystemExit(f"{path} is used by another usb-deck.py")
            path.unlink(missing_ok=True)
            listener = socket.socket(socket.AF_UNIX)
            listener.bind(str(path))
            listener.listen()
            jobs.append((job, listener))
        for job, *rest in jobs:
            threading.Thread(target=job, args=rest, daemon=True).start()
        print(f"{self.deck.model.name}: QEMU can connect to {sockets[0]}", flush=True)
        try:
            self.done.get()
        except KeyboardInterrupt:
            pass
        for path in sockets:
            path.unlink(missing_ok=True)


def is_used(path):
    with socket.socket(socket.AF_UNIX) as probe:
        try:
            probe.connect(str(path))
        except OSError:
            return False
    return True


def send(folder, words):
    with socket.socket(socket.AF_UNIX) as connection:
        try:
            connection.connect(str(folder / "control.sock"))
        except OSError as error:
            raise SystemExit(f"no usb-deck.py runs for {folder}: {error}") from error
        connection.sendall((" ".join(words) + "\n").encode())
        data = b"".join(iter(lambda: connection.recv(65536), b"")).decode()
    if data[:1] != "0":
        raise SystemExit(data[1:] or "no answer")
    print(data[1:])


def main():
    about = argparse.RawDescriptionHelpFormatter
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=about)
    parser.add_argument("--model", choices=MODELS, default="plus-xl")
    parser.add_argument("--folder", type=Path, default=Path("target/deck"), help="sockets and pictures")
    parser.add_argument("--serial", help="12 or 14 letters and digits, another one for each deck")
    parser.add_argument("--send", nargs=argparse.REMAINDER, metavar="COMMAND", help="to one that runs")
    options = parser.parse_args()
    if options.send:
        return send(options.folder, options.send)
    model = MODELS[options.model]
    options.serial = options.serial or f"A00TEST{model.product:07X}"
    if len(options.serial) not in (12, 14) or not options.serial.isalnum():
        parser.error("the serial number has 12 or 14 letters and digits")
    deck = Deck(model, options.serial)
    Tool(deck, options.folder).run()


if __name__ == "__main__":
    main()
