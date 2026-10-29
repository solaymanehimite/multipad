# Multipad

Multipad turns a two-contact touchpad gesture into four application-aware relative sliders.

## Language

**Selector contact**:
The contact held in the touchpad's left strip to choose a selector zone.
_Avoid_: Left finger, first finger

**Controller contact**:
The contact moved vertically in the touchpad's right rail to change the selected slider.
_Avoid_: Right finger, second finger

**Selector zone**:
One of four vertical regions in the selector strip. Zones are numbered from zero at the top.
_Avoid_: Button, quadrant

**Slider**:
A retained value between zero and one associated with one selector zone.
_Avoid_: Absolute position

**Gesture update**:
A signed relative slider change. Upward controller movement is positive and downward movement is negative.
_Avoid_: Scroll event

**Zone binding**:
The application matcher and event name assigned to a selector zone.
_Avoid_: Shortcut, command
