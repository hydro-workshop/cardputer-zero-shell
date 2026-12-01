#!/bin/sh
# Optional root-installed selector. The stock profile calls this at the same path.
python=/usr/local/bin/cardputer-zero-ui-python
rust=/usr/local/libexec/cardputer-zero-ui/cardputer-zero-ui-rust
marker=/etc/cardputer-zero-ui/rust-runtime

if [ -f "$marker" ] && [ -x "$rust" ]; then
    # A candidate that returned 75 has already restored the VT and requested sign-out.
    # exec preserves that result and avoids restarting an already-running session.
    exec "$rust" "$@"
fi
exec "$python" "$@"
