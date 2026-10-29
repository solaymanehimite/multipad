# Multipad Krita plugin

This plugin connects Krita to the `multipadd` Unix socket.

- `brush_size` changes the active brush size.
- `opacity` changes active brush opacity.
- Positive deltas increase values and negative deltas decrease them.
- The plugin reconnects once per second when the daemon is unavailable.

## Install from a zip

1. Run `./package.sh` in this directory.
2. In Krita, open **Tools > Scripts > Import Python Plugin**.
3. Select `dist/multipad_krita.zip`.
4. Restart Krita.
5. Enable **Multipad Gesture Controls** under **Settings > Configure Krita > Python Plugin Manager**.
6. Restart Krita again.

The zip has Krita's required layout: a matching `.desktop` file beside the `multipad_krita/` package.

## Socket path

The plugin checks `MULTIPADD_SOCKET`, then the old `CLEARTOUCHD_SOCKET` name for compatibility. Otherwise it uses `$XDG_RUNTIME_DIR/multipadd.sock`, matching the example daemon config.

Set a custom path before starting Krita if needed:

```sh
export MULTIPADD_SOCKET="$HOME/.cache/multipadd.sock"
```

## Zone bindings

Configure the third and fourth selector zones with Krita's actual niri application ID:

```json
{ "app": "krita", "event": "brush_size" },
{ "app": "krita", "event": "opacity" }
```

Check the ID while Krita is focused:

```sh
niri msg --json focused-window
```

The plugin uses Krita's `activeView().brushSize()` and `activeView().opacity()` APIs. Brush size is clamped to `1..1000`; opacity is clamped to `0..1`.
