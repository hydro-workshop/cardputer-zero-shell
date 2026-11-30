"""Real KMS and VT probe launched as PID 1 in the disposable QEMU virt fixture."""
import fcntl
import os
from pathlib import Path
import runpy
import select
import signal
import socket
import sys
import termios
import time
import traceback

sys.path.insert(0, "/probe/libexec/cardputer-zero-ui")
import cz_drm as kms
from cz_fbdev import KDGETMODE, VT_GETMODE, ioread

CARD = "/dev/dri/card1"
ENTRY = Path("/sys/class/drm/card1")
UID = 65000
SESSION = Path("/run/systemd/sessions/c99")
CGROUP = Path("/sys/fs/cgroup/user.slice/user-65000.slice/session-c99.scope")
VT_ACTIVATE, VT_WAITACTIVE = 0x5606, 0x5607


def channel():
    return socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)


def send(sock, message):
    sock.sendall(str(message).encode())


def receive(sock):
    if not select.select((sock,), (), (), 90)[0]:
        raise RuntimeError("probe protocol timed out")
    return sock.recv(8192).decode()


def observe(fd, api):
    with kms.owned(api.get_res(fd), api.free_res, "resources") as resources:
        crtc = resources.crtcs[0]
    with kms.owned(api.get_crtc(fd, crtc), api.free_crtc, "state") as current:
        return current.buffer_id


def holder(sock):
    os.setgroups([])
    os.setgid(UID)
    os.setuid(UID)
    api = kms.DRM()
    fd = os.open(CARD, os.O_RDWR)
    while True:
        command = receive(sock)
        if command == "q":
            return
        assert command == "read"
        send(sock, observe(fd, api))


def seat_state(active):
    replacement = SESSION.with_name(".c99")
    replacement.write_text(f"UID={UID}\nSEAT=seat0\nVTNR=1\nREMOTE=0\nACTIVE={int(active)}\n")
    replacement.replace(SESSION)


def ui(sock):
    (CGROUP / "cgroup.procs").write_text(str(os.getpid()))
    os.setsid()
    tty = os.open("/dev/tty1", os.O_RDWR)
    fcntl.ioctl(tty, termios.TIOCSCTTY, 0)
    os.tcsetpgrp(tty, os.getpgrp())
    os.setgroups([])
    os.setgid(UID)
    os.setuid(UID)
    os.dup2(tty, 0)
    os.dup2(tty, 1)
    os.environ["TERM"] = "linux"
    assert os.getuid() == UID
    tty_before = ioread(tty, VT_GETMODE, "=BBhhh")
    text_before = ioread(tty, KDGETMODE, "=i")

    # QEMU simpledrm surrogate. Preserve all real device, mode and VT ioctls.
    kms.find_drm_panel = lambda: (ENTRY, os.stat(CARD).st_rdev)
    kms.connected_drm_panel = lambda entry: entry == ENTRY
    original_api = kms.DRM

    def simpledrm():
        api = original_api()
        get_connector = api.get_connector

        def surrogate(fd, connector):
            result = get_connector(fd, connector)
            if result:
                result.contents.connector_type = kms.SPI
            return result

        api.get_connector = surrogate
        return api

    kms.DRM = simpledrm
    read_wake, write_wake = os.pipe2(os.O_NONBLOCK)
    signal.set_wakeup_fd(write_wake)
    for signo in (kms.RELEASE, kms.ACQUIRE):
        signal.signal(signo, lambda *_: None)
    entry = runpy.run_path("/probe/bin/cardputer-zero-ui")
    assert entry["on_console"]()
    display = entry["pixel_display"](managed=True)
    assert isinstance(display, kms.Display)
    interface = entry["Interface"](entry["DEFAULT_CONFIG"].copy(), True, [])
    interface.size = display.size
    interface.status = entry["collect_status"](True)
    now = time.gmtime(entry["SAMPLE_TIME"])
    console_fb = display.scanout.original.buffer_id
    own_fb = display.scanout.buffer.fb.value
    frame_bytes = kms.WIDTH * kms.HEIGHT * display.scanout.buffer.bytes
    assert display.draw(interface, now) == frame_bytes
    assert display.draw(interface, now) == 0
    interface.move("down", display.size.columns)
    assert 0 < display.draw(interface, now) < frame_bytes
    send(sock, f"{console_fb} {own_fb} {display.scanout.buffer.bytes * 8}")
    try:
        while True:
            ready = select.select((sock, read_wake), (), (), 90)[0]
            if read_wake in ready:
                for signo in os.read(read_wake, 1024):
                    display.signal(signo)
                    if signo == kms.RELEASE:
                        assert not display.active and display.scanout is None
                        assert display.draw(interface, now) == display.blank() == 0
                        send(sock, "released")
                    elif signo == kms.ACQUIRE:
                        assert display.active and display.scanout.original.buffer_id == console_fb
                        copied = display.draw(interface, now)
                        assert copied == kms.WIDTH * kms.HEIGHT * display.scanout.buffer.bytes
                        send(sock, f"redrawn {display.scanout.buffer.fb.value}")
            if sock in ready:
                assert receive(sock) == "quit"
                break
            if not ready:
                raise RuntimeError("UI missed VT event")
    finally:
        display.close()
    assert ioread(tty, VT_GETMODE, "=BBhhh") == tty_before
    assert ioread(tty, KDGETMODE, "=i") == text_before
    send(sock, "closed")

    assert receive(sock) == "fail-start"
    real_start = kms.Scanout.start

    def fail_start(scanout):
        real_start(scanout)
        raise OSError("injected post-modeset startup failure")

    kms.Scanout.start = fail_start
    try:
        entry["pixel_display"](managed=True)
    except OSError as exc:
        assert "injected post-modeset startup failure" in str(exc), exc
    else:
        raise RuntimeError("fixture did not exercise startup failure")
    assert ioread(tty, VT_GETMODE, "=BBhhh") == tty_before
    assert ioread(tty, KDGETMODE, "=i") == text_before
    send(sock, "failed-start-restored")


