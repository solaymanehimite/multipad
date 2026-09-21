import unittest

from multipad import GestureConfig, MultiAppGesture, Touch


class MultiAppGestureTests(unittest.TestCase):
    def setUp(self):
        self.config = GestureConfig.from_mapping(
            {
                "zones": [
                    {"app": "org.example.editor", "event": "font_size"},
                    {"app": "*", "event": "volume"},
                    {"app": "org.example.editor", "event": "zoom"},
                    {"app": "org.example.editor", "event": "opacity"},
                ]
            }
        )
        self.gesture = MultiAppGesture(self.config)

    @staticmethod
    def frame(left_y=0.10, right_y=0.50):
        return [
            Touch(slot=0, x=0.05, y=left_y),
            Touch(slot=1, x=0.95, y=right_y),
        ]

    def test_first_frame_arms_without_absolute_jump(self):
        event = self.gesture.update(self.frame(right_y=0.01), "org.example.editor")
        self.assertIsNone(event)
        self.assertEqual(self.gesture.values[0], 0.5)

    def test_up_increases_and_down_decreases_relatively(self):
        self.gesture.update(self.frame(right_y=0.10), "org.example.editor")
        event = self.gesture.update(self.frame(right_y=0.00), "org.example.editor")
        self.assertIsNotNone(event)
        self.assertGreater(event.delta, 0)
        self.assertAlmostEqual(event.value, 0.6)

        event = self.gesture.update(self.frame(right_y=0.20), "org.example.editor")
        self.assertIsNotNone(event)
        self.assertLess(event.delta, 0)
        self.assertAlmostEqual(event.value, 0.4)

    def test_zone_and_app_event_binding(self):
        frame = self.frame(left_y=0.60, right_y=0.50)
        self.gesture.update(frame, "org.example.editor")
        event = self.gesture.update(
            [Touch(0, 0.05, 0.60), Touch(1, 0.95, 0.40)],
            "org.example.editor",
        )
        self.assertEqual(event.zone, 2)
        self.assertEqual(event.event, "zoom")

    def test_non_matching_app_does_not_emit(self):
        self.gesture.update(self.frame(), "org.other.app")
        event = self.gesture.update(
            [Touch(0, 0.05, 0.10), Touch(1, 0.95, 0.40)],
            "org.other.app",
        )
        self.assertIsNone(event)
        self.assertGreater(self.gesture.values[0], 0.5)

    def test_lifting_and_replacing_a_finger_rearms(self):
        self.gesture.update(self.frame(), "org.example.editor")
        self.gesture.update([Touch(0, 0.05, 0.10)], "org.example.editor")
        event = self.gesture.update(
            [Touch(0, 0.05, 0.10), Touch(2, 0.95, 0.01)],
            "org.example.editor",
        )
        self.assertIsNone(event)


if __name__ == "__main__":
    unittest.main()
