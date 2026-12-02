# Tab hold countdown

On updated Cardputer installations, the popup appears after the built-in Tab
key has been held for 500 ms. Its bar shows the time remaining in the original
three-second hold. The v1.6-alpha keyboard helper already supports this, so
no additional system update is needed for the popup delay.
Releasing early dismisses it without locking. The keyboard service still
decides when the screen locks; neither an animation nor a key repeat can lock it.

The Shell update runs as your account. It cannot replace the separately
installed, system-owned keyboard service. Until the service is updated,
Tab still locks as before and the Settings scrollbar change is active, but
there is no countdown.

## One-time companion update

This applies to the current Ground Zero system with the existing
`cardputer-console-keys.service` and its `/run/cardputer-gestures` setup.
Use the signed Shell release's `cardputer-console-keys` asset. Verify the
release pin against the one in [UPDATES.md](../UPDATES.md), verify
`SHA256SUMS.sig`, and check the asset hash before you install it. The file
is the Ground Zero helper from `bf5c18d` plus start/cancel signaling; it
does not grant the Shell access to the raw keyboard or change the daemon's
permissions. On older or customised keyboard daemons, review the changes
instead of overwriting the local implementation.

For the previous stock three-second helper, the installed file SHA-256 is
`ab1323ab5deb486a0f63ddfe3d2991a7be2837cd79648065670575df0b9f03eb`.
On that system, install the verified new asset and restart the service:

```sh
sudo install -o root -g root -m 0755 cardputer-console-keys /usr/local/libexec/cardputer-console-keys
sudo restorecon -F /usr/local/libexec/cardputer-console-keys
sudo systemctl restart cardputer-console-keys.service
```

Alternatively the same trusted file can be placed on the card offline.
This is a one-time system change, not part of routine password-free updates.
