#!/usr/bin/env python3
"""Bake the Apps torn sheet and subtle grain; no on-device texture generation."""
from pathlib import Path
from random import Random
from PIL import Image, ImageDraw, ImageFilter

W,H,S = 308,142,3
rng = Random(71038)
a = Image.new("L", (W*S,H*S))
edge = [(3,5),(12,4),(24,2),(43,3),(55,1),(76,3),(101,2),(119,3),
        (138,1),(167,2),(191,1),(207,3),(228,1),(255,2),(276,1),(304,3),
        (303,15),(306,25),(304,37),(306,49),(305,67),(307,83),(305,104),
        (306,120),(304,136),(293,137),(280,136),(258,139),(244,137),(227,139),
        (199,138),(178,140),(155,138),(133,139),(114,137),(92,140),(72,138),
        (53,139),(40,137),(23,139),(15,137),(3,138),(4,122),(1,107),(3,89),
        (1,70),(3,51),(1,34),(4,25),(2,17),(4,12)]
ImageDraw.Draw(a).polygon([(x*S,y*S) for x,y in edge],fill=255)
shadow = Image.new("L",a.size)
shadow.paste(a,(S,2*S))
shadow = shadow.filter(ImageFilter.GaussianBlur(1.2*S))
coarse = Image.new("L",(34,17))
coarse.putdata([rng.randint(90,166) for _ in range(34*17)])
grain = coarse.resize((W,H),Image.Resampling.BICUBIC).tobytes()
down = lambda i:i.resize((W,H),Image.Resampling.LANCZOS).tobytes()
out = bytearray()
for alpha, shade, cast in zip(down(a),grain,down(shadow)):
    shade = min(255,max(0,shade+rng.randint(-10,10)))
    out.extend((alpha,(shade & 240) | (cast >> 4)))
Path(__file__).with_name("collage-sheet.bin").write_bytes(out)
