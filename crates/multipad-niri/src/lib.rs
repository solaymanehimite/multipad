//! Focused-window tracking over niri's newline-delimited JSON IPC protocol.
//!
//! The watcher consumes niri's event stream instead of spawning `niri msg` on
//! a timer. It reconnects when the compositor restarts.

#![cfg(unix)]

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

/// Application identity needed by Multipad's binding filter and event payload.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FocusedWindow {
    /// Niri `app_id`.
    pub app_id: String,
    /// Current window title.
    pub title: String,
}

/// Cheap, thread-safe view of the latest focused niri window.
#[derive(Clone, Debug, Default)]
pub struct FocusHandle {
    current: Arc<RwLock<FocusedWindow>>,
}

impl FocusHandle {
    /// Starts a detached watcher that reconnects until the process exits.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the watcher thread cannot be created.
    pub fn spawn(socket_path: impl Into<PathBuf>) -> io::Result<Self> {
        let handle = Self::default();
        let current = Arc::clone(&handle.current);
        let socket_path = socket_path.into();
        thread::Builder::new()
            .name("multipad-niri".into())
            .spawn(move || watch_forever(&socket_path, &current))?;
        Ok(handle)
    }

    /// Returns an empty focus value when niri integration is disabled.
    #[must_use]
    pub fn disabled() -> Self {
        Self::default()
    }

    /// Clones the latest focused-window snapshot.
    #[must_use]
    pub fn current(&self) -> FocusedWindow {
        self.current
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

fn watch_forever(path: &Path, current: &RwLock<FocusedWindow>) {
    let mut reported_error = None;
    loop {
        match consume_event_stream(path, current) {
            Ok(()) => {
                reported_error = None;
            }
            Err(error) => {
                let message = error.to_string();
                if reported_error.as_deref() != Some(message.as_str()) {
                    eprintln!(
                        "multipadd: niri focus unavailable at {}: {message}",
                        path.display()
                    );
                    reported_error = Some(message);
                }
            }
        }
        *current
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = FocusedWindow::default();
        thread::sleep(Duration::from_millis(500));
    }
}

fn consume_event_stream(path: &Path, current: &RwLock<FocusedWindow>) -> io::Result<()> {
    let mut stream = UnixStream::connect(path)?;
    stream.write_all(b"\"EventStream\"\n")?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();

    if reader.read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "niri closed the socket before replying",
        ));
    }
    let reply: Value = serde_json::from_str(&line).map_err(invalid_json)?;
    if reply.pointer("/Ok").and_then(Value::as_str) != Some("Handled") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("niri rejected EventStream: {reply}"),
        ));
    }

    let mut tracker = WindowTracker::default();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "niri event stream closed",
            ));
        }
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if tracker.apply(&event) {
            *current
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = tracker.current();
        }
    }
}

fn invalid_json(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
struct Window {
    id: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    app_id: String,
    #[serde(default)]
    is_focused: bool,
}

#[derive(Debug, Default)]
struct WindowTracker {
    windows: HashMap<u64, Window>,
    focused_id: Option<u64>,
}

impl WindowTracker {
    fn apply(&mut self, event: &Value) -> bool {
        if let Some(payload) = event.get("WindowsChanged") {
            #[derive(Deserialize)]
            struct Payload {
                windows: Vec<Window>,
            }
            let Ok(payload) = serde_json::from_value::<Payload>(payload.clone()) else {
                return false;
            };
            self.focused_id = payload
                .windows
                .iter()
                .find(|window| window.is_focused)
                .map(|window| window.id);
            self.windows = payload
                .windows
                .into_iter()
                .map(|window| (window.id, window))
                .collect();
            return true;
        }

        if let Some(payload) = event.get("WindowOpenedOrChanged") {
            #[derive(Deserialize)]
            struct Payload {
                window: Window,
            }
            let Ok(payload) = serde_json::from_value::<Payload>(payload.clone()) else {
                return false;
            };
            if payload.window.is_focused {
                self.focused_id = Some(payload.window.id);
            } else if self.focused_id == Some(payload.window.id) {
                self.focused_id = None;
            }
            self.windows.insert(payload.window.id, payload.window);
            return true;
        }

        if let Some(payload) = event.get("WindowFocusChanged") {
            #[derive(Deserialize)]
            struct Payload {
                id: Option<u64>,
            }
            let Ok(payload) = serde_json::from_value::<Payload>(payload.clone()) else {
                return false;
            };
            self.focused_id = payload.id;
            return true;
        }

        if let Some(payload) = event.get("WindowClosed") {
            #[derive(Deserialize)]
            struct Payload {
                id: u64,
            }
            let Ok(payload) = serde_json::from_value::<Payload>(payload.clone()) else {
                return false;
            };
            self.windows.remove(&payload.id);
            if self.focused_id == Some(payload.id) {
                self.focused_id = None;
            }
            return true;
        }

        false
    }

    fn current(&self) -> FocusedWindow {
        self.focused_id
            .and_then(|id| self.windows.get(&id))
            .map_or_else(FocusedWindow::default, |window| FocusedWindow {
                app_id: window.app_id.clone(),
                title: window.title.clone(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initial_windows_event_sets_focus() {
        let mut tracker = WindowTracker::default();
        assert!(tracker.apply(&json!({
            "WindowsChanged": {"windows": [
                {"id": 1, "title": "One", "app_id": "one", "is_focused": false},
                {"id": 2, "title": "Two", "app_id": "two", "is_focused": true}
            ]}
        })));

        assert_eq!(
            tracker.current(),
            FocusedWindow {
                app_id: "two".into(),
                title: "Two".into()
            }
        );
    }

    #[test]
    fn focus_and_window_updates_are_combined() {
        let mut tracker = WindowTracker::default();
        tracker.apply(&json!({
            "WindowsChanged": {"windows": [
                {"id": 1, "title": "Old", "app_id": "editor", "is_focused": true},
                {"id": 2, "title": "Browser", "app_id": "browser", "is_focused": false}
            ]}
        }));
        tracker.apply(&json!({"WindowFocusChanged": {"id": 2}}));
        tracker.apply(&json!({
            "WindowOpenedOrChanged": {"window": {
                "id": 2, "title": "New title", "app_id": "browser", "is_focused": true,
                "future_field": 42
            }}
        }));

        assert_eq!(tracker.current().app_id, "browser");
        assert_eq!(tracker.current().title, "New title");
    }

    #[test]
    fn closing_the_focused_window_clears_focus() {
        let mut tracker = WindowTracker::default();
        tracker.apply(&json!({
            "WindowsChanged": {"windows": [
                {"id": 7, "title": "Seven", "app_id": "seven", "is_focused": true}
            ]}
        }));
        tracker.apply(&json!({"WindowClosed": {"id": 7}}));

        assert_eq!(tracker.current(), FocusedWindow::default());
    }

    #[test]
    fn unknown_events_are_ignored() {
        let mut tracker = WindowTracker::default();
        assert!(!tracker.apply(&json!({"FutureNiriEvent": {"value": true}})));
    }
}
