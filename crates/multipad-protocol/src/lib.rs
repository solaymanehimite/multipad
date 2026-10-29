//! JSON configuration and newline-delimited event types shared by Multipad
//! adapters and clients.

use multipad_core::{GestureConfig, GestureUpdate, ZONE_COUNT};
use serde::{Deserialize, Serialize};
use std::io::Read;
use thiserror::Error;

/// One selector zone's application and event mapping.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ZoneBinding {
    /// Niri application ID, or `*` to match every focused application.
    #[serde(default = "default_app")]
    pub app: String,
    /// Opaque event name consumed by socket clients.
    #[serde(default = "default_event")]
    pub event: String,
    /// Slider value at daemon startup.
    #[serde(default = "default_initial_value")]
    pub initial_value: f64,
}

impl ZoneBinding {
    /// Returns whether this binding accepts the focused application ID.
    #[must_use]
    pub fn accepts(&self, focused_app: &str) -> bool {
        self.app == "*" || self.app == focused_app
    }
}

fn default_app() -> String {
    "*".into()
}

fn default_event() -> String {
    "slider".into()
}

const fn default_initial_value() -> f64 {
    0.5
}

/// Complete `multipadd` configuration.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Config {
    /// Evdev path or `auto` to discover a touchpad.
    #[serde(default = "default_device")]
    pub device: String,
    /// Unix stream socket used for newline-delimited events.
    #[serde(default = "default_socket")]
    pub socket: String,
    /// Niri IPC socket. Omit or set to `null` to disable focus tracking.
    #[serde(default = "default_niri_socket")]
    pub niri_socket: Option<String>,
    /// Width of the left selector strip.
    #[serde(default = "default_left_zone_width")]
    pub left_zone_width: f64,
    /// Start of the right controller rail.
    #[serde(default = "default_right_rail_start")]
    pub right_rail_start: f64,
    /// Relative movement multiplier.
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f64,
    /// Exactly four selector zone bindings.
    pub zones: [ZoneBinding; ZONE_COUNT],
}

impl Config {
    /// Parses and validates configuration JSON from a reader.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for malformed JSON or invalid settings.
    pub fn from_reader(reader: impl Read) -> Result<Self, ConfigError> {
        let config: Self = serde_json::from_reader(reader)?;
        config.validate()?;
        Ok(config)
    }

    /// Parses and validates configuration JSON from a string.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for malformed JSON or invalid settings.
    pub fn from_json(json: &str) -> Result<Self, ConfigError> {
        Self::from_reader(json.as_bytes())
    }

    /// Produces the pure state machine's settings.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when gesture geometry or sensitivity is invalid.
    pub fn gesture_config(&self) -> Result<GestureConfig, ConfigError> {
        let initial_values = std::array::from_fn(|index| self.zones[index].initial_value);
        GestureConfig::new(
            self.left_zone_width,
            self.right_rail_start,
            self.sensitivity,
            initial_values,
        )
        .map_err(ConfigError::Gesture)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.device.trim().is_empty() {
            return Err(ConfigError::EmptyDevice);
        }
        if self.socket.trim().is_empty() {
            return Err(ConfigError::EmptySocket);
        }
        for (index, zone) in self.zones.iter().enumerate() {
            if zone.app.trim().is_empty() {
                return Err(ConfigError::EmptyApp(index));
            }
            if zone.event.trim().is_empty() {
                return Err(ConfigError::EmptyEvent(index));
            }
            if !zone.initial_value.is_finite() {
                return Err(ConfigError::InitialValue(index));
            }
        }
        self.gesture_config()?;
        Ok(())
    }
}

fn default_device() -> String {
    "auto".into()
}

fn default_socket() -> String {
    "$XDG_RUNTIME_DIR/multipadd.sock".into()
}

#[allow(clippy::unnecessary_wraps)]
fn default_niri_socket() -> Option<String> {
    // Serde needs an Option-returning default to distinguish omission from null.
    Some("$NIRI_SOCKET".into())
}

const fn default_left_zone_width() -> f64 {
    0.20
}

const fn default_right_rail_start() -> f64 {
    0.80
}

