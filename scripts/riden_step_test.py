#!/usr/bin/env python3
"""Tests for scripts/riden_step.py against a stand-in for ridenctl.

    python3 scripts/riden_step_test.py

The stand-in keeps the supply's state in a JSON file and logs every call. It
models the keyboard as a constant-power load (0.3 W) that stops drawing
below a set voltage, and writes the power logger's row from it, so the
script's stop rule sees both currents fall together. Faults are injected
from the state file: the output going off by itself after N status reads,
a refused set at the Nth set, a lost link.

No hardware, no lease, no HID: --no-presence skips ioreg, --board is not
used, and relay 2's status comes from an echo.
"""
import csv
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import shutil
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
STEP = os.environ.get("RIDEN_STEP", os.path.join(HERE, "riden_step.py"))   # a mutant, to check the tests bite
DIRS = []


def read(p):
    with open(p) as f:
        return f.read()


def write_json(p, obj):
    with open(p, "w") as f:
        json.dump(obj, f)


def tearDownModule():
    for d in DIRS:
        shutil.rmtree(d, ignore_errors=True)

FAKE = r'''#!/usr/bin/env python3
import json, os, sys
d = os.environ["FAKE_DIR"]
sp = os.path.join(d, "state.json")
st = json.load(open(sp))
args = sys.argv[1:]
if args[:1] == ["--host"]:
    st["host"] = args[1]; args = args[2:]
with open(os.path.join(d, "calls.log"), "a") as f:
    f.write(" ".join(args) + "\n")
def save():
    json.dump(st, open(sp, "w"))
def i_out():
    if not st["output"] or st["vSet"] < st.get("dies_below", 0):
        return 0.0
    return round(st.get("watts", 0.3) / st["vSet"], 4)
def logger():
    with open(os.path.join(d, "power.csv"), "a") as f:
        f.write("2026-12-03 21:00:00,0,0,%.3f,0,%.3f,1.0,24,%.3f,90,0\n" % (
            st["vSet"] * 1000 if st["output"] else 0, i_out() * 1000, st["vSet"] * 1000 if st["output"] else 0))
cmd = args[0]
if cmd == "status":
    st["status_n"] = st.get("status_n", 0) + 1
    if st.get("off_after_status") and st["status_n"] >= st["off_after_status"]:
        st["output"] = False
    if st.get("lost"):
        save(); print("supply not connected", file=sys.stderr); sys.exit(3)
    logger(); save()
    print(json.dumps({"state": {"link": {"connected": st.get("connected", True)}, "writable": st.get("writable", True),
        "live": {"vSet": st["vSet"], "iSet": st["iSet"], "vOut": st["vSet"] if st["output"] else 0,
                 "iOut": i_out(), "mode": "CV", "protect": "", "output": st["output"]}}}))
elif cmd == "set":
    st["set_n"] = st.get("set_n", 0) + 1
    if st.get("refuse_set_at") == st["set_n"]:
        save(); print("refused: above the lease's caps", file=sys.stderr); sys.exit(2)
    st["vSet"] = float(args[1]); st["iSet"] = float(args[2]) if len(args) > 2 else st["iSet"]
    save()
elif cmd == "on":
    st["output"] = True; save()
elif cmd == "off":
    st["output"] = False; save()
else:
    print("unknown " + cmd, file=sys.stderr); sys.exit(2)
'''


class Rig:
    def __init__(self, **state):
        self.dir = tempfile.mkdtemp(prefix="riden-step-test-")
        DIRS.append(self.dir)
        self.fake = os.path.join(self.dir, "ridenctl")
        with open(self.fake, "w") as f:
            f.write(FAKE.replace("#!/usr/bin/env python3", "#!" + sys.executable, 1))
        os.chmod(self.fake, 0o755)
        s = {"vSet": 3.3, "iSet": 0.002, "output": False}
        s.update(state)
        write_json(os.path.join(self.dir, "state.json"), s)
        with open(os.path.join(self.dir, "power.csv"), "w") as f:
            f.write("time,epoch,qt_ms,vbus_mv,vshunt_uv,current_ma,charge_mah,temp_c,vcell_mv,soc_pct,crate_pct_h\n")
        self.out = os.path.join(self.dir, "out.csv")

    def args(self, *extra, relay="off"):
        return [sys.executable, STEP, "--ridenctl", self.fake, "--logger", os.path.join(self.dir, "power.csv"),
                "--out", self.out, "--every", "0.05", "--no-presence",
                "--relay-status-cmd", f"echo relay 1 off (key), relay 2 {'ON' if relay == 'on' else 'off'} (power)",
                *extra]

    def run(self, *extra, relay="off"):
        env = dict(os.environ, FAKE_DIR=self.dir)
        return subprocess.run(self.args(*extra, relay=relay), capture_output=True, text=True, env=env, timeout=60)

    def calls(self):
        p = os.path.join(self.dir, "calls.log")
        return [l.split() for l in read(p).splitlines()] if os.path.exists(p) else []

    def writes(self):
        return [c for c in self.calls() if c[0] in ("set", "on", "off")]

    def state(self):
        return json.loads(read(os.path.join(self.dir, "state.json")))

    def rows(self):
        with open(self.out) as f:
            return list(csv.DictReader(f))


