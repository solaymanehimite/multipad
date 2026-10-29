//! Pure state machine for the four-zone Multipad gesture.
//!
//! This crate knows nothing about Linux input devices, window managers, JSON,
//! or sockets. Adapters feed it normalized touch frames and consume slider
//! updates.

use thiserror::Error;

/// The gesture always exposes four selector zones.
pub const ZONE_COUNT: usize = 4;
const MINIMUM_DELTA: f64 = 0.000_001;

/// Geometry and value settings used by [`Gesture`].
#[derive(Clone, Debug, PartialEq)]
pub struct GestureConfig {
    /// Inclusive right edge of the selector strip, in normalized coordinates.
    pub left_zone_width: f64,
    /// Inclusive left edge of the controller rail, in normalized coordinates.
    pub right_rail_start: f64,
    /// Multiplier applied to relative vertical controller movement.
    pub sensitivity: f64,
    /// Initial slider value for each selector zone.
    pub initial_values: [f64; ZONE_COUNT],
}

impl GestureConfig {
    /// Builds and validates gesture settings.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when geometry or sensitivity is invalid.
    pub fn new(
        left_zone_width: f64,
        right_rail_start: f64,
        sensitivity: f64,
        mut initial_values: [f64; ZONE_COUNT],
    ) -> Result<Self, ConfigError> {
        if !(0.0 < left_zone_width && left_zone_width < 0.5) {
            return Err(ConfigError::LeftZoneWidth);
        }
        if !(0.5 < right_rail_start && right_rail_start < 1.0) {
            return Err(ConfigError::RightRailStart);
        }
        if left_zone_width >= right_rail_start {
            return Err(ConfigError::OverlappingRails);
        }
        if !sensitivity.is_finite() || sensitivity <= 0.0 {
            return Err(ConfigError::Sensitivity);
        }

        for value in &mut initial_values {
            *value = if value.is_nan() {
                0.5
            } else {
                value.clamp(0.0, 1.0)
            };
        }

        Ok(Self {
            left_zone_width,
            right_rail_start,
            sensitivity,
            initial_values,
        })
    }
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self::new(0.20, 0.80, 1.0, [0.5; ZONE_COUNT]).expect("the built-in gesture config is valid")
    }
}

/// Invalid gesture geometry or sensitivity.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum ConfigError {
    /// The selector strip must stay within the left half of the touchpad.
    #[error("left_zone_width must be greater than 0 and less than 0.5")]
    LeftZoneWidth,
    /// The controller rail must start within the right half of the touchpad.
    #[error("right_rail_start must be greater than 0.5 and less than 1")]
    RightRailStart,
    /// Selector and controller regions cannot overlap.
    #[error("the selector strip and controller rail must not overlap")]
    OverlappingRails,
    /// Sensitivity must be a finite positive number.
    #[error("sensitivity must be a finite positive number")]
    Sensitivity,
}

/// One contact in a normalized touch frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Stable Linux multitouch slot for this contact.
    pub slot: i32,
    /// Horizontal position in the inclusive range `0..=1`.
    pub x: f64,
    /// Vertical position in the inclusive range `0..=1`.
    pub y: f64,
    /// Whether the contact is active in this frame.
    pub active: bool,
}

impl Touch {
    /// Creates an active contact.
    #[must_use]
    pub const fn new(slot: i32, x: f64, y: f64) -> Self {
        Self {
            slot,
            x,
            y,
            active: true,
        }
    }
}

/// A relative slider change produced by [`Gesture::update`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GestureUpdate {
    /// Zero-based selector zone.
    pub zone: usize,
    /// Slider value after applying the movement, clamped to `0..=1`.
    pub value: f64,
    /// Applied value change. Up is positive and down is negative.
    pub delta: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ActiveGesture {
    zone: usize,
    left_slot: i32,
    right_slot: i32,
    last_right_y: f64,
}

/// Stateful four-zone, two-contact gesture recognizer.
#[derive(Clone, Debug)]
pub struct Gesture {
    config: GestureConfig,
    values: [f64; ZONE_COUNT],
    active: Option<ActiveGesture>,
}

impl Gesture {
    /// Creates a recognizer with values initialized from `config`.
    #[must_use]
    pub fn new(config: GestureConfig) -> Self {
        let values = config.initial_values;
        Self {
            config,
            values,
            active: None,
        }
    }

    /// Current value for each selector zone.
    #[must_use]
    pub const fn values(&self) -> &[f64; ZONE_COUNT] {
        &self.values
    }

    /// The selected zone while a gesture is armed.
    #[must_use]
    pub fn selected_zone(&self) -> Option<usize> {
        self.active.map(|active| active.zone)
    }

