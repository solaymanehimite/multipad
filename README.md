# multipad

Multipad turns a two-contact touchpad gesture into four application-aware sliders on Linux.

- Hold one contact in one of four zones along the left edge.
- Place a second contact in the right rail.
- Move the controller contact up to increase the selected value or down to decrease it.
- The first matching frame only arms the gesture, so absolute contact position never causes a jump.
- Bind each zone to a niri `app_id` and an opaque event name.
- Receive updates as newline-delimited JSON over a Unix socket.

The daemon reads raw evdev multitouch coordinates because libinput does not expose the per-contact absolute positions needed by the edge zones.

## Build and install

You need a Rust 1.85 or newer toolchain. There are no system library dependencies.

```sh
cargo build --release
cargo install --locked --path crates/multipadd
```

The installed `multipadd` is one binary. It does not need Python.

The daemon needs read access to `/dev/input/event*`. On distributions that use the `input` group:

```sh
sudo usermod -aG input "$USER"
```

Log out and back in after changing groups. Membership in `input` permits reading all input devices, so do not grant it to untrusted accounts.

Check device discovery and configuration before starting the daemon:

```sh
multipadd --list-devices
mkdir -p ~/.config/multipad
cp examples/config.json ~/.config/multipad/config.json
multipadd --config ~/.config/multipad/config.json --check
```

Then run it:

```sh
multipadd --config ~/.config/multipad/config.json
```

`device: "auto"` selects the first readable type-B multitouch pointer device. Set `device` to a stable `/dev/input/by-path/...-event-mouse` path if the machine has more than one compatible touchpad.

## Configuration

```json
{
  "device": "auto",
  "socket": "$XDG_RUNTIME_DIR/multipadd.sock",
  "niri_socket": "$NIRI_SOCKET",
  "left_zone_width": 0.20,
  "right_rail_start": 0.80,
  "sensitivity": 1.0,
  "zones": [
    { "app": "*", "event": "volume" },
    { "app": "*", "event": "brightness" },
    { "app": "krita", "event": "brush_size" },
    { "app": "krita", "event": "opacity", "initial_value": 0.75 }
  ]
}
```

Paths support `~`, `$NAME`, and `${NAME}` expansion. The four zones run from top to bottom. Their array indexes and emitted zone numbers are `0` through `3`.

`app` must equal the focused niri window's `app_id`. Use `"*"` for every application. Find the current ID with:

```sh
niri msg --json focused-window
```

Set `niri_socket` to `null` to disable niri integration. In that mode only `"*"` bindings match.

Each slider starts at `0.5`. Set `initial_value` on a zone to change it. Values and applied deltas are clamped so values remain between `0` and `1`.

## Socket protocol

Every connected Unix stream client receives one compact JSON object per line:

```json
{"event":"brush_size","app":"krita","focused_app":"krita","title":"Painting.kra","zone":2,"value":0.53,"delta":0.012,"phase":"update"}
```

Inspect events with:

```sh
socat - UNIX-CONNECT:"$XDG_RUNTIME_DIR/multipadd.sock"
```

The daemon also writes the same lines to standard output. A slow or disconnected socket client is removed without stopping input processing.

## Run as a user service

The checked-in user service points to the Cargo-installed binary at `~/.cargo/bin/multipadd`. Install the unit with:

```sh
mkdir -p ~/.config/systemd/user
cp packaging/systemd/multipadd.service ~/.config/systemd/user/
systemctl --user daemon-reload
```

Niri's socket path must be present in the systemd user manager environment before starting the service:

```sh
systemctl --user import-environment NIRI_SOCKET XDG_RUNTIME_DIR
systemctl --user enable --now multipadd.service
```

If niri's socket path changes after a compositor restart, import the new value and restart `multipadd`. You can run both commands from niri's `spawn-at-startup` configuration so each compositor session refreshes the path.

## Krita bridge

Krita exposes its brush API to Python plugins, so `krita-plugin/` remains a small Python client. The gesture engine, Linux input reader, niri integration, protocol, and daemon are Rust.

The plugin maps `brush_size` events to active brush size and `opacity` events to active brush opacity. Build its importer zip with:

```sh
cd krita-plugin
./package.sh
```

See [`krita-plugin/README.md`](krita-plugin/README.md) for installation details.

## Workspace

- `multipad-core`: pure gesture state machine
- `multipad-evdev`: Linux type-B multitouch adapter and device discovery
- `multipad-niri`: focused-window event-stream client
- `multipad-protocol`: JSON config and event types
- `multipadd`: daemon and Unix socket server

The split keeps the gesture tests independent of Linux devices and niri. Installation still produces one executable.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

MIT. See [`LICENSE`](LICENSE).
