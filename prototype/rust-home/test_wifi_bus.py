#!/usr/bin/env python3
"""Drive the release entry and pixel presenter against a private NetworkManager bus.

Requires Python GObject introspection and dbus-daemon on the test host.
Pass the release binary and the cz_test fixture binary as arguments.
"""

from ast import literal_eval
import re
import json
import struct
import sys
import time
import zlib
import tempfile
from pathlib import Path
from contextlib import contextmanager
from threading import Event, Thread

from gi.repository import Gio, GLib

from verify import Pty, bitmap_matches, memory_argv, png_rgb, sample

V = GLib.Variant
NM = "org.freedesktop.NetworkManager"
ROOT = "/org/freedesktop"
MANAGER = f"{ROOT}/NetworkManager"
OM = "org.freedesktop.DBus.ObjectManager"
PROPERTIES = "org.freedesktop.DBus.Properties"
DEVICE = f"{NM}.Device"
WIRELESS = f"{DEVICE}.Wireless"
SETTINGS = f"{NM}.Settings"
PROFILE = f"{SETTINGS}.Connection"
AP = f"{NM}.AccessPoint"
ACTIVE = f"{NM}.Connection.Active"
DEVICE_PATH = f"{MANAGER}/Devices/1"
AP_PATH = f"{MANAGER}/AccessPoint/1"
SETTINGS_PATH = f"{MANAGER}/Settings"
HOME, TRAVEL, BACKUP, WIRED = (f"{SETTINGS_PATH}/{i}" for i in range(1, 5))
ACTIVE_PATH = f"{MANAGER}/ActiveConnection/1"
CONNECTION_TYPE = "802-11-wireless"


def uuid(path):
    return f"00000000-0000-4000-8000-{int(path.rsplit('/', 1)[-1]):012}"


def method(name, ins=(), outs=()):
    args = "".join(f'<arg type="{t}" direction="{d}"/>'
                   for d, types in (("in", ins), ("out", outs)) for t in types)
    return f'<method name="{name}">{args}</method>'


