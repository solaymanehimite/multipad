# multipad

A small, dependency-free Python library for a four-zone, two-finger touchpad gesture.

The core is deliberately independent of Linux, libinput, niri, Quickshell, and any transport:

- one touch in the left edge selects one of four zones;
- a second touch in the right rail controls that zone;
- moving up increases the value;
- moving down decreases the value;
- the first two-finger frame only arms the gesture, so absolute position never causes a jump;
- each zone can bind to an application and an opaque event name.

The Linux adapter in `cleartouchd` can convert evdev coordinates to normalized `Touch` objects and send the resulting `GestureEvent` objects over its Unix socket.

## Install

From this directory:

```sh
python3 -m pip install -e .
```

No runtime dependencies are required.

## Use

```python
from multipad import GestureConfig, MultiAppGesture, Touch

config = GestureConfig.from_mapping({
    "sensitivity": 1.0,
    "zones": [
        {"app": "org.mozilla.firefox", "event": "volume"},
        {"app": "org.mozilla.firefox", "event": "brightness"},
        {"app": "*", "event": "custom_3"},
        {"app": "org.example.editor", "event": "font_size"},
    ],
})

gesture = MultiAppGesture(config)

# Coordinates must be normalized to 0..1 by the device adapter.
frame = [
    Touch(slot=0, x=0.05, y=0.10),  # left zone 1
    Touch(slot=1, x=0.95, y=0.50),  # right rail
]
gesture.update(frame, focused_app="org.mozilla.firefox")  # arms only

event = gesture.update(
    [Touch(0, 0.05, 0.10), Touch(1, 0.95, 0.40)],
    focused_app="org.mozilla.firefox",
)
if event:
    print(event.as_dict())
```

`GestureEvent.delta` is signed: positive means upward movement and negative means downward movement. `GestureEvent.value` is clamped to `0..1`.

## Configuration

See [`examples/config.json`](examples/config.json). `app` matches the focused application ID; use `"*"` for every application. `event` is intentionally opaque so Quickshell or an application can decide what it means.

## Krita bridge

The `krita-plugin/` directory contains an installable Krita Python plugin. It maps slider 3 to brush size and slider 4 to brush opacity. Build its importer zip with:

```sh
cd krita-plugin
./package.sh
```

## Tests

```sh
PYTHONPATH=src python3 -m unittest discover -s tests -v
```

## License

MIT. See [`LICENSE`](LICENSE).