def spawn(target):
    parent, child = channel()
    pid = os.fork()
    if pid:
        child.close()
        return parent, pid
    parent.close()
    try:
        target(child)
    except BaseException:
        traceback.print_exc()
        os._exit(1)
    os._exit(0)


def main():
    SESSION.parent.mkdir(parents=True)
    (SESSION.parent.parent / "seats").mkdir()
    CGROUP.mkdir(parents=True)
    seat_state(True)
    assert not os.path.exists("/proc/fb") and not os.path.exists("/dev/fb1")
    vt = os.open("/dev/tty0", os.O_RDWR)

    def activate(number):
        fcntl.ioctl(vt, VT_ACTIVATE, number)
        fcntl.ioctl(vt, VT_WAITACTIVE, number)

    activate(1)
    os.chown(CARD, UID, UID)
    os.chown("/dev/tty1", UID, UID)
    app, child_pid = spawn(ui)
    first = receive(app)
    assert first, "UI failed before first draw"
    initial, app_fb, bpp = map(int, first.split())
    print(f"KMS kernel={os.uname().release} initial={initial} app={app_fb} bpp={bpp}", flush=True)
    observer, observer_pid = spawn(holder)

    def expected(fb):
        send(observer, "read")
        actual = receive(observer)
        assert int(actual) == fb, (fb, actual)

    assert initial != app_fb
    expected(app_fb)
    seat_state(False)
    activate(2)
    assert receive(app) == "released"
    expected(initial)
    print("PASS VT2 console scanout restored while independent fd held; inactive draw/blank skipped", flush=True)
    os.chown(CARD, 0, 0)
    mode = os.stat(CARD).st_mode & 0o777
    os.chmod(CARD, 0o600)
    activate(1)
    assert not select.select((app,), (), (), 0.15)[0], "returned before session became active"
    seat_state(True)
    assert not select.select((app,), (), (), 0.15)[0], "returned before device access returned"
    os.chown(CARD, UID, UID)
    os.chmod(CARD, mode)
    refreshed = receive(app)
    assert refreshed.startswith("redrawn "), refreshed
    own_fb = int(refreshed.split()[1])
    assert own_fb != initial
    expected(own_fb)
    print("PASS VT1 reacquired after delayed active session and device access; complete pixel redraw committed", flush=True)
    send(app, "quit")
    assert receive(app) == "closed"
    expected(initial)
    print("PASS normal close restored CRTC and VT with independent fd still held", flush=True)
    send(app, "fail-start")
    assert receive(app) == "failed-start-restored"
    expected(initial)
    print("PASS failed startup restored CRTC and VT with independent fd still held", flush=True)
    assert os.waitpid(child_pid, 0)[1] == 0
    send(observer, "q")
    assert os.waitpid(observer_pid, 0)[1] == 0
    print("STOCK_FEDORA_DRM_VT_PROBE_PASS", flush=True)



if __name__ == "__main__":
    if (os.getpid() != 1 or Path("/sys/firmware/devicetree/base/model").read_bytes() != b"linux,dummy-virt\0"
            or Path("/sys/class/drm/card1/device").resolve().name != "60000000.framebuffer"):
        raise SystemExit("run only as the init of the disposable QEMU fixture")
    try:
        main()
    except BaseException:
        traceback.print_exc()
    finally:
        with open("/proc/sysrq-trigger", "w") as reset:
            reset.write("b")
