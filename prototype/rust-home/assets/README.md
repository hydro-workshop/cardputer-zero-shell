# Display assets

The pixel column masks encode 5×7 bitmap glyphs, with the least significant
bit at the top of each column. Icon and large ANSI clock rows use binary
strings. The palette is the existing eight ANSI colors in standard order.
These source values were extracted from the Cardputer UI at b4a1ac8.

## Collage Home

The native Home retains the owner reference’s paper and tape artwork. The
four shortcut masks are separately cropped from the Home panel. The asset
baker removes the mock labels and icons by borrowing neighboring paper
texture. It retains the reference’s teal paper for Apps and follows each
other shortcut’s torn contour when that shortcut has focus. Gold tape follows
focus. The charcoal theme and live status line remain part of the launcher.

Run `python3 collage-cards.py PRIVATE_REFERENCE.png` from this assets directory
to reproduce the shortcut textures using the authorized 1842×208 strip.
Pillow and NumPy are needed only when rebaking art. The strip's SHA-256 is
`140e4f427428a8d5033b0a5a30440d9fec97365a3a375abf9b214568d014ce6c`.
The earlier `generate-collage.py` rebuilds the title and text masks separately.
The checked-in RGB565 assets are ready for native builds.

Each art crop scales uniformly so the wide reference is reflowed without
stretching it to 320×170. The status line uses live time, date, network and
battery. Apps, Term, System and Settings use the Shell’s actual labels and
icons. Their staggered paper bounds and focus tape are contained in four
independent dirty rectangles.

Run **python3 collage-type.py** to regenerate the shortcut labels and icons
from the existing masks. The face keeps its original letter height with
narrower advances. The contents use a consistent centered icon-and-label
stack with space reserved around the paper edges. Custom labels are fitted
to the paper with an ellipsis when needed.

Collage Home uses baked ASCII masks from Kalam Bold by Indian Type Foundry.
The label and status masks use 14 px and 13 px, respectively. Regenerate via
**python3 collage-type.py /path/to/Kalam-Bold.ttf**. The source font has SHA-256
**2f6576601db015d4f6c08678120277fc8510b98c06e932ce7a6a9cbff4cbdded**.
[Kalam source](https://github.com/google/fonts/tree/main/ofl/kalam) and the
[local OFL notice](Kalam-OFL.txt) document redistribution. Font loading and
rasterizing are asset-authoring steps. The title remains the original collage
art; only the location of its tape changes.
