"""Unit tests for per-case reset and exception isolation in tools/lan_e2e.py."""

import importlib.util
from pathlib import Path
import sys
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / "tools"


def _load_lan_e2e():
    spec = importlib.util.spec_from_file_location("_lan_e2e_under_test", TOOLS / "lan_e2e.py")
    module = importlib.util.module_from_spec(spec)
    inserted = str(TOOLS) not in sys.path
    if inserted:
        sys.path.insert(0, str(TOOLS))
    try:
        spec.loader.exec_module(module)
    finally:
        if inserted and str(TOOLS) in sys.path:
            sys.path.remove(str(TOOLS))
    return module


class _FakeGame:
    def __init__(self, name, joined_at):
        self.name = name
        self.joined_at = joined_at
        self.pos = list(joined_at)
        self.commands = []
        self.raw_calls = []

    def raw(self, *args):
        self.raw_calls.append(args)
        return {}

    def wait(self, _ticks):
        pass

    def until(self, fn, _pred, **_kw):
        return fn()

    def __call__(self, action, **kwargs):
        if action == "state":
            return {"screen": "playing", "player": {"health": 20.0, "position": list(self.pos)}}
        if action == "command":
            cmd = kwargs["command"]
            self.commands.append(cmd)
            if cmd.startswith("tp @s "):
                self.pos = [float(v) for v in cmd.split()[2:5]]
            return {}
        return {}


class LanE2eRunChecksTests(unittest.TestCase):
    def test_resets_positions_between_cases_and_catches_unexpected_exceptions(self):
        lan_e2e = _load_lan_e2e()
        host = _FakeGame("host", (10.5, 64.0, -4.5))
        guest = _FakeGame("guest", (12.5, 64.0, -4.5))
        observed_before_third = []

        def first_case(h, g, _out):
            # Simulate position drift before raising a NameError (previously uncaught).
            h.pos = [99.0, 120.0, 99.0]
            g.pos = [-50.0, 80.0, -50.0]
            raise NameError("missing_helper")

        def second_case(_h, _g, _out):
            raise AttributeError("bad_attr")

        def third_case(h, g, _out):
            observed_before_third.append((list(h.pos), list(g.pos)))
            return {"ok": True}

        fns = {"first": first_case, "second": second_case, "third": third_case}
        with mock.patch.object(lan_e2e, "back_to_game"):
            results = lan_e2e.run_checks(host, guest, Path("/tmp"), ["first", "second", "third"], check_fns=fns)

        self.assertFalse(results["first"]["pass"])
        self.assertIn("NameError", results["first"]["detail"])
        self.assertFalse(results["second"]["pass"])
        self.assertIn("AttributeError", results["second"]["detail"])
        self.assertTrue(results["third"]["pass"])
        # Before the third case, host was reset to host.joined_at and face_each_other placed guest 3 blocks east.
        self.assertEqual(observed_before_third, [([10.5, 64.0, -4.5], [13.5, 64.0, -4.5])])


if __name__ == "__main__":
    unittest.main()
