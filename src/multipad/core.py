"""Pure four-zone multi-application touchpad gesture engine.

The engine is deliberately unaware of Linux, libinput, niri, sockets, and
Quickshell. An adapter supplies normalized touch positions and consumes the
returned GestureEvent objects.
"""

from __future__ import annotations

from dataclasses import dataclass
import json
from pathlib import Path
from typing import Iterable, Mapping, Optional


ZONE_COUNT = 4


def _clamp(value: float, low: float = 0.0, high: float = 1.0) -> float:
    return max(low, min(high, value))


@dataclass(frozen=True, slots=True)
class Touch:
    """One active or inactive touch in normalized device coordinates.

    ``x`` and ``y`` are normalized to the inclusive range 0..1. The adapter
    reading evdev/libinput is responsible for converting device coordinates.
    """

    slot: int
    x: float
    y: float
    active: bool = True


@dataclass(frozen=True, slots=True)
class ZoneBinding:
    """The application and event name associated with one left-edge zone."""

    app: str
    event: str
    initial_value: float = 0.5

    @classmethod
    def from_mapping(cls, data: Mapping[str, object]) -> "ZoneBinding":
        app = str(data.get("app", "*"))
        event = str(data.get("event", "slider"))
        initial = float(data.get("initial_value", 0.5))
        return cls(app=app, event=event, initial_value=_clamp(initial))


@dataclass(frozen=True, slots=True)
class GestureConfig:
    """Geometry and bindings for the gesture engine."""

    zones: tuple[ZoneBinding, ...]
    left_zone_width: float = 0.20
    right_rail_start: float = 0.80
    sensitivity: float = 1.0

    def __post_init__(self) -> None:
        if len(self.zones) != ZONE_COUNT:
            raise ValueError(f"exactly {ZONE_COUNT} zone bindings are required")
        if not 0.0 < self.left_zone_width < 0.5:
            raise ValueError("left_zone_width must be between 0 and 0.5")
        if not 0.5 < self.right_rail_start < 1.0:
            raise ValueError("right_rail_start must be between 0.5 and 1")
        if self.left_zone_width >= self.right_rail_start:
            raise ValueError("left zone and right rail must not overlap")
        if self.sensitivity <= 0.0:
            raise ValueError("sensitivity must be positive")

    @classmethod
    def from_mapping(cls, data: Mapping[str, object]) -> "GestureConfig":
        raw_zones = data.get("zones")
        if not isinstance(raw_zones, list):
            raise ValueError("config requires a zones array")
        zones = tuple(ZoneBinding.from_mapping(zone) for zone in raw_zones)
        return cls(
            zones=zones,
            left_zone_width=float(data.get("left_zone_width", 0.20)),
            right_rail_start=float(data.get("right_rail_start", 0.80)),
            sensitivity=float(data.get("sensitivity", 1.0)),
        )

    @classmethod
    def from_json(cls, path: str | Path) -> "GestureConfig":
        with open(path, "r", encoding="utf-8") as stream:
            return cls.from_mapping(json.load(stream))


@dataclass(frozen=True, slots=True)
class GestureEvent:
    """A relative slider update ready for a transport adapter."""

    app: str
    focused_app: str
    event: str
    zone: int
    value: float
    delta: float
    phase: str = "update"

    def as_dict(self) -> dict[str, object]:
        return {
            "app": self.app,
            "focused_app": self.focused_app,
            "event": self.event,
            "zone": self.zone,
            "value": self.value,
            "delta": self.delta,
            "phase": self.phase,
        }


class MultiAppGesture:
    """Track the four-zone, two-finger gesture.

    A touch in the left 20% selects a zone. A second touch in the right rail
    controls that zone. The first matching frame only arms the gesture;
    subsequent upward movement increases the value and downward movement
    decreases it. Absolute finger position never sets the value.
    """

    def __init__(self, config: GestureConfig):
        self.config = config
        self.values = [zone.initial_value for zone in config.zones]
        self.active = False
        self.selected_zone: Optional[int] = None
        self._left_slot: Optional[int] = None
        self._right_slot: Optional[int] = None
        self._last_right_y: Optional[float] = None

    def reset(self) -> None:
        """Cancel the current gesture while retaining slider values."""

        self.active = False
        self.selected_zone = None
        self._left_slot = None
        self._right_slot = None
        self._last_right_y = None

    def update(
        self,
        touches: Iterable[Touch],
        focused_app: str = "",
    ) -> Optional[GestureEvent]:
        """Consume one touch frame and return a relative update if produced."""

        left: Optional[Touch] = None
        right: Optional[Touch] = None
        for touch in touches:
            if not touch.active:
                continue
            if touch.x <= self.config.left_zone_width and left is None:
                left = touch
            elif touch.x >= self.config.right_rail_start and right is None:
                right = touch

        if left is None or right is None or left.slot == right.slot:
            self.reset()
            return None

        zone = min(ZONE_COUNT - 1, max(0, int(_clamp(left.y, 0.0, 0.999999) * ZONE_COUNT)))
        continuing = (
            self.active
            and self.selected_zone == zone
            and self._left_slot == left.slot
            and self._right_slot == right.slot
            and self._last_right_y is not None
        )

        event: Optional[GestureEvent] = None
        if continuing:
            requested_delta = (self._last_right_y - right.y) * self.config.sensitivity
            previous_value = self.values[zone]
            next_value = _clamp(previous_value + requested_delta)
            actual_delta = next_value - previous_value
            if abs(actual_delta) > 0.000001:
                self.values[zone] = next_value
                binding = self.config.zones[zone]
                if binding.app == "*" or binding.app == focused_app:
                    event = GestureEvent(
                        app=binding.app,
                        focused_app=focused_app,
                        event=binding.event,
                        zone=zone,
                        value=next_value,
                        delta=actual_delta,
                    )

        self.active = True
        self.selected_zone = zone
        self._left_slot = left.slot
        self._right_slot = right.slot
        self._last_right_y = right.y
        return event
