//! Linux evdev adapter that turns type-B multitouch reports into normalized
//! [`multipad_core::Touch`] frames.

#![cfg(target_os = "linux")]

use evdev::raw_stream::RawDevice;
use evdev::{AbsoluteAxisCode, EventType, InputEvent, PropType, SynchronizationCode};
use multipad_core::Touch;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Summary of an evdev node visible to the current process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceInfo {
    /// `/dev/input/event*` path.
    pub path: PathBuf,
    /// Kernel-reported device name.
    pub name: String,
    /// Whether the device has the axes and properties Multipad needs.
    pub compatible: bool,
}

/// Lists evdev nodes that the current process can open.
#[must_use]
pub fn list_devices() -> Vec<DeviceInfo> {
    evdev::enumerate()
        .map(|(path, device)| DeviceInfo {
            path,
            name: device.name().unwrap_or("unnamed device").to_owned(),
            compatible: is_compatible(
                device.supported_absolute_axes(),
                device.properties().contains(PropType::POINTER),
                device.properties().contains(PropType::DIRECT),
            ),
        })
        .collect()
}

/// Blocking reader for one Linux type-B multitouch device.
pub struct InputDevice {
    path: PathBuf,
    name: String,
    device: RawDevice,
    parser: FrameParser,
    pending_frames: VecDeque<Vec<Touch>>,
    x_range: AxisRange,
    y_range: AxisRange,
}

impl InputDevice {
    /// Opens an explicit evdev path, or discovers a touchpad when `selector` is
    /// `auto`.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError`] if discovery fails, the node cannot be opened, or
    /// the selected device lacks the required multitouch axes.
    pub fn open(selector: impl AsRef<str>) -> Result<Self, OpenError> {
        let selector = selector.as_ref();
        let path = if selector == "auto" {
            discover_touchpad().ok_or(OpenError::NoTouchpad)?
        } else {
            PathBuf::from(selector)
        };

        Self::open_path(path)
    }

    fn open_path(path: PathBuf) -> Result<Self, OpenError> {
        let device = RawDevice::open(&path).map_err(|source| OpenError::Open {
            path: path.clone(),
            source,
        })?;
        let axes = device.supported_absolute_axes();
        if !is_compatible(
            axes,
            device.properties().contains(PropType::POINTER),
            device.properties().contains(PropType::DIRECT),
        ) {
            return Err(OpenError::Incompatible(path));
        }

        let mut x_range = None;
        let mut y_range = None;
        for (axis, info) in device.get_absinfo().map_err(|source| OpenError::AxisInfo {
            path: path.clone(),
            source,
        })? {
            match axis {
                AbsoluteAxisCode::ABS_MT_POSITION_X => {
                    x_range = AxisRange::new(info.minimum(), info.maximum());
                }
                AbsoluteAxisCode::ABS_MT_POSITION_Y => {
                    y_range = AxisRange::new(info.minimum(), info.maximum());
                }
                _ => {}
            }
        }

        let x_range = x_range.ok_or_else(|| OpenError::InvalidRange {
            path: path.clone(),
            axis: "ABS_MT_POSITION_X",
        })?;
        let y_range = y_range.ok_or_else(|| OpenError::InvalidRange {
            path: path.clone(),
            axis: "ABS_MT_POSITION_Y",
        })?;
        let name = device.name().unwrap_or("unnamed touchpad").to_owned();

        Ok(Self {
            path,
            name,
            device,
            parser: FrameParser::default(),
            pending_frames: VecDeque::new(),
            x_range,
            y_range,
        })
    }

    /// Opened evdev path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Kernel-reported device name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Inclusive raw X coordinate range.
    #[must_use]
    pub const fn x_range(&self) -> (i32, i32) {
        (self.x_range.minimum, self.x_range.maximum)
    }

    /// Inclusive raw Y coordinate range.
    #[must_use]
    pub const fn y_range(&self) -> (i32, i32) {
        (self.y_range.minimum, self.y_range.maximum)
    }

