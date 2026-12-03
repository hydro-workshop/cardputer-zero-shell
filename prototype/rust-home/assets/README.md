# Display assets

The pixel column masks encode 5×7 bitmap glyphs, with the least significant
bit at the top of each column. Icon and large ANSI clock rows use binary
strings. The palette is the existing eight ANSI colors in standard order.
These source values were extracted from the Cardputer UI at b4a1ac8.

## Collage Home

The title paper and its single horizontal tape are baked from the reference
strip; the baker removes the yellow marks around Zero without adding an underline. The notes
are mask-rendered and have separate dirty rectangles, so
moving focus redraws only the departing and arriving notes. The status line
uses live time/date and battery, and an asynchronous NetworkManager sample
of the currently associated Wi-Fi access point.

Run `python3 generate-collage.py PRIVATE_REFERENCE.png --title-only`
from this directory to rebake the title sprites without changing type or icons. Pillow
and NumPy are authoring dependencies only. The authorized 1842×208 strip’s
SHA-256 is `140e4f427428a8d5033b0a5a30440d9fec97365a3a375abf9b214568d014ce6c`.
The checked-in RGB565 assets are ready for native builds.

Collage Home uses baked ASCII masks from Kalam Bold by Indian Type Foundry.
The label and status masks use 14 px and 13 px, respectively. Regenerate via
**python3 collage-type.py /path/to/Kalam-Bold.ttf**. The source font has SHA-256
**2f6576601db015d4f6c08678120277fc8510b98c06e932ce7a6a9cbff4cbdded**.
[Kalam source](https://github.com/google/fonts/tree/main/ofl/kalam) and the
[local OFL notice](Kalam-OFL.txt) document redistribution. Font loading and
rasterizing are asset-authoring steps. The title keeps the original hand-lettered collage art.

Run `python3 collage-notes.py` to rebake the four individually cut, tilted paper
textures and shadows. Pillow is needed only for authoring. Each runtime note
pixel uses two bytes for opacity, grain, and shadow; focus only changes its tint.

## Collage Apps

Run `python3 collage-sheet.py` to rebake the large torn notebook sheet. Both
layouts share the Home typography and status bar. The sheet packs two bytes
per pixel (opacity, grain and shadow); selection repaints only changed slots.

## Collage Lock

Run `python3 collage-clock.py /path/to/Kalam-Bold.ttf` with the same verified
Kalam font to bake the eleven large clock glyphs. The masks preserve a shared
baseline and are used directly; no font loading or scaling occurs at runtime.
