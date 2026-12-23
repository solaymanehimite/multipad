# Multipad

A Linux trackpad gesture daemon that turns touch input into configurable events.

Multipad reads multitouch input from an evdev device and sends JSON events to local clients over a Unix socket. Its current gesture maps touchpad movement to four relative slider values.

## Requirements

- Linux
- Rust 1.85 or newer
- A compatible type-B multitouch touchpad
- Read access to the touchpad's `/dev/input/event*` device
- Optional: Niri, for matching gestures to the focused application

On systems that use the `input` group, you can grant your user access with:

```sh
sudo usermod -aG input "$USER"
```

Log out and back in after changing group membership. Members of `input` can read all input devices.

## Build and run

From the repository root:

```sh
cargo build --release
cargo install --locked --path crates/multipadd
```

Find a compatible touchpad and create a config file:

```sh
multipadd --list-devices
mkdir -p ~/.config/multipad
cp examples/config.json ~/.config/multipad/config.json
multipadd --config ~/.config/multipad/config.json --check
```

Start the daemon:

```sh
multipadd --config ~/.config/multipad/config.json
```

Set `device` to `"auto"` to use the first compatible touchpad, or specify a `/dev/input/event*` path.

## Configuration

The four entries in `zones` map touchpad zones, from top to bottom, to event names:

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

Use `"*"` to match every application. App-specific matching uses Niri's focused-window information. Set `"niri_socket": null` to disable Niri integration; with it disabled, only wildcard bindings match.

Slider values start at `0.5` unless you set `initial_value`. Values stay between `0` and `1`. Moving the controller finger up increases the value; moving it down decreases it.

## Socket events

Clients connect to the configured Unix socket. Multipad sends one JSON object per line when a slider changes:

```json
{"event":"brush_size","app":"krita","focused_app":"krita","title":"Painting.kra","zone":2,"value":0.53,"delta":0.012,"phase":"update"}
```

The `event` name comes from the zone binding. `delta` is the applied change, and `value` is the updated slider value.

## Run as a user service

After installing the binary and config, install the systemd unit:

```sh
mkdir -p ~/.config/systemd/user
cp packaging/systemd/multipadd.service ~/.config/systemd/user/
systemctl --user daemon-reload
```

For Niri integration, import its socket path before starting the service:

```sh
systemctl --user import-environment NIRI_SOCKET XDG_RUNTIME_DIR
systemctl --user enable --now multipadd.service
```

## Development

Run the workspace checks from the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
