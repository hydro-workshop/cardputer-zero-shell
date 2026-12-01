# Display assets

The pixel column masks encode 5×7 bitmap glyphs, with the least significant
bit at the top of each column. Icon and large ANSI clock rows use binary
strings. The palette is the existing eight ANSI colors in standard order.
These source values were extracted from the Cardputer UI at b4a1ac8.

The case-fold table preserves filename ordering from the handheld-tested Rust
release at 307eb9d. It was generated in code point order with Python 3.15.2
using Unicode 17.0 and is fixed so host Python versions produce the same
table. To update it deliberately, emit an entry for each Unicode code point
whose casefold result differs from its input, using hexadecimal Rust escapes
for the input and output code points.