class Fixture:
    def __init__(self, bus, mode):
        self.bus = bus
        self.mode = mode
        self.scan_started = Event()
        self.waiting_scan = None
        self.schemas = []
        self.calls = []
        self.error = None
        self.blocked = False
        self.enabled = mode != "radio-off"
        self.active = HOME if mode == "nearby" else None
        self.profiles = {
            HOME: ("Duplicate", "Fixture Wi-Fi", True),
            TRAVEL: ("Duplicate", "Travel Wi-Fi", False),
            BACKUP: ("Spare", "Fixture Wi-Fi", True),
            WIRED: ("Wired fixture", "", True),
        }
        if mode != "nearby":
            self.profiles = {TRAVEL: self.profiles[TRAVEL], WIRED: self.profiles[WIRED]}
        if mode == "many":
            self.profiles = {f"{SETTINGS_PATH}/{100+n}": (f"Saved {n:02}", f"Away {n:02}", False)
                             for n in range(1, 13)}
        self.versions = dict.fromkeys(self.profiles, 1)
        self.last_scan = 1
        self.register(ROOT, OM, method("GetManagedObjects", outs=["a{oa{sa{sv}}}"]))
        self.register(MANAGER, NM, method("GetPermissions", outs=["a{ss}"])
                      + method("ActivateConnection", ["o", "o", "o"], ["o"]))
        self.register(DEVICE_PATH, WIRELESS, method("RequestScan", ["a{sv}"]))
        self.register(DEVICE_PATH, DEVICE, method("Disconnect"))
        for path in self.profiles:
            self.register(path, PROFILE, method("GetSettings", outs=["a{sa{sv}}"])
                          + method("Update2", ["a{sa{sv}}", "u", "a{sv}"], ["a{sv}"])
                          + method("Delete"))

    def register(self, path, interface, methods):
        xml = f'<node><interface name="{interface}">{methods}</interface></node>'
        node = Gio.DBusNodeInfo.new_for_xml(xml)
        self.schemas.append(node)
        self.bus.register_object(path, node.interfaces[0], self.handle, None, None)

    def active_properties(self):
        path = self.active
        return {"State": V("u", 2), "Connection": V("o", path), "Id": V("s", self.profiles[path][0]),
                "Uuid": V("s", uuid(path)), "Type": V("s", CONNECTION_TYPE),
                "Devices": V("ao", [DEVICE_PATH]), "SpecificObject": V("o", AP_PATH)}

    def objects(self):
        active = self.active is not None
        objects = {
            MANAGER: {NM: {"Version": V("s", "1.58.1"), "WirelessEnabled": V("b", self.enabled),
                           "Devices": V("ao", [DEVICE_PATH]), "AllDevices": V("ao", [DEVICE_PATH]),
                           "ActiveConnections": V("ao", [ACTIVE_PATH] if active else [])}},
            SETTINGS_PATH: {SETTINGS: {"Connections": V("ao", list(self.profiles))}},
            DEVICE_PATH: {
                DEVICE: {"DeviceType": V("u", 2), "Interface": V("s", "fixture0"),
                         "Managed": V("b", True), "Real": V("b", True),
                         "State": V("u", 100 if active else 30),
                         "StateReason": V("(uu)", (100 if active else 30, 0)),
                         "ActiveConnection": V("o", ACTIVE_PATH if active else "/"),
                         "AvailableConnections": V("ao", [p for p in (HOME, BACKUP) if p in self.profiles])},
                WIRELESS: {"AccessPoints": V("ao", [AP_PATH] if self.mode == "nearby" else []), "Mode": V("u", 2),
                           "ActiveAccessPoint": V("o", AP_PATH if active else "/"),
                           "WirelessCapabilities": V("u", 0x3f), "LastScan": V("x", self.last_scan)},
            },
            AP_PATH: {AP: {"Ssid": V("ay", b"Fixture Wi-Fi"), "HwAddress": V("s", "00:00:00:00:00:42"),
                           "Mode": V("u", 2), "Flags": V("u", 1), "WpaFlags": V("u", 0),
                           "RsnFlags": V("u", 0x188), "Strength": V("y", 85)}},
        }
        for path in self.profiles:
            objects[path] = {PROFILE: {"Filename": V("s", f"/etc/fixture/{path.rsplit('/', 1)[-1]}"),
                                       "Unsaved": V("b", False), "VersionId": V("t", self.versions[path])}}
        if self.mode != "nearby":
            del objects[AP_PATH]
        if self.mode == "many":
            access_points = []
            for n in range(1, 13):
                path = f"{MANAGER}/AccessPoint/{n}"
                access_points.append(path)
                objects[path] = {AP: {"Ssid": V("ay", f"Nearby {n:02}".encode()), "Mode": V("u", 2),
                                      "HwAddress": V("s", f"00:00:00:00:00:{n:02x}"),
                                      "Strength": V("y", 95 - n)}}
            objects[DEVICE_PATH][WIRELESS]["AccessPoints"] = V("ao", access_points)
        if active:
            objects[ACTIVE_PATH] = {ACTIVE: self.active_properties()}
        return objects

    def changed(self, path, iface, props):
        self.bus.emit_signal(None, path, PROPERTIES, "PropertiesChanged", V("(sa{sv}as)", (iface, props, [])))

    def activated(self, path):
        old = self.active
        self.active = path
        objects = self.objects()
        if path is None:
            self.bus.emit_signal(None, ROOT, OM, "InterfacesRemoved", V("(oas)", (ACTIVE_PATH, [ACTIVE])))
        elif old is None:
            self.bus.emit_signal(None, ROOT, OM, "InterfacesAdded",
                                 V("(oa{sa{sv}})", (ACTIVE_PATH, objects[ACTIVE_PATH])))
        self.changed(MANAGER, NM, objects[MANAGER][NM])
        for iface, props in objects[DEVICE_PATH].items():
            self.changed(DEVICE_PATH, iface, props)

    def settings(self, path):
        name, ssid, auto = self.profiles[path]
        result = {"connection": {"id": V("s", name), "uuid": V("s", uuid(path)), "autoconnect": V("b", auto),
                                 "type": V("s", CONNECTION_TYPE if ssid else "802-3-ethernet")},
                  "ipv4": {"method": V("s", "auto")}}
        if ssid:
            result[CONNECTION_TYPE] = {"ssid": V("ay", ssid.encode())}
            result["802-11-wireless-security"] = {"key-mgmt": V("s", "wpa-psk")}
        return result

    def handle(self, _bus, _peer, path, _iface, action, args, reply):
        if action == "RequestScan":
            self.scan_started.set()
            if self.mode == "scan-failed":
                reply.return_dbus_error(f"{NM}.ScanFailed", "Fixture scan failed")
                return
            if self.mode == "scanning":
                self.waiting_scan = reply
                return
        try:
            result = self.respond(path, action, args.unpack())
        except (AssertionError, KeyError) as error:
            self.error = error
            reply.return_dbus_error(f"{NM}.Failed", "Unexpected fixture request")
        else:
            reply.return_value(result)

    def respond(self, path, action, args):
        if action == "GetManagedObjects":
            return V("(a{oa{sa{sv}}})", (self.objects(),))
        if action == "GetPermissions":
            return V("(a{ss})", ({},))
        if action == "GetSettings":
            return V("(a{sa{sv}})", (self.settings(path),))
        if action == "RequestScan":
            self.last_scan += 1
            self.changed(DEVICE_PATH, WIRELESS, {"LastScan": V("x", self.last_scan)})
        elif action == "Disconnect":
            assert path == DEVICE_PATH and self.active is not None
            self.calls.append(("disconnect", self.active))
            self.blocked = True
            self.activated(None)
        elif action == "ActivateConnection":
            profile, device, ap = args
            assert profile in (HOME, BACKUP) and device == DEVICE_PATH and ap == AP_PATH
            self.calls.append(("activate", profile))
            self.blocked = False
            self.activated(profile)
            return V("(o)", (ACTIVE_PATH,))
        elif action == "Update2":
            settings, flags, metadata = args
            assert flags == 0x41 and metadata == {"version-id": self.versions[path]}
            assert settings["connection"]["uuid"] == uuid(path)
            assert settings[CONNECTION_TYPE]["ssid"] == list(self.profiles[path][1].encode())
            assert settings["ipv4"]["method"] == "auto"
            assert "psk" not in settings["802-11-wireless-security"]
            name, ssid, auto = self.profiles[path]
            assert settings["connection"].get("autoconnect", True) != auto
            self.calls.append(("toggle", path))
            self.profiles[path] = (name, ssid, not auto)
            self.versions[path] += 1
            self.changed(path, PROFILE, {"VersionId": V("t", self.versions[path])})
            return V("(a{sv})", ({},))
        elif action == "Delete":
            assert path in self.profiles
            self.calls.append(("delete", path))
            if path == self.active:
                self.activated(None)
            del self.profiles[path]
            self.bus.emit_signal(None, ROOT, OM, "InterfacesRemoved", V("(oas)", (path, [PROFILE])))
            self.changed(SETTINGS_PATH, SETTINGS, {"Connections": V("ao", list(self.profiles))})
        else:
            raise AssertionError(f"Unexpected method {action}")
        return V("()", ())