class Refusals(unittest.TestCase):
    def test_relay2_on_refuses_before_any_supply_call(self):
        r = Rig()
        p = r.run("--steps", "3.7:0.1", relay="on")
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("relay 2 is ON", p.stderr)
        self.assertEqual(r.calls(), [])

    def test_above_ceiling_refused(self):
        r = Rig()
        p = r.run("--steps", "4.3:0.1")
        self.assertEqual(p.returncode, 2)
        self.assertEqual(r.calls(), [])
        p = r.run("--steps", "3.7:0.1", "--vmax", "4.5")
        self.assertEqual(p.returncode, 2)
        self.assertEqual(r.calls(), [])

    def test_below_vmin_refused(self):
        r = Rig()
        p = r.run("--sweep", "2.4:1.9:0.1:0.1")
        self.assertEqual(p.returncode, 2)
        self.assertEqual(r.calls(), [])

    def test_disconnected_supply_refused_without_writes(self):
        r = Rig(connected=False)
        p = r.run("--steps", "3.7:0.1")
        self.assertEqual(p.returncode, 3)
        self.assertEqual(r.writes(), [])

    def test_after_needs_stop_rule(self):
        r = Rig()
        p = r.run("--steps", "3.7:0.1", "--after", "3.7:0.1")
        self.assertEqual(p.returncode, 2)


class Runs(unittest.TestCase):
    def test_steps_set_then_on_once_then_off_confirmed(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.2,3.20:0.2", "--imax", "0.25")
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertEqual(r.writes(), [["set", "3.700", "0.250"], ["on"], ["set", "3.200", "0.250"], ["off"]])
        self.assertFalse(r.state()["output"])
        rows = r.rows()
        self.assertEqual(rows[-1]["note"], "off confirmed")
        self.assertTrue(any(x["step"] == "1" and x["v_set"] == "3.2" for x in rows))
        self.assertTrue(all(x["log_ma"] for x in rows[:-1]))

    def test_leave_on(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.1", "--leave-on")
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertTrue(r.state()["output"])
        self.assertNotIn(["off"], r.writes())

    def test_output_off_by_itself_stops_and_never_turns_back_on(self):
        r = Rig(off_after_status=4)
        p = r.run("--steps", "3.70:0.3,3.60:0.3,3.50:0.3")
        self.assertEqual(p.returncode, 3)
        w = r.writes()
        self.assertEqual(w.count(["on"]), 1)
        self.assertNotIn(["set", "3.500", "0.300"], w)
        self.assertEqual(w[-1], ["off"])

    def test_refused_set_stops_and_turns_off(self):
        r = Rig(refuse_set_at=2)
        p = r.run("--steps", "3.70:0.1,3.60:0.1,3.50:0.1")
        self.assertEqual(p.returncode, 2)
        w = r.writes()
        self.assertNotIn(["set", "3.500", "0.300"], w)
        self.assertEqual(w[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_sweep_stops_when_the_board_dies_then_runs_after(self):
        r = Rig(dies_below=2.25)
        p = r.run("--sweep", "2.40:2.00:0.05:0.15", "--stop-below-ma", "5", "--stop-samples", "2",
                  "--after", "3.70:0.1")
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertIn("the plan ended: died", p.stdout)
        sets = [c[1] for c in r.writes() if c[0] == "set"]
        self.assertEqual(sets[-1], "3.700")               # --after ran
        self.assertNotIn("2.000", sets)                   # the sweep stopped short
        self.assertIn("2.200", sets)
        self.assertEqual(r.writes()[-1], ["off"])

    def test_sigterm_turns_off(self):
        r = Rig()
        env = dict(os.environ, FAKE_DIR=r.dir)
        pr = subprocess.Popen(r.args("--steps", "3.70:30"), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              text=True, env=env)
        deadline = time.time() + 10
        while time.time() < deadline and not r.state().get("output"):
            time.sleep(0.05)
        self.assertTrue(r.state()["output"])
        pr.send_signal(signal.SIGTERM)
        pr.communicate(timeout=20)
        self.assertFalse(r.state()["output"])
        self.assertEqual(r.writes()[-1], ["off"])

    def test_lost_link_mid_run_stops(self):
        r = Rig()
        env = dict(os.environ, FAKE_DIR=r.dir)
        pr = subprocess.Popen(r.args("--steps", "3.70:30"), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              text=True, env=env)
        deadline = time.time() + 10
        while time.time() < deadline and not r.state().get("output"):
            time.sleep(0.05)
        s = r.state()
        s["lost"] = True
        write_json(os.path.join(r.dir, "state.json"), s)
        out, err = pr.communicate(timeout=20)
        self.assertNotEqual(pr.returncode, 0, out)
        self.assertIn("supply lost", out)

    def test_host_passed_through(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.1", "--host", "http://127.0.0.1:8095")
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertEqual(r.state().get("host"), "http://127.0.0.1:8095")


class Parsing(unittest.TestCase):
    def test_sweep_and_durations(self):
        sys.path.insert(0, HERE)
        import riden_step as rs
        s = rs.parse_sweep("2.40:2.00:0.02:2m")
        self.assertEqual(len(s), 21)
        self.assertEqual(s[0], (2.4, 120.0))
        self.assertEqual(s[-1], (2.0, 120.0))
        self.assertEqual(rs.parse_steps("3.7:3m,3.2:90s,3.1:10"), [(3.7, 180.0), (3.2, 90.0), (3.1, 10.0)])
        up = rs.parse_sweep("3.10:4.10:0.025:3m")
        self.assertEqual((up[0][0], up[-1][0], len(up)), (3.1, 4.1, 41))


if __name__ == "__main__":
    unittest.main(verbosity=1)