    /// Blocks until a complete `SYN_REPORT` and returns all active contacts.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the kernel event stream cannot be read.
    pub fn next_frame(&mut self) -> io::Result<Vec<Touch>> {
        loop {
            if let Some(frame) = self.pending_frames.pop_front() {
                return Ok(frame);
            }

            let events: Vec<InputEvent> = self.device.fetch_events()?.collect();
            for event in events {
                if let Some(raw_frame) = self.parser.process(event) {
                    self.pending_frames.push_back(
                        raw_frame
                            .into_iter()
                            .map(|touch| {
                                Touch::new(
                                    touch.slot,
                                    self.x_range.normalize(touch.x),
                                    self.y_range.normalize(touch.y),
                                )
                            })
                            .collect(),
                    );
                }
            }
        }
    }
}

/// Failure to discover, open, or inspect an input device.
#[derive(Debug, Error)]
pub enum OpenError {
    /// Automatic discovery found no readable compatible touchpad.
    #[error(
        "no readable type-B multitouch touchpad found; pass an evdev path and check /dev/input permissions"
    )]
    NoTouchpad,
    /// The selected path could not be opened.
    #[error("cannot open input device {path}: {source}")]
    Open {
        /// Selected device path.
        path: PathBuf,
        /// Kernel error.
        #[source]
        source: io::Error,
    },
    /// The selected device lacks required touchpad capabilities.
    #[error("{0} is not a compatible type-B multitouch touchpad")]
    Incompatible(PathBuf),
    /// Absolute-axis metadata could not be read.
    #[error("cannot query absolute axes for {path}: {source}")]
    AxisInfo {
        /// Selected device path.
        path: PathBuf,
        /// Kernel error.
        #[source]
        source: io::Error,
    },
    /// An axis reports no usable span.
    #[error("{path} reports an invalid {axis} range")]
    InvalidRange {
        /// Selected device path.
        path: PathBuf,
        /// Axis name.
        axis: &'static str,
    },
}

fn discover_touchpad() -> Option<PathBuf> {
    evdev::enumerate().find_map(|(path, device)| {
        is_compatible(
            device.supported_absolute_axes(),
            device.properties().contains(PropType::POINTER),
            device.properties().contains(PropType::DIRECT),
        )
        .then_some(path)
    })
}