def ansi(entry, work, env, fixture):
    with Pty([entry, "--renderer", "ansi"], work, size=(40, 14), env_extra=env) as ui:
        ui.until(b"Apps")
        ui.send(b"f\rff\r")
        initial = ui.until(b"Fixture Wi-Fi")
        assert b"Saved Networks" in initial
        ui.send(b"x\r")
        screen = ui.until(b"Disconnect from")
        assert b"Fixture Wi-Fi" in screen + ui.drain()
        ui.send(b"\x1b")
        ui.until(b"Saved Networks")
        assert fixture.calls == []
        ui.send(b"\r")
        ui.until(b"Disconnect from")
        fixture.active = BACKUP
        ui.send(b"\r")
        ui.until(b"Connection changed. Scan again.")
        assert fixture.calls == []
        fixture.active = HOME
        ui.send(b"\t")
        ui.until(b"Fixture Wi-Fi")
        ui.send(b"x\r\r")
        ui.until(b"Disconnected")
        assert fixture.blocked and fixture.profiles[HOME][2] and fixture.active is None
        ui.send(b"\t")
        ui.until(b"Fixture Wi-Fi")
        ui.send(b"x\r")
        ui.until(b"Multiple matching saved profiles")
        ui.send(b"f\r")
        saved = ui.until(b"Spare")
        assert b"Duplicate" in saved and b"Away" in saved and b"Wired fixture" not in saved
        ui.send(b"x\r\r")
        ui.until(b"Auto-join on")
        assert fixture.profiles[TRAVEL][2] and fixture.blocked and fixture.active is None
        ui.send(b"f\r")
        ui.until(uuid(HOME).encode())
        ui.send(b"\r")
        ui.until(b"Connected")
        assert fixture.active == HOME and not fixture.blocked
        ui.send(b"\rx\r")
        ui.until(b"Auto-join off")
        assert fixture.profiles[BACKUP][2] and fixture.active == HOME
        ui.send(b"x\r")
        ui.until(b"Connect unavailable")
        ui.send(b"x\r")
        prompt = ui.until(b"Forget saved profile?")
        assert uuid(TRAVEL).encode() in prompt + ui.drain()
        ui.send(b"\x1b")
        ui.until(b"Connect unavailable")
        assert TRAVEL in fixture.profiles
        ui.send(b"\r")
        ui.until(b"Forget saved profile?")
        fixture.versions[TRAVEL] += 1
        ui.send(b"\r")
        ui.until(b"Saved profile changed. Refresh.")
        assert TRAVEL in fixture.profiles
        ui.send(b"\rx\r\r")
        ui.until(b"Forgot saved profile")
        assert fixture.calls == [("disconnect", HOME), ("toggle", TRAVEL), ("activate", HOME),
                                 ("toggle", HOME), ("delete", TRAVEL)]
        assert HOME in fixture.profiles and BACKUP in fixture.profiles
        ui.send(b"f\rf\r")
        warning = ui.until(b"Forgetting may disconnect Wi-Fi")
        assert uuid(HOME).encode() in warning
        ui.send(b"\x1b")
        ui.until(b"Auto-join Off")
        assert fixture.active == HOME and HOME in fixture.profiles
        ui.send(b"\r\r")
        ui.until(b"Forgot saved profile")
        assert fixture.calls[-1] == ("delete", HOME) and BACKUP in fixture.profiles
        fixture.enabled = False
        ui.send(b"\x1b")
        ui.until(b"Wi-Fi is off")
        ui.send(b"\r")
        saved = ui.until(b"Spare")
        assert b"Away" in saved


