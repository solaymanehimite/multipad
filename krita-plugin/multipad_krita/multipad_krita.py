"""Krita bridge for the multipadd event socket."""

from __future__ import annotations

import json
import os
import socket
from typing import Any

from krita import Extension, Krita

try:
    from PyQt5.QtCore import QSocketNotifier, QTimer
except ImportError:  # Krita builds using PyQt6
    from PyQt6.QtCore import QSocketNotifier, QTimer


def default_socket_path() -> str:
    configured = os.environ.get("MULTIPADD_SOCKET") or os.environ.get(
        "CLEARTOUCHD_SOCKET"
    )
    if configured:
        return os.path.expandvars(os.path.expanduser(configured))

    runtime_dir = os.environ.get("XDG_RUNTIME_DIR")
    if runtime_dir:
        return os.path.join(runtime_dir, "multipadd.sock")
    return os.path.expanduser("~/.cache/multipadd.sock")


SOCKET_PATH = default_socket_path()
BRUSH_SIZE_SENSITIVITY = 200.0
OPACITY_SENSITIVITY = 1.0


def clamp(value: float, low: float, high: float) -> float:
    return max(low, min(high, value))


class MultipadKritaExtension(Extension):
    """Apply multipad slider 3/4 events to Krita's active brush."""

    def __init__(self, parent: Any) -> None:
        super().__init__(parent)
        self._socket: socket.socket | None = None
        self._notifier: QSocketNotifier | None = None
        self._retry_timer: QTimer | None = None
        self._buffer = b""

    def setup(self) -> None:
        self._retry_timer = QTimer()
        self._retry_timer.setSingleShot(True)
        self._retry_timer.timeout.connect(self._connect)
        self._connect()

    def createActions(self, window: Any) -> None:
        # The plugin is intentionally an always-on extension; no menu action is
        # needed. Krita still calls this method for every created window.
        return

    def _connect(self) -> None:
        self._close_socket()
        try:
            client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            client.settimeout(1.0)
            client.connect(SOCKET_PATH)
            client.setblocking(False)
            self._socket = client
            self._notifier = QSocketNotifier(
                client.fileno(), self._read_notifier_type()
            )
            self._notifier.activated.connect(self._read_socket)
        except OSError:
            self._close_socket()
            self._schedule_retry()

    @staticmethod
    def _read_notifier_type():
        # PyQt5 exposes QSocketNotifier.Read directly; PyQt6 nests it under
        # Type. This keeps the plugin usable with either Krita build.
        try:
            return QSocketNotifier.Type.Read
        except AttributeError:
            return QSocketNotifier.Read

    def _schedule_retry(self) -> None:
        if self._retry_timer is not None and not self._retry_timer.isActive():
            self._retry_timer.start(1000)

    def _close_socket(self) -> None:
        if self._notifier is not None:
            self._notifier.setEnabled(False)
            self._notifier.deleteLater()
            self._notifier = None
        if self._socket is not None:
            try:
                self._socket.close()
            except OSError:
                pass
            self._socket = None
        self._buffer = b""

    def _read_notifier(self, *_args: Any) -> None:
        self._read_socket()

    def _read_socket(self, *_args: Any) -> None:
        if self._socket is None:
            self._schedule_retry()
            return

        try:
            while True:
                chunk = self._socket.recv(65536)
                if not chunk:
                    self._close_socket()
                    self._schedule_retry()
                    return
                self._buffer += chunk
        except BlockingIOError:
            pass
        except OSError:
            self._close_socket()
            self._schedule_retry()
            return

        while b"\n" in self._buffer:
            line, self._buffer = self._buffer.split(b"\n", 1)
            if not line:
                continue
            try:
                event = json.loads(line.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                continue
            self._handle_event(event)

    def _handle_event(self, event: dict[str, Any]) -> None:
        if event.get("phase") != "update":
            return

        event_name = event.get("event")
        try:
            delta = float(event["delta"])
        except (KeyError, TypeError, ValueError):
            return

        view = self._active_view()
        if view is None:
            return

        if event_name == "brush_size":
            current = float(view.brushSize())
            next_size = clamp(
                current + delta * BRUSH_SIZE_SENSITIVITY,
                1.0,
                1000.0,
            )
            view.setBrushSize(next_size)
        elif event_name == "opacity":
            current = float(view.opacity())
            next_opacity = clamp(
                current + delta * OPACITY_SENSITIVITY,
                0.0,
                1.0,
            )
            view.setOpacity(next_opacity)

    @staticmethod
    def _active_view():
        app = Krita.instance()
        window = app.activeWindow()
        return window.activeView() if window is not None else None


Krita.instance().addExtension(MultipadKritaExtension(Krita.instance()))
