"""Run the unmodified Python entry point with a RAM-backed KMS presenter."""
import ctypes
import os
from pathlib import Path
import runpy
import struct
import sys

entry = Path(sys.argv[1]).resolve()
notification = int(sys.argv[2])
sys.argv = [str(entry), *sys.argv[3:], "--renderer", "pixel"]
sys.path.insert(0, str(entry.parent.parent / "libexec/cardputer-zero-ui"))
from cz_drm import Buffer
from cz_pixel import Renderer, WIDTH, HEIGHT, write_png

class Dirty:
    @staticmethod
    def dirty(_fd, _fb, clips, length):
        size = sum((clip.x2 - clip.x1) * (clip.y2 - clip.y1) * 2 for clip in clips[:length])
        os.write(notification, struct.pack("<Q", size))
        return 0

class Memory:
    active = True
    size = os.terminal_size((64, 21))

    def __init__(self):
        self.renderer = Renderer()
        assert self.renderer.surface.native is not None, "build the baseline native rasterizer"
        self.buffer = Buffer.__new__(Buffer)
        self.buffer.mapping = bytearray(WIDTH * HEIGHT * 2)
        self.buffer.pitch = WIDTH * 2
        self.buffer.bytes = 2
        self.buffer.fd = -1
        self.buffer.fb = ctypes.c_uint32(0)
        self.buffer.api = Dirty()

    def draw(self, ui, clock):
        damage = self.renderer.draw(ui, clock)
        if damage and (destination := os.environ.get("CZ_TEST_MEMORY_IMAGE")):
            write_png(destination, self.renderer.surface)
        return self.buffer.present(self.renderer.surface, damage)

    def blank(self):
        return self.buffer.present(self.renderer.surface, self.renderer.blank())

    def close(self):
        pass

main = runpy.run_path(str(entry))["main"]
main.__globals__["pixel_display"] = lambda _managed: Memory()
sys.exit(main())