@contextmanager
def pixel_view(entry, work, env, args=()):
    font_path = Path(__file__).with_name("assets") / "bitmap.json"
    font = json.loads(font_path.read_text())["font"]
    image = work / "wifi-frame.png"
    env = dict(env, CZ_TEST_MEMORY_IMAGE=str(image))

    def has_text(frame, text, x, y, scale):
        return bitmap_matches(frame, text, x, y, font, scale)

    with Pty(memory_argv(entry, True, args), work, pixels=True, env_extra=env) as ui:
        def present(text="", x=5, y=27, scale=1):
            deadline = time.monotonic() + 4
            while True:
                report = ui.receive(max(0, deadline - time.monotonic()))
                assert report and len(report) % 8 == 0
                # The next redraw may already be replacing this test-only PNG.
                try:
                    frame = png_rgb(image)
                except (AssertionError, struct.error, zlib.error):
                    continue
                if has_text(frame, text, x, y, scale):
                    return frame

        yield ui, present, has_text


def pixel(entry, work, env, fixture):
    with pixel_view(entry, work, env) as (ui, present, has_text):
        present()
        ui.send(b"f\rff\r")
        initial = present("Fixture Wi-Fi", 20, 60, 2)
        assert has_text(initial, "Saved Networks", 20, 30, 2)
        ui.send(b"x")
        networks = present("Fixture Wi-Fi", 20, 60, 2)
        ui.send(b"\r")
        confirmation = present("Disconnect from")
        assert confirmation != networks
        ui.send(b"\x1b")
        assert present("Fixture Wi-Fi", 20, 60, 2) == networks
        ui.send(b"\r\r")
        present("Disconnected", 3, 144)
        assert fixture.blocked
        ui.send(b"f\r")
        saved = present("Duplicate", 20, 33)
        assert has_text(saved, "Saved Networks", 3, 3, 2)
        ui.send(b"\r")
        profile = present(uuid(HOME), 20, 31)
        assert profile != saved
        ui.send(b"\r")
        present("Connected", 3, 144)
        assert fixture.active == HOME
        ui.send(b"x\rx\r")
        forget = present("Forget saved profile?")
        assert has_text(forget, uuid(TRAVEL), 5, 55, 1)
        ui.send(b"\x1b")
        assert present("Duplicate", 20, 23) != forget and TRAVEL in fixture.profiles
        ui.send(b"\r\r")
        present("Forgot saved profile", 3, 144)
        assert TRAVEL not in fixture.profiles
        assert fixture.calls == [("disconnect", HOME), ("activate", HOME), ("delete", TRAVEL)]


