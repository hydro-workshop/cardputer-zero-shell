"""Identify the built-in Cardputer V5 display from trusted sysfs."""
import os
from pathlib import Path
import sys

PANEL_COMPATIBLE = b"cardputerzero,st7789v_lcd"
SYS_GRAPHICS = Path("/sys/class/graphics")
SYS_DEVICES = Path("/sys/devices")
FB_MAJOR = 29


def panel_identity(entry, devices):
    """Return the framebuffer device number only for the V5 DT ancestor."""
    try:
        device = (entry / "device").resolve(strict=True)
    except (OSError, RuntimeError):
        return None
    for parent in (device, *device.parents):
        if parent == devices or devices not in parent.parents:
            break
        try:
            with (parent / "of_node/compatible").open("rb") as stream:
                compatible = stream.read(4097)
        except OSError:
            continue
        if len(compatible) <= 4096 and PANEL_COMPATIBLE in compatible.split(b"\0"):
            try:
                major, minor = (int(number) for number in (entry / "dev").read_text().split(":"))
                if major == FB_MAJOR and minor == int(entry.name[2:]):
                    return os.makedev(major, minor)
            except (OSError, ValueError, OverflowError):
                pass
            return None
    return None


def find_panel(graphics=SYS_GRAPHICS, devices=SYS_DEVICES):
    candidates = []
    for number in range(32):
        entry = graphics / f"fb{number}"
        identity = panel_identity(entry, devices)
        if identity is not None:
            candidates.append((entry, number, identity))
    if len(candidates) != 1:
        raise OSError("expected one framebuffer for the built-in Cardputer V5 LCD")
    return candidates[0]


def matches_event(name, major, minor, graphics=SYS_GRAPHICS, devices=SYS_DEVICES):
    """Check the exact udev event against the unique matching framebuffer."""
    if major != str(FB_MAJOR) or name != f"fb{minor}" or name not in {f"fb{n}" for n in range(32)}:
        return False
    try:
        entry, number, _ = find_panel(graphics, devices)
    except OSError:
        return False
    return name == entry.name and minor == str(number)


if __name__ == "__main__":
    if len(sys.argv) != 4 or not matches_event(*sys.argv[1:]):
        sys.exit(1)
    print("cardputer-v5-lcd")