    /// Cancels the current gesture without changing slider values.
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Consumes one complete touch frame.
    ///
    /// The first matching frame arms the gesture. Later frames produce updates
    /// only while the same slots and selector zone remain active.
    pub fn update(&mut self, touches: &[Touch]) -> Option<GestureUpdate> {
        let mut left = None;
        let mut right = None;

        for touch in touches
            .iter()
            .filter(|touch| touch.active && touch.x.is_finite() && touch.y.is_finite())
        {
            if left.is_none() && touch.x <= self.config.left_zone_width {
                left = Some(*touch);
            } else if right.is_none() && touch.x >= self.config.right_rail_start {
                right = Some(*touch);
            }
        }

        let (Some(left), Some(right)) = (left, right) else {
            self.reset();
            return None;
        };
        if left.slot == right.slot {
            self.reset();
            return None;
        }

        let zone = zone_for_y(left.y);
        let update = self.active.and_then(|active| {
            let continuing = active.zone == zone
                && active.left_slot == left.slot
                && active.right_slot == right.slot;
            if !continuing {
                return None;
            }

            let requested_delta = (active.last_right_y - right.y) * self.config.sensitivity;
            let previous_value = self.values[zone];
            let next_value = (previous_value + requested_delta).clamp(0.0, 1.0);
            let actual_delta = next_value - previous_value;
            if actual_delta.abs() <= MINIMUM_DELTA {
                return None;
            }

            self.values[zone] = next_value;
            Some(GestureUpdate {
                zone,
                value: next_value,
                delta: actual_delta,
            })
        });

        self.active = Some(ActiveGesture {
            zone,
            left_slot: left.slot,
            right_slot: right.slot,
            last_right_y: right.y,
        });
        update
    }
}

fn zone_for_y(y: f64) -> usize {
    let y = y.clamp(0.0, 1.0);
    if y < 0.25 {
        0
    } else if y < 0.5 {
        1
    } else if y < 0.75 {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(left_y: f64, right_y: f64) -> [Touch; 2] {
        [Touch::new(0, 0.05, left_y), Touch::new(1, 0.95, right_y)]
    }

    #[test]
    fn first_frame_arms_without_an_absolute_jump() {
        let mut gesture = Gesture::new(GestureConfig::default());

        assert_eq!(gesture.update(&frame(0.10, 0.01)), None);
        assert!((gesture.values()[0] - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn upward_and_downward_motion_change_the_value_relatively() {
        let mut gesture = Gesture::new(GestureConfig::default());
        gesture.update(&frame(0.10, 0.10));

        let upward = gesture.update(&frame(0.10, 0.00)).unwrap();
        assert!(upward.delta > 0.0);
        assert!((upward.value - 0.6).abs() < f64::EPSILON);

        let downward = gesture.update(&frame(0.10, 0.20)).unwrap();
        assert!(downward.delta < 0.0);
        assert!((downward.value - 0.4).abs() < f64::EPSILON);
    }

    #[test]
    fn left_contact_selects_one_of_four_zones() {
        let mut gesture = Gesture::new(GestureConfig::default());
        gesture.update(&frame(0.60, 0.50));

        let update = gesture.update(&frame(0.60, 0.40)).unwrap();
        assert_eq!(update.zone, 2);
    }

    #[test]
    fn lifting_or_replacing_a_contact_rearms_the_gesture() {
        let mut gesture = Gesture::new(GestureConfig::default());
        gesture.update(&frame(0.10, 0.50));
        assert_eq!(gesture.update(&[Touch::new(0, 0.05, 0.10)]), None);

        let replaced = [Touch::new(0, 0.05, 0.10), Touch::new(2, 0.95, 0.01)];
        assert_eq!(gesture.update(&replaced), None);
        assert!((gesture.values()[0] - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn changing_selector_zone_rearms_the_gesture() {
        let mut gesture = Gesture::new(GestureConfig::default());
        gesture.update(&frame(0.10, 0.50));

        assert_eq!(gesture.update(&frame(0.30, 0.20)), None);
        assert!((gesture.values()[0] - 0.5).abs() < f64::EPSILON);
        assert!((gesture.values()[1] - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn values_and_reported_deltas_are_clamped_together() {
        let config = GestureConfig::new(0.2, 0.8, 10.0, [0.95; 4]).unwrap();
        let mut gesture = Gesture::new(config);
        gesture.update(&frame(0.10, 0.50));

        let update = gesture.update(&frame(0.10, 0.00)).unwrap();
        assert!((update.value - 1.0).abs() < f64::EPSILON);
        assert!((update.delta - 0.05).abs() < f64::EPSILON);
        assert_eq!(gesture.update(&frame(0.10, 0.00)), None);
    }

    #[test]
    fn invalid_or_incomplete_frames_cancel_the_gesture() {
        let mut gesture = Gesture::new(GestureConfig::default());
        gesture.update(&frame(0.10, 0.50));

        let invalid = [Touch::new(0, f64::NAN, 0.10), Touch::new(1, 0.95, 0.40)];
        assert_eq!(gesture.update(&invalid), None);
        assert_eq!(gesture.selected_zone(), None);
    }

    #[test]
    fn invalid_config_is_rejected() {
        assert_eq!(
            GestureConfig::new(0.0, 0.8, 1.0, [0.5; 4]),
            Err(ConfigError::LeftZoneWidth)
        );
        assert_eq!(
            GestureConfig::new(0.2, 1.0, 1.0, [0.5; 4]),
            Err(ConfigError::RightRailStart)
        );
        assert_eq!(
            GestureConfig::new(0.2, 0.8, f64::NAN, [0.5; 4]),
            Err(ConfigError::Sensitivity)
        );
    }
}
