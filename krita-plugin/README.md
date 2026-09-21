# Multipad Krita plugin

Connects Krita to [`cleartouchd`](../../cleartouchd) through its Unix socket.

- Slider 3 (`brush_size`) changes the active brush size.
- Slider 4 (`opacity`) changes the active brush opacity.
- Positive deltas increase values; negative deltas decrease them.
- The plugin reconnects automatically when `cleartouchd` starts later.

## Install from a zip

1. Run `./package.sh`.
2. In Krita, open **Tools → Scripts → Import Python Plugin**.
3. Select `dist/multipad_krita.zip`.
4. Restart Krita.
5. Enable **Multipad Gesture Controls** under **Settings → Configure Krita → Python Plugin Manager**.
6. Restart Krita again.

The zip has Krita's required layout: a matching `.desktop` file beside the `multipad_krita/` Python package.

## Socket path

The default socket is:

```text
/home/solaymanehimite/.cache/cleartouchd.sock
```

Override it before starting Krita if needed:

```sh
export CLEARTOUCHD_SOCKET=/home/solaymanehimite/.cache/cleartouchd.sock
```

## Configuration

In `~/Dev/cleartouchd/config.json`, configure the bindings using Krita's actual niri app ID:

```json
{ "app": "krita", "event": "brush_size" },
{ "app": "krita", "event": "opacity" }
```

Check the app ID with:

```sh
niri msg --json focused-window
```

The plugin uses Krita's `activeView().brushSize()` / `setBrushSize()` and `opacity()` / `setOpacity()` APIs. Adjust `BRUSH_SIZE_SENSITIVITY` in `multipad_krita.py` if brush-size changes are too fast or too slow.
