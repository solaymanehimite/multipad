# Implement the small niri IPC subset locally

The daemon reads niri's JSON event stream directly and handles only window list, focus, change, and close events. The official `niri-ipc` crate is GPL-3.0-or-later and follows niri's non-stable version numbering, so depending on it would change this project's MIT distribution terms and couple each release to one niri version. The local parser ignores unknown events and fields so additive protocol changes do not break focus tracking.