def live_home(entry, work, env, fixture):
    # Compare the baked handwritten masks in actual Home output; the NM
    # profile ID is "Duplicate", while the active AP advertises "Fixture Wi-Fi".
    assets = Path(__file__).with_name("assets")
    face = literal_eval(re.search(r"const STATUS_LETTERS: [^=]*= &(\[.*?\]);",
                                  (assets / "collage-type.rs").read_text(), re.S)[1])
    masks = (assets / "collage-type.bin").read_bytes()

    def name_x(frame, name):
        points, width = [], 0
        for char in name:
            at, w, h = face[ord(char) - 32]
            points.extend((width + x, y + 5) for y in range(h) for x in range(w)
                          if masks[at + y * w + x] > 235)
            width += w
        for x in range(149, 303 - width):
            if all(min(sample(frame, x + dx, y)) > 175 for dx, y in points):
                return x
        return None

    config = work / "home-live.ini"
    config.write_text("[display]\nlayout=collage\n[status]\nrefresh_seconds=5\n")
    image = work / "home-live.png"
    env = dict(env, CZ_TEST_MEMORY_IMAGE=str(image))
    with Pty(memory_argv(entry, True, ["--config", str(config)]), work, pixels=True, env_extra=env) as ui:
        def expect(name, count):
            deadline = time.monotonic() + 9
            while time.monotonic() < deadline:
                ui.receive(max(0, deadline - time.monotonic()))
                try:
                    frame = png_rgb(image)
                except (AssertionError, struct.error, zlib.error):
                    continue
                x = name_x(frame, name)
                if x is None:
                    continue
                active = [min(sample(frame, x - 20 + 4 * i + 1, 15)) > 150 for i in range(4)]
                if active == [i < count for i in range(4)]:
                    assert name_x(frame, "Duplicate") is None
                    assert all(sample(frame, x-19+4*i, 16-height) != sample(frame, 0, 0)
                               for i, height in enumerate((3, 5, 8, 11)))
                    return frame
            raise AssertionError((name, count))

        assert expect("Fixture Wi-Fi", 4)
        fixture.changed(AP_PATH, AP, {"Ssid": V("ay", b"Mesh Lab"), "Strength": V("y", 25)})
        assert expect("Mesh Lab", 1)
        fixture.changed(AP_PATH, AP, {"Strength": V("y", 56)})
        assert expect("Mesh Lab", 3)
        fixture.activated(None)
        assert expect("Offline", 0)
        assert not fixture.scan_started.is_set() and not fixture.calls

def offline_actions(ui, expect, fixture):
    expect("Settings", 3, 3, 2)
    ui.send(b"ff\r")
    status = {
        "no-ap": ("No nearby networks", 20, 60, 2),
        "scan-failed": ("Wi-Fi scan unavailable", 3, 144),
        "radio-off": ("Wi-Fi is off", 3, 144),
        "scanning": ("Scanning for nearby networks...", 20, 63),
    }
    expect(*status[fixture.mode])
    if fixture.mode == "scanning":
        assert fixture.scan_started.wait(2)
    # Saved Networks is selected by default in all of these states.
    ui.send(b"\r")
    expect("Duplicate", 20, 30, 2)
    ui.send(b"\r")
    expect("Connect unavailable", 20, 65, 2)
    ui.send(b"\r")
    expect("Auto-join on", 3, 144)
    assert fixture.calls == [("toggle", TRAVEL)]
    ui.send(b"\rx\r")
    expect("Forget saved profile?")
    ui.send(b"\x1b")
    expect("Connect unavailable", 20, 65, 2)
    assert TRAVEL in fixture.profiles
    ui.send(b"\r\r")
    expect("Forgot saved profile", 3, 144)
    assert fixture.calls == [("toggle", TRAVEL), ("delete", TRAVEL)]
    assert TRAVEL not in fixture.profiles and WIRED in fixture.profiles