const fn default_sensitivity() -> f64 {
    1.0
}

/// Invalid JSON or invalid daemon settings.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The JSON document could not be decoded.
    #[error("invalid configuration JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Gesture geometry or sensitivity is invalid.
    #[error(transparent)]
    Gesture(#[from] multipad_core::ConfigError),
    /// The device selector is empty.
    #[error("device must be an evdev path or 'auto'")]
    EmptyDevice,
    /// The event socket path is empty.
    #[error("socket must not be empty")]
    EmptySocket,
    /// A zone has no application matcher.
    #[error("zone {0} has an empty app matcher")]
    EmptyApp(usize),
    /// A zone has no event name.
    #[error("zone {0} has an empty event name")]
    EmptyEvent(usize),
    /// An initial value is not finite.
    #[error("zone {0} initial_value must be finite")]
    InitialValue(usize),
}

/// One event written to clients as a line of JSON.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GestureEvent {
    /// Opaque event name from the selected zone binding.
    pub event: String,
    /// Configured application matcher.
    pub app: String,
    /// Focused niri application ID at the time of the update.
    pub focused_app: String,
    /// Focused window title at the time of the update.
    pub title: String,
    /// Zero-based selector zone.
    pub zone: usize,
    /// Slider value after the update.
    pub value: f64,
    /// Applied relative change. Up is positive and down is negative.
    pub delta: f64,
    /// Event lifecycle phase. Currently always `update`.
    pub phase: &'static str,
}

impl GestureEvent {
    /// Combines a state machine update, zone binding, and focused window.
    #[must_use]
    pub fn new(
        update: GestureUpdate,
        binding: &ZoneBinding,
        focused_app: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            event: binding.event.clone(),
            app: binding.app.clone(),
            focused_app: focused_app.into(),
            title: title.into(),
            zone: update.zone,
            value: update.value,
            delta: update.delta,
            phase: "update",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_CONFIG: &str = r#"{
        "zones": [
            {"app":"org.example.editor","event":"font_size"},
            {"app":"*","event":"volume"},
            {"app":"org.example.editor","event":"zoom"},
            {"app":"org.example.editor","event":"opacity","initial_value":0.8}
        ]
    }"#;

    #[test]
    fn defaults_make_a_minimal_config_runnable() {
        let config = Config::from_json(MINIMAL_CONFIG).unwrap();
        assert_eq!(config.device, "auto");
        assert_eq!(config.socket, "$XDG_RUNTIME_DIR/multipadd.sock");
        assert!((config.zones[3].initial_value - 0.8).abs() < f64::EPSILON);
        assert!((config.gesture_config().unwrap().initial_values[3] - 0.8).abs() < f64::EPSILON);
    }

    #[test]
    fn exactly_four_zones_are_required() {
        let json = r#"{"zones":[{"app":"*","event":"one"}]}"#;
        assert!(matches!(Config::from_json(json), Err(ConfigError::Json(_))));
    }

    #[test]
    fn application_matching_supports_exact_ids_and_wildcards() {
        let config = Config::from_json(MINIMAL_CONFIG).unwrap();
        assert!(config.zones[0].accepts("org.example.editor"));
        assert!(!config.zones[0].accepts("org.example.other"));
        assert!(config.zones[1].accepts("org.example.other"));
    }

    #[test]
    fn event_json_keeps_the_existing_wire_contract() {
        let binding = ZoneBinding {
            app: "krita".into(),
            event: "brush_size".into(),
            initial_value: 0.5,
        };
        let event = GestureEvent::new(
            GestureUpdate {
                zone: 2,
                value: 0.6,
                delta: 0.1,
            },
            &binding,
            "krita",
            "Painting.kra",
        );
        let value = serde_json::to_value(event).unwrap();

        assert_eq!(value["event"], "brush_size");
        assert_eq!(value["app"], "krita");
        assert_eq!(value["focused_app"], "krita");
        assert_eq!(value["title"], "Painting.kra");
        assert_eq!(value["zone"], 2);
        assert_eq!(value["phase"], "update");
    }
}