fn is_compatible(
    axes: Option<&evdev::AttributeSetRef<AbsoluteAxisCode>>,
    is_pointer: bool,
    is_direct: bool,
) -> bool {
    let Some(axes) = axes else {
        return false;
    };
    is_pointer
        && !is_direct
        && axes.contains(AbsoluteAxisCode::ABS_MT_SLOT)
        && axes.contains(AbsoluteAxisCode::ABS_MT_POSITION_X)
        && axes.contains(AbsoluteAxisCode::ABS_MT_POSITION_Y)
        && axes.contains(AbsoluteAxisCode::ABS_MT_TRACKING_ID)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AxisRange {
    minimum: i32,
    maximum: i32,
}

impl AxisRange {
    const fn new(minimum: i32, maximum: i32) -> Option<Self> {
        if maximum > minimum {
            Some(Self { minimum, maximum })
        } else {
            None
        }
    }

    fn normalize(self, value: i32) -> f64 {
        let offset = f64::from(value - self.minimum);
        let span = f64::from(self.maximum - self.minimum);
        (offset / span).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Contact {
    active: bool,
    tracking_id: Option<i32>,
    x: Option<i32>,
    y: Option<i32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RawTouch {
    slot: i32,
    x: i32,
    y: i32,
}

#[derive(Debug, Default)]
struct FrameParser {
    current_slot: i32,
    contacts: BTreeMap<i32, Contact>,
    dropped: bool,
}

impl FrameParser {
    fn process(&mut self, event: InputEvent) -> Option<Vec<RawTouch>> {
        if event.event_type() == EventType::SYNCHRONIZATION {
            return self.process_sync(event);
        }
        if self.dropped || event.event_type() != EventType::ABSOLUTE {
            return None;
        }

        match AbsoluteAxisCode(event.code()) {
            AbsoluteAxisCode::ABS_MT_SLOT if event.value() >= 0 => {
                self.current_slot = event.value();
            }
            AbsoluteAxisCode::ABS_MT_TRACKING_ID if event.value() < 0 => {
                self.contacts.remove(&self.current_slot);
            }
            AbsoluteAxisCode::ABS_MT_TRACKING_ID => {
                let contact = self.contacts.entry(self.current_slot).or_default();
                if contact.tracking_id != Some(event.value()) {
                    *contact = Contact {
                        active: true,
                        tracking_id: Some(event.value()),
                        x: None,
                        y: None,
                    };
                }
            }
            AbsoluteAxisCode::ABS_MT_POSITION_X => {
                let contact = self.contacts.entry(self.current_slot).or_default();
                contact.active = true;
                contact.x = Some(event.value());
            }
            AbsoluteAxisCode::ABS_MT_POSITION_Y => {
                let contact = self.contacts.entry(self.current_slot).or_default();
                contact.active = true;
                contact.y = Some(event.value());
            }
            _ => {}
        }
        None
    }

    fn process_sync(&mut self, event: InputEvent) -> Option<Vec<RawTouch>> {
        match SynchronizationCode(event.code()) {
            SynchronizationCode::SYN_DROPPED => {
                self.contacts.clear();
                self.dropped = true;
                None
            }
            SynchronizationCode::SYN_REPORT => {
                if self.dropped {
                    self.dropped = false;
                    return Some(Vec::new());
                }
                Some(
                    self.contacts
                        .iter()
                        .filter_map(|(&slot, contact)| {
                            if !contact.active {
                                return None;
                            }
                            Some(RawTouch {
                                slot,
                                x: contact.x?,
                                y: contact.y?,
                            })
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(code: AbsoluteAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::ABSOLUTE.0, code.0, value)
    }

    fn sync(code: SynchronizationCode) -> InputEvent {
        InputEvent::new(EventType::SYNCHRONIZATION.0, code.0, 0)
    }

    #[test]
    fn parser_tracks_type_b_slots_across_reports() {
        let mut parser = FrameParser::default();
        let events = [
            absolute(AbsoluteAxisCode::ABS_MT_SLOT, 0),
            absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 100),
            absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 10),
            absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 20),
            absolute(AbsoluteAxisCode::ABS_MT_SLOT, 2),
            absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 200),
            absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 90),
            absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 80),
        ];
        for event in events {
            assert_eq!(parser.process(event), None);
        }

        let frame = parser
            .process(sync(SynchronizationCode::SYN_REPORT))
            .unwrap();
        assert_eq!(
            frame,
            vec![
                RawTouch {
                    slot: 0,
                    x: 10,
                    y: 20
                },
                RawTouch {
                    slot: 2,
                    x: 90,
                    y: 80
                }
            ]
        );

        parser.process(absolute(AbsoluteAxisCode::ABS_MT_SLOT, 2));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 70));
        let next = parser
            .process(sync(SynchronizationCode::SYN_REPORT))
            .unwrap();
        assert_eq!(next[0].y, 20);
        assert_eq!(next[1].y, 70);
    }

    #[test]
    fn tracking_id_minus_one_removes_a_contact() {
        let mut parser = FrameParser::default();
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 100));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 10));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 20));
        parser.process(sync(SynchronizationCode::SYN_REPORT));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, -1));

        assert!(
            parser
                .process(sync(SynchronizationCode::SYN_REPORT))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn dropped_reports_clear_contacts_and_emit_an_empty_frame() {
        let mut parser = FrameParser::default();
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 100));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_POSITION_X, 10));
        parser.process(absolute(AbsoluteAxisCode::ABS_MT_POSITION_Y, 20));
        parser.process(sync(SynchronizationCode::SYN_DROPPED));

        assert!(
            parser
                .process(sync(SynchronizationCode::SYN_REPORT))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn axis_ranges_normalize_and_clamp() {
        let range = AxisRange::new(100, 300).unwrap();
        assert!((range.normalize(200) - 0.5).abs() < f64::EPSILON);
        assert!((range.normalize(0) - 0.0).abs() < f64::EPSILON);
        assert!((range.normalize(500) - 1.0).abs() < f64::EPSILON);
    }
}
