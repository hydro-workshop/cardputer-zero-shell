"""Exercise the Shell and Fedora's tty agent on an isolated D-Bus session."""
from contextlib import contextmanager
from datetime import datetime
import json
import os
from pathlib import Path
import select
import subprocess
import struct
import sys
import tempfile
import termios
from threading import Event, Thread
import time
from zoneinfo import ZoneInfo
import zlib

from gi.repository import Gio, GLib

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "prototype/rust-home"
sys.path.insert(0, str(RUST))
from verify import collage_font, collage_letters, paper_matches, reader_letters, Pty, bitmap_matches, memory_argv, png_rgb, sample
from test_pty import Screen

BITMAP = json.loads((RUST / "assets/bitmap.json").read_text())
FONT = BITMAP["font"]
TIMEDATE = "org.freedesktop.timedate1"
TIME_PATH = "/org/freedesktop/timedate1"
POLKIT = "org.freedesktop.PolicyKit1"
POLKIT_PATH = "/org/freedesktop/PolicyKit1/Authority"
ACTION = TIMEDATE + ".set-timezone"
VARIANT = GLib.Variant


def method(name, inputs="", outputs=()):
    ins = inputs.split()
    args = "".join(f'<arg type="{t}" direction="{direction}"/>'
                   for types, direction in [(ins, "in"), (outputs, "out")] for t in types)
    return f'<method name="{name}">{args}</method>'


class Services:
    def __init__(self, connection, mode):
        self.connection = connection
        self.mode = mode
        self.zone = "UTC"
        self.calls = []
        self.agent = None
        self.challenge = Event()
        self.agent_left = Event()
        self.schemas = []
        self.export(TIMEDATE, TIME_PATH, TIMEDATE,
                    '<property name="Timezone" type="s" access="read"/>'
                    + method("ListTimezones", outputs=["as"]) + method("SetTimezone", "s b"),
                    self.timedated, self.property)
        self.export(POLKIT, POLKIT_PATH, POLKIT + ".Authority",
                    method("RegisterAuthenticationAgentWithOptions", "(sa{sv}) s s a{sv}")
                    + method("RegisterAuthenticationAgent", "(sa{sv}) s s")
                    + method("UnregisterAuthenticationAgent", "(sa{sv}) s"), self.polkit)
        self.connection.signal_subscribe("org.freedesktop.DBus", "org.freedesktop.DBus", "NameOwnerChanged",
                                         "/org/freedesktop/DBus", None, Gio.DBusSignalFlags.NONE, self.owner)

    def export(self, name, path, interface, body, handle, getter=None):
        node = Gio.DBusNodeInfo.new_for_xml(f'<node><interface name="{interface}">{body}</interface></node>')
        self.schemas.append(node)
        self.connection.register_object(path, node.interfaces[0], handle, getter, None)
        result = self.connection.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                                           "org.freedesktop.DBus", "RequestName", VARIANT("(su)", (name, 0)),
                                           None, Gio.DBusCallFlags.NONE, 2000, None)
        assert result.unpack() == (1,)

    def owner(self, _bus, _sender, _path, _interface, _signal, parameters):
        name, old, new = parameters.unpack()
        if self.agent and name == self.agent[0] and old and not new:
            self.agent_left.set()

    def property(self, *_):
        return VARIANT("s", self.zone)

    def polkit(self, _bus, sender, _path, _interface, name, args, reply):
        if name.startswith("Register"):
            subject, _locale, agent_path, *options = args.unpack()
            self.agent = (sender, agent_path, subject, options)
        reply.return_value(VARIANT("()", ()))

    def timedated(self, _bus, _sender, _path, _interface, name, args, reply):
        if name == "ListTimezones":
            if self.mode == "list-error":
                reply.return_dbus_error("org.freedesktop.DBus.Error.Failed", "Fixture catalog unavailable")
            else:
                zones = ["UTC", "Africa/Cairo", "America/Argentina/Buenos_Aires", "America/New_York",
                         "Asia/Dubai", "Asia/Karachi", "Asia/Kathmandu", "Asia/Tokyo", "Europe/London", "Pacific/Honolulu"]
                reply.return_value(VARIANT("(as)", (zones,)))
            return
        self.calls.append(args.unpack())
        if self.agent is None:
            reply.return_dbus_error("org.freedesktop.DBus.Error.Failed", "Text agent registration missing")
            return
        if self.mode == "deny":
            reply.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Access denied")
        elif self.mode == "error":
            reply.return_dbus_error("org.freedesktop.DBus.Error.Failed", "Fixture change failed")
        elif self.mode == "challenge":
            sender, path, _, _ = self.agent

            def completed(bus, result):
                try:
                    bus.call_finish(result)
                except GLib.Error:
                    pass
                reply.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Authentication cancelled")

            # Two identities make the real tty agent pause at its chooser before starting PAM.
            details = (ACTION, "Fixture authorization", "", {}, "fixture-cookie",
                       [("unix-user", {"uid": VARIANT("u", uid)}) for uid in (0, os.getuid())])
            self.connection.call(sender, path, POLKIT + ".AuthenticationAgent", "BeginAuthentication",
                                 VARIANT("(sssa{ss}sa(sa{sv}))", details), None,
                                 Gio.DBusCallFlags.NONE, 10000, None, completed)
            self.challenge.set()
        else:
            self.zone = args.unpack()[0]
            reply.return_value(VARIANT("()", ()))


