"""Identify the built-in Cardputer V5 display from trusted sysfs."""
import os
from pathlib import Path
import sys

PANEL_COMPATIBLE = b"cardputerzero,st7789v_lcd"
SYS_GRAPHICS = Path("/sys/class/graphics")
SYS_DEVICES = Path("/sys/devices")
FB_MAJOR = 29
DRM_MAJOR = 226
SYS_DRM = Path("/sys/class/drm")
SPI_DEVICE = Path("/sys/bus/spi/devices/spi0.0")
PANEL_MODULE = Path("/sys/module/panel_mipi_dbi_m")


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


def drm_identity(entry, spi, devices, module):
    """Return a primary-node device number only for the bound V5 SPI driver."""
    try:
        device = (entry / "device").resolve(strict=True)
        if (device != spi.resolve(strict=True) or devices not in device.parents
                or device.name != "spi0.0"
                or (device / "driver/module").resolve(strict=True) != module):
            return None
        with (device / "of_node/compatible").open("rb") as stream:
            compatible = stream.read(4097)
        if len(compatible) > 4096 or compatible.split(b"\0")[:2] != [
                PANEL_COMPATIBLE, b"panel-mipi-dbi-m5stack"]:
            return None
        major, minor = map(int, (entry / "dev").read_text().split(":"))
        number = int(entry.name[4:])
        if major == DRM_MAJOR and minor == number and entry.name == f"card{number}":
            return os.makedev(major, minor)
    except (OSError, RuntimeError, ValueError, OverflowError):
        pass
    return None


def find_drm_panel(drm=SYS_DRM, devices=SYS_DEVICES, spi=SPI_DEVICE, module=PANEL_MODULE):
    candidates = []
    for number in range(64):
        entry = drm / f"card{number}"
        identity = drm_identity(entry, spi, devices, module)
        if identity is not None:
            candidates.append((entry, identity))
    if len(candidates) != 1:
        raise OSError("expected one DRM card for the bound Cardputer V5 SPI panel")
    return candidates[0]


def connected_drm_panel(entry):
    try:
        (connector,) = entry.parent.glob(f"{entry.name}-*")
        return (connector.name == f"{entry.name}-SPI-1"
                and connector.resolve(strict=True).parent == entry.resolve(strict=True)
                and (connector / "status").read_text().strip() == "connected")
    except (OSError, RuntimeError, ValueError):
        return False


def matches_drm_event(name, major, minor, **paths):
    if major != str(DRM_MAJOR) or name != f"card{minor}":
        return False
    try:
        entry, identity = find_drm_panel(**paths)
    except OSError:
        return False
    return name == entry.name and minor == str(os.minor(identity))


if __name__ == "__main__":
    if sys.argv[1:2] == ["drm"]:
        if len(sys.argv) != 5 or not matches_drm_event(*sys.argv[2:]):
            sys.exit(1)
        print("cardputer-v5-drm")
        sys.exit(0)
    if len(sys.argv) != 4 or not matches_event(*sys.argv[1:]):
        sys.exit(1)
    print("cardputer-v5-lcd")
