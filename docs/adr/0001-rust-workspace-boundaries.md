# Split the Rust rewrite by runtime boundary

Multipad uses five workspace packages: a pure gesture state machine, Linux evdev input, niri focus tracking, shared config and wire types, and the `multipadd` executable. A single crate would contain less plumbing, but these boundaries keep hardware and compositor code out of deterministic gesture tests while still producing one daemon binary for installation.