@contextmanager
def private_services(mode):
    with subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                          stdout=subprocess.PIPE, text=True) as daemon:
        thread = None
        loop = GLib.MainLoop.new(None, False)
        try:
            address = daemon.stdout.readline().strip()
            assert address.startswith("unix:"), "Expected a disposable local bus"
            connection = Gio.DBusConnection.new_for_address_sync(
                address, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT
                | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
            services = Services(connection, mode)
            thread = Thread(target=loop.run, daemon=True)
            thread.start()
            yield address, services
        finally:
            if thread is not None:
                loop.quit()
                thread.join(timeout=2)
                connection.close_sync(None)
            daemon.terminate()


class Display:
    def __init__(self, ui, image, pixel, geometry):
        self.ui = ui
        self.image = image
        self.pixel = pixel
        self.screen = Screen(*geometry)
        self.frame = None
        self.output = bytearray()

    def update(self, timeout):
        ready, _, _ = select.select(list({self.ui.master, self.ui.read}), [], [], timeout)
        for fd in ready:
            output = os.read(fd, 65536)
            assert output, "Shell closed its display"
            if self.pixel and fd == self.ui.read:
                # The fixture may be writing a later frame while we read it.
                for _ in range(10):
                    try:
                        self.frame = png_rgb(self.image)
                        break
                    except (AssertionError, OSError, struct.error, zlib.error):
                        time.sleep(.005)
            else:
                self.output.extend(output)
                if not self.pixel:
                    self.screen.feed(output)

    def expect(self, text, xy=None, scale=1, selected=False, face="CARD_LABELS"):
        deadline = time.monotonic() + 6
        while True:
            if self.pixel and self.frame:
                if face == "legacy":
                    match = bitmap_matches(self.frame, text, *xy, FONT, scale)
                elif face == "mono":
                    match = reader_letters(self.frame, text, *xy, BITMAP)
                elif face == "status":
                    match = collage_letters(self.frame, text, *xy, "STATUS_LETTERS", light_ink=True)
                else:
                    match = paper_matches(self.frame, text, *xy, face)
                if match and (not selected or sample(self.frame, 17, xy[1]+8)[0] < sample(self.frame, 17, xy[1]+8)[1] - 22):
                    return
            if not self.pixel and (self.screen.selected(text) if selected else text in self.screen.text()):
                return
            if time.monotonic() >= deadline:
                raise AssertionError(f"UI did not show {text!r}" + ("" if self.pixel else f"\n{self.screen.text()}"))
            self.update(deadline - time.monotonic())

    def prompt(self):
        deadline = time.monotonic() + 6
        while b"Choose identity" not in self.output:
            assert time.monotonic() < deadline, "Text agent did not present the chooser"
            self.update(deadline - time.monotonic())
        assert ACTION.encode() in self.output


def run(binary, folder, pixel, mode, geometry):
    config = folder / "settings.ini"
    image = folder / "frame.png"
    config.write_text("[display]\ntimeout_seconds=0\n[navigation]\nstart_screen=settings\n")
    argv = [str(binary), "--config", str(config)]
    argv = memory_argv(argv[0], True, argv[1:]) if pixel else argv + ["--renderer", "ansi"]

    with private_services(mode) as (address, fixture), Pty(
        argv, folder, size=geometry, pixels=pixel, controlling=True,
        env_extra={"DBUS_SYSTEM_BUS_ADDRESS": address, "CZ_TEST_MEMORY_IMAGE": str(image), "TERM": "linux"},
    ) as ui:
        display = Display(ui, image, pixel, geometry)
        display.expect("Settings", (33, 27))
        ui.send(b"xx\rx\r")
        display.expect("Current: UTC", (22, 47), face="STATUS_LETTERS")
        if mode == "list-error":
            display.expect("Could not load timezones", (22, 143), face="mono")
            ui.send(b"\r")
            display.expect("Could not load timezones", (22, 143), face="mono")
            ui.send(b"\x1b")
            display.expect("Date & time", (33, 27))
            assert fixture.calls == []
            return

        display.expect("Browse regions", (22, 60), face="STATUS_LETTERS")
        display.expect("Africa", (22, 75), selected=True)
        ui.send(b"xx\r")
        display.expect("Asia", (22, 60), face="STATUS_LETTERS")
        display.expect("Dubai", (22, 75), selected=True)
        ui.send(b"x")
        display.expect("Karachi", (22, 92), selected=True)
        ui.send(b"/asia")
        display.expect("Asia/Dubai", (22, 75), selected=True)
        ui.send(b"\x1b[B")
        display.expect("Asia/Karachi", (22, 92), selected=True)
        ui.send(b"\x7f" * len("asia") + b"not a zone")
        display.expect("No matching timezones", (22, 75))
        ui.send(b"\x7f" * len("not a zone") + b"new york AMERICA")
        display.expect("America/New York", (22, 75), selected=True)
        ui.send(b"\x1b")
        display.expect("Karachi", (22, 92), selected=True)
        ui.send(b"\r")
        display.expect("Set system timezone to", (22, 64), face="STATUS_LETTERS")
        display.expect("Asia/Karachi", (22, 84))
        ui.send(b"\x1b")
        display.expect("Change cancelled", (22, 143), face="mono")
        assert fixture.calls == []
        ui.send(b"/utc")
        display.expect("UTC", (22, 75), selected=True)
        if pixel:
            glyphs, _ = collage_font("STATUS_LETTERS")
            x = 296 - sum(glyphs[ord(c)-32][1] for c in "Current")
            display.expect("Current", (x, 75), face="STATUS_LETTERS")
        else:
            display.expect("Current", selected=True)
        ui.send(b"\r")
        display.expect("This is already the current timezone", (22, 143), face="mono")
        assert fixture.calls == []
        ui.send(b"\x1b")
        display.expect("Asia", (22, 60), face="STATUS_LETTERS")
        ui.send(b"\r")
        display.expect("Set system timezone to", (22, 64), face="STATUS_LETTERS")
        ui.send(b"\r")

        if mode == "challenge":
            display.prompt()
            assert fixture.challenge.is_set()
            mode_flags = termios.tcgetattr(ui.slave)[3]
            assert mode_flags & termios.ICANON and mode_flags & termios.ISIG and not mode_flags & termios.ECHO
            ui.send(b"\x03")
        expected = {"allow": "Timezone changed", "deny": "Authorization denied",
                    "error": "Could not set timezone", "challenge": "Change cancelled"}[mode]
        display.expect(expected, (22, 143), face="mono")
        assert fixture.calls == [("Asia/Karachi", True)]
        agent = fixture.agent
        assert agent[2][0] == "unix-process"
        assert not agent[3] or agent[3][0]["fallback"] is True
        assert fixture.agent_left.wait(3), "The temporary tty agent remained on the bus"
        assert not termios.tcgetattr(ui.slave)[3] & (termios.ICANON | termios.ECHO)

        applied = mode == "allow"
        zone = "Asia/Karachi" if applied else "UTC"
        assert fixture.zone == zone
        display.expect("Current: " + zone, (22, 47), face="STATUS_LETTERS")
        if applied:
            clock = datetime.now(ZoneInfo(zone)).strftime("%H:%M")
            ui.send(b"zz\x1b\x1b")
            display.expect(clock, (8, 5), face="status")
            ui.send(b"l")
            display.expect(clock, ((320 - (len(clock) * 6 - 1) * 8) // 2, 39), 8, face="legacy")


if __name__ == "__main__":
    assert os.getuid() != 0, "Run as a regular user so timedatectl starts the text agent"
    release, fixture = (Path(arg).resolve() for arg in sys.argv[1:3])
    with tempfile.TemporaryDirectory(prefix="cz-timezone-") as temporary:
        for pixel, binary, geometry in [(False, release, (40, 14)), (True, fixture, (64, 21))]:
            for mode in ("allow", "deny", "error", "challenge", "list-error"):
                folder = (Path(temporary) / f"{pixel}-{mode}")
                folder.mkdir()
                run(binary, folder, pixel, mode, geometry)
    print("Timezone region navigation, search, clocks, confirmation, errors and real tty agent cancellation passed in ANSI and 320x170 pixel")