def offline_ansi(entry, work, env, fixture):
    config = work / "settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    with Pty([entry, "--config", config, "--renderer", "ansi"], work, size=(40, 14), env_extra=env) as ui:
        offline_actions(ui, lambda text, *_: ui.until(text.encode()), fixture)


def offline_pixel(entry, work, env, fixture):
    config = work / "settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    with pixel_view(entry, work, env, ["--config", str(config)]) as (ui, present, _):
        offline_actions(ui, present, fixture)


def long_lists(ui, expect, fixture):
    ui.send(b"ff\r")
    expect("Nearby 01", 20, 60, 2)
    ui.send(b"x" * 12)
    nearby = expect("Nearby 12", 20, 120, 2)
    ui.send(b"x")
    expect("Nearby 01", 20, 60, 2)
    ui.send(b"\r")
    expect("Saved 01", 20, 30, 2)
    ui.send(b"x" * 11)
    saved = expect("Saved 12", 20, 120, 2)
    ui.send(b"\r")
    expect(uuid(f"{SETTINGS_PATH}/112"), 20, 31)
    ui.send(b"\r")
    expect("Auto-join on", 3, 144)
    assert fixture.calls == [("toggle", f"{SETTINGS_PATH}/112")]
    return nearby, saved


def long_ansi(entry, work, env, fixture):
    config = work / "settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    with Pty([entry, "--config", config, "--renderer", "ansi"], work, size=(40, 14), env_extra=env) as ui:
        ui.until(b"Settings")
        long_lists(ui, lambda text, *_: ui.until(text.encode()), fixture)


def long_pixel(entry, work, env, fixture):
    config = work / "settings.ini"
    config.write_text("[navigation]\nstart_screen=settings\n")
    with pixel_view(entry, work, env, ["--config", str(config)]) as (ui, present, has_text):
        present("Settings", 3, 3, 2)
        nearby, saved = long_lists(ui, present, fixture)
        assert has_text(nearby, "Saved Networks", 20, 30, 2)
        for frame in (nearby, saved):
            def sample(x, y):
                at = (y * 320 + x) * 3
                return frame[at:at + 3]
            assert sample(8, 120) == sample(3, 156)
            assert sample(310, 140) != sample(310, 55 if frame is saved else 54)


def run(entry, drive, mode="nearby"):
    private = Gio.TestDBus.new(Gio.TestDBusFlags.NONE)
    private.up()
    address = private.get_bus_address()
    bus = Gio.DBusConnection.new_for_address_sync(
        address, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
        None, None)
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                  "RequestName", V("(su)", (NM, 0)), None, 0, -1, None)
    fixture = Fixture(bus, mode)
    loop = GLib.MainLoop()
    failures = []

    def driver():
        try:
            with tempfile.TemporaryDirectory() as work:
                drive(entry, Path(work), {"DBUS_SYSTEM_BUS_ADDRESS": address}, fixture)
        except Exception as error:
            failures.append(error)
        finally:
            GLib.idle_add(loop.quit)

    worker = Thread(target=driver)
    worker.start()
    loop.run()
    worker.join()
    if fixture.waiting_scan:
        fixture.waiting_scan.return_value(V("()", ()))
    bus.close_sync(None)
    private.down()
    if fixture.error:
        raise fixture.error
    if failures:
        raise failures[0]


if __name__ == "__main__":
    args = [Path(arg).resolve() for arg in sys.argv[1:]]
    run(args[0], ansi)
    run(args[1], pixel)
    run(args[1], live_home)
    for mode in ("no-ap", "scan-failed", "radio-off", "scanning"):
        run(args[0], offline_ansi, mode)
        run(args[1], offline_pixel, mode)
    run(args[0], long_ansi, "many")
    run(args[1], long_pixel, "many")
    print("Private D-Bus Wi-Fi checks passed in ANSI and pixel, including scrolling and unreachable profiles")
