#!/usr/bin/env python3
"""Tests for scripts/riden_step.py against a stand-in for ridenctl.

    python3 scripts/riden_step_test.py
    RIDEN_STEP=/path/to/a/mutant.py python3 scripts/riden_step_test.py

The stand-in keeps the supply's state in state.json (replaced atomically)
and logs every call with the host it was given. Faults come from
faults.json, which only the test writes: a status exit code, a lost or
disconnected link, a reply without the output field, the output going off
by itself, a refused or slow set, an `on` whose reply is lost, OFFs that
fail. It models the keyboard as a constant-power load (0.3 W) that stops
drawing below a set voltage. It writes the power logger's row at each
status, from the load or from faults.json (a fixed current, a sequence,
none, or stale), so the two meters can disagree. Relay 2's state comes from
a file the test can flip; the supply-on-pack flag is a temp file.

No hardware, no lease, no HID: --no-presence skips ioreg, --board is not
used.
"""
import csv
import importlib.util
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
STEP = os.environ.get("RIDEN_STEP", os.path.join(HERE, "riden_step.py"))
DIRS = []

FAKE = r'''
import json, os, sys, time
d = os.environ["FAKE_DIR"]
sp = os.path.join(d, "state.json")
with open(sp) as f:
    st = json.load(f)
fp = os.path.join(d, "faults.json")
fa = {}
if os.path.exists(fp):
    with open(fp) as f:
        fa = json.load(f)
args = sys.argv[1:]
host = "-"
if args[:1] == ["--host"]:
    host, args = args[1], args[2:]
with open(os.path.join(d, "calls.log"), "a") as f:
    f.write(host + "|" + " ".join(args) + "\n")
def save():
    tmp = sp + ".tmp"
    with open(tmp, "w") as f:
        json.dump(st, f)
    os.replace(tmp, sp)
def i_out():
    if not st["output"] or st["vSet"] < fa.get("dies_below", 0):
        return 0.0
    return round(0.3 / st["vSet"], 6)
def logger():
    mode = fa.get("logger", "follow")
    if mode == "none":
        return
    ma = i_out() * 1000
    if "logger_ma" in fa:
        ma = fa["logger_ma"]
    if "logger_seq" in fa:
        n = st.get("log_n", 0)
        seq = fa["logger_seq"]
        ma = seq[min(n, len(seq) - 1)]
        st["log_n"] = n + 1
    ep = time.time() - (60 if mode == "stale" else 0)
    v = st["vSet"] * 1000 if st["output"] else 0
    with open(os.path.join(d, "power.csv"), "a") as f:
        f.write("t,%.3f,0,%.3f,0,%.4f,1.0,24,%.3f,90,0\n" % (ep, v, ma, v))
cmd = args[0]
if cmd == "status":
    st["status_n"] = st.get("status_n", 0) + 1
    if fa.get("off_after_status") and st["status_n"] >= fa["off_after_status"]:
        st["output"] = False
    if fa.get("status_exit"):
        save(); print("status failed", file=sys.stderr); sys.exit(fa["status_exit"])
    if fa.get("lost"):
        save(); print("supply not connected", file=sys.stderr); sys.exit(3)
    logger(); save()
    lv = {"vSet": st["vSet"], "iSet": st["iSet"], "vOut": st["vSet"] if st["output"] else 0,
          "iOut": i_out(), "mode": "CV", "protect": ""}
    if not fa.get("no_output"):
        lv["output"] = st["output"]
    print(json.dumps({"state": {"link": {"connected": not fa.get("disconnected", False)},
                                "writable": fa.get("writable", True), "live": lv}}))
elif cmd == "set":
    st["set_n"] = st.get("set_n", 0) + 1
    if fa.get("set_sleep"):
        time.sleep(fa["set_sleep"])
    if fa.get("refuse_set_at") == st["set_n"]:
        save(); print("refused: above the lease's caps", file=sys.stderr); sys.exit(2)
    st["vSet"] = float(args[1]); st["iSet"] = float(args[2])
    save()
elif cmd == "on":
    st["output"] = True; save()
    if fa.get("on_lost_reply"):
        print("no reply", file=sys.stderr); sys.exit(3)
elif cmd == "off":
    st["off_n"] = st.get("off_n", 0) + 1
    if st["off_n"] <= fa.get("off_fails", 0):
        save(); print("supply not connected", file=sys.stderr); sys.exit(3)
    st["output"] = False; save()
else:
    print("unknown " + cmd, file=sys.stderr); sys.exit(2)
'''

RELAY = r'''
import sys
s = open(sys.argv[1]).read().strip()
if s == "garbage":
    print("???")
else:
    print("relay 1 off (key), relay 2 %s (power)" % ("ON" if s == "on" else "off"))
'''


def read(p):
    with open(p) as f:
        return f.read()


def write_json(p, obj):
    tmp = p + ".tmp"
    with open(tmp, "w") as f:
        json.dump(obj, f)
    os.replace(tmp, p)


def tearDownModule():
    for d in DIRS:
        shutil.rmtree(d, ignore_errors=True)


class Rig:
    def __init__(self, faults=None, output=False, flag=True, relay="off"):
        self.dir = tempfile.mkdtemp(prefix="riden-step-test-")
        DIRS.append(self.dir)
        self.fake = os.path.join(self.dir, "ridenctl")
        with open(self.fake, "w") as f:
            f.write("#!" + sys.executable + "\n" + FAKE)
        os.chmod(self.fake, 0o755)
        with open(os.path.join(self.dir, "relay.py"), "w") as f:
            f.write(RELAY)
        self.relay(relay)
        write_json(os.path.join(self.dir, "state.json"), {"vSet": 3.3, "iSet": 0.002, "output": output})
        self.faults(**(faults or {}))
        with open(os.path.join(self.dir, "power.csv"), "w") as f:
            f.write("time,epoch,qt_ms,vbus_mv,vshunt_uv,current_ma,charge_mah,temp_c,vcell_mv,soc_pct,crate_pct_h\n")
        self.flag = os.path.join(self.dir, "supply-on-pack")
        if flag:
            open(self.flag, "w").close()
        self.out = os.path.join(self.dir, "out.csv")

    def faults(self, **fa):
        write_json(os.path.join(self.dir, "faults.json"), fa)

    def relay(self, s):
        with open(os.path.join(self.dir, "relay.txt"), "w") as f:
            f.write(s)

    def args(self, *extra):
        return [sys.executable, STEP, "--ridenctl", self.fake, "--logger", os.path.join(self.dir, "power.csv"),
                "--out", self.out, "--every", "0.05", "--no-presence", "--pack-flag", self.flag,
                "--off-deadline", "3",
                "--relay-status-cmd", f"{sys.executable} {os.path.join(self.dir, 'relay.py')} "
                                      f"{os.path.join(self.dir, 'relay.txt')}", *extra]

    def env(self):
        return dict(os.environ, FAKE_DIR=self.dir)

    def run(self, *extra):
        return subprocess.run(self.args(*extra), capture_output=True, text=True, env=self.env(), timeout=120)

    def start(self, *extra):
        return subprocess.Popen(self.args(*extra), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                env=self.env())

    def calls(self):
        p = os.path.join(self.dir, "calls.log")
        return [tuple(l.split("|", 1)) for l in read(p).splitlines()] if os.path.exists(p) else []

    def writes(self):
        return [c[1].split() for c in self.calls() if c[1].split()[0] in ("set", "on", "off")]

    def state(self):
        return json.loads(read(os.path.join(self.dir, "state.json")))

    def rows(self):
        with open(self.out) as f:
            return list(csv.DictReader(f))

    def sampling(self):
        """The run has logged a sample of its first step (past `on` and its check)."""
        return self.wait_for(lambda: any(x["step"] == "0" for x in self.rows()))

    def wait_for(self, pred, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            try:
                if pred():
                    return True
            except (ValueError, OSError):
                pass
            time.sleep(0.02)
        return False


class Refusals(unittest.TestCase):
    def refused(self, rig, *args, code=2):
        p = rig.run(*args)
        self.assertEqual(p.returncode, code, p.stdout + p.stderr)
        self.assertEqual(rig.writes(), [], "no write may reach the supply")
        return p

    def test_no_supply_on_pack_flag(self):
        p = self.refused(Rig(flag=False), "--steps", "3.7:0.1")
        self.assertIn("supply-on-pack", p.stderr)

    def test_relay2_on_or_unreadable(self):
        self.refused(Rig(relay="on"), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(relay="garbage"), "--steps", "3.7:0.1", code=3)

    def test_voltage_limits(self):
        self.refused(Rig(), "--steps", "4.3:0.1")
        self.refused(Rig(), "--steps", "3.7:0.1", "--vmax", "4.5")
        self.refused(Rig(), "--sweep", "2.4:1.9:0.1:0.1")
        self.refused(Rig(), "--steps", "3.7005:0.1")                 # under a millivolt
        self.refused(Rig(), "--sweep", "2.40:2.24:0.10:0.1")         # doesn't divide: would reach 2.20

    def test_argument_checks(self):
        self.refused(Rig(), "--steps", "3.7:0.1", "--imax", "0.2506")
        self.refused(Rig(), "--steps", "3.7:0.1", "--imax", "0.6")
        self.refused(Rig(), "--steps", "3.7:0.1", "--imax", "0")
        self.refused(Rig(), "--steps", "3.7:0.1", "--every", "-1")
        self.refused(Rig(), "--steps", "3.7:0.1", "--stop-below-ma", "nan")
        self.refused(Rig(), "--steps", "3.7:0.1", "--stop-below-ma", "5", "--stop-samples", "0")
        self.refused(Rig(), "--steps", "3.7:0.1", "--after", "3.7:0.1")
        self.refused(Rig(), "--steps", "3.7:0")

    def test_supply_not_ready(self):
        self.refused(Rig(faults={"disconnected": True}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"writable": False}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"no_output": True}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(output=True), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"status_exit": 4}), "--steps", "3.7:0.1", code=4)


class Runs(unittest.TestCase):
    def test_steps_set_on_once_off_confirmed(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.2,3.20:0.2", "--imax", "0.25")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual(r.writes(), [["set", "3.700", "0.250"], ["on"], ["set", "3.200", "0.250"], ["off"]])
        self.assertFalse(r.state()["output"])
        rows = r.rows()
        self.assertEqual(rows[-1]["note"], "off confirmed")
        self.assertTrue(any(x["step"] == "1" and x["v_set"] == "3.200" for x in rows))

    def test_host_on_every_call(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.1", "--host", "http://127.0.0.1:8095")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(r.calls())
        self.assertEqual({c[0] for c in r.calls()}, {"http://127.0.0.1:8095"})

    def test_leave_on_after_a_complete_plan(self):
        r = Rig()
        p = r.run("--steps", "3.70:0.1", "--leave-on")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(r.state()["output"])
        self.assertNotIn(["off"], r.writes())

    def test_output_off_by_itself_stops_and_never_turns_back_on(self):
        r = Rig(faults={"off_after_status": 4})
        p = r.run("--steps", "3.70:0.3,3.60:0.3,3.50:0.3", "--leave-on")
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        w = r.writes()
        self.assertEqual(w.count(["on"]), 1)
        self.assertNotIn(["set", "3.500", "0.300"], w)
        self.assertEqual(w[-1], ["off"])

    def test_refused_set_stops_and_turns_off_even_with_leave_on(self):
        r = Rig(faults={"refuse_set_at": 2})
        p = r.run("--steps", "3.70:0.1,3.60:0.1,3.50:0.1", "--leave-on")
        self.assertEqual(p.returncode, 2, p.stdout + p.stderr)
        w = r.writes()
        self.assertNotIn(["set", "3.500", "0.300"], w)
        self.assertEqual(w[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_refused_after_step_with_leave_on_turns_off(self):
        r = Rig(faults={"dies_below": 2.25, "refuse_set_at": 6})   # sets 2.40-2.20, then --after's 3.70
        p = r.run("--sweep", "2.40:2.00:0.05:0.15", "--stop-below-ma", "5", "--stop-samples", "2",
                  "--after", "3.70:0.1", "--leave-on")
        self.assertEqual(p.returncode, 2, p.stdout + p.stderr)
        self.assertIn("died, after:", p.stdout)
        self.assertEqual(r.writes()[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_on_with_lost_reply_still_turns_off(self):
        r = Rig(faults={"on_lost_reply": True})
        p = r.run("--steps", "3.70:0.1")
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        self.assertEqual(r.writes()[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_off_retried_until_confirmed(self):
        r = Rig(faults={"off_fails": 1})
        p = r.run("--steps", "3.70:0.1")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual([w for w in r.writes() if w == ["off"]], [["off"], ["off"]])
        self.assertTrue(r.rows()[-1]["note"].startswith("off confirmed"))

    def test_off_never_confirmed_fails(self):
        r = Rig(faults={"off_fails": 99})
        p = r.run("--steps", "3.70:0.1")
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        self.assertTrue(r.rows()[-1]["note"].startswith("OFF NOT CONFIRMED"))
        self.assertIn("WARNING", p.stderr)

    def test_unknown_output_at_shutdown_is_not_confirmation(self):
        r = Rig()
        pr = r.start("--steps", "3.70:30")
        self.assertTrue(r.sampling())
        r.faults(no_output=True)
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertTrue(r.rows()[-1]["note"].startswith("OFF NOT CONFIRMED"))


class Death(unittest.TestCase):
    def test_both_meters_low_stops_then_after_runs(self):
        r = Rig(faults={"dies_below": 2.25})
        p = r.run("--sweep", "2.40:2.00:0.05:0.15", "--stop-below-ma", "5", "--stop-samples", "2",
                  "--after", "3.70:0.1")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("the plan ended: died", p.stdout)
        sets = [w[1] for w in r.writes() if w[0] == "set"]
        self.assertEqual(sets[-1], "3.700")
        self.assertIn("2.200", sets)
        self.assertNotIn("2.000", sets)
        self.assertEqual(r.writes()[-1], ["off"])

    def test_supply_low_logger_high_is_not_death(self):
        r = Rig(faults={"dies_below": 2.25, "logger_ma": 50})
        p = r.run("--sweep", "2.40:2.20:0.05:0.1", "--stop-below-ma", "5", "--stop-samples", "2")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertNotIn("died", p.stdout)

    def test_logger_low_supply_high_is_not_death(self):
        r = Rig(faults={"logger_ma": 0.1})
        p = r.run("--sweep", "2.40:2.30:0.05:0.1", "--stop-below-ma", "5", "--stop-samples", "2")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertNotIn("died", p.stdout)

    def test_stale_or_missing_logger_is_not_death(self):
        for fa in ({"dies_below": 9, "logger": "stale"}, {"dies_below": 9, "logger": "none"}):
            r = Rig(faults=fa)
            p = r.run("--steps", "2.40:0.4", "--stop-below-ma", "5", "--stop-samples", "2")
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
            self.assertNotIn("died", p.stdout)

    def test_a_high_sample_restarts_the_count(self):
        # a logger row per status read: the preflight's and the on check's come first
        r = Rig(faults={"dies_below": 9, "logger_seq": [99, 99, 0, 0, 50, 0, 0, 0, 0, 0, 0, 0]})
        p = r.run("--steps", "2.40:30", "--stop-below-ma", "5", "--stop-samples", "3")
        self.assertEqual(p.returncode, 1, p.stdout + p.stderr)   # died with no --after: not a complete plan
        self.assertIn("the plan ended: died", p.stdout)
        samples = [x for x in r.rows() if x["step"] == "0"]
        self.assertEqual(len(samples), 6)                        # low, low, HIGH, low, low, low


class Interruptions(unittest.TestCase):
    def test_sigterm_during_the_first_set_never_turns_on(self):
        r = Rig(faults={"set_sleep": 1.5})
        pr = r.start("--steps", "3.70:5")
        self.assertTrue(r.wait_for(lambda: any(c[1].startswith("set") for c in r.calls())))
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=30)
        self.assertEqual(pr.returncode, 130, out + err)
        self.assertNotIn(["on"], r.writes())
        self.assertFalse(r.state()["output"])

    def test_sigterm_during_a_hold_turns_off_even_with_leave_on(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60", "--leave-on", "--every", "10")
        self.assertTrue(r.sampling())
        time.sleep(0.3)                                  # inside the 10 s wait
        t0 = time.time()
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=30)
        self.assertLess(time.time() - t0, 5)             # the wait is interruptible
        self.assertEqual(pr.returncode, 130, out + err)
        self.assertFalse(r.state()["output"])
        self.assertEqual(r.writes()[-1], ["off"])

    def test_lost_link_stops_after_three_reads_and_tries_off(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(lost=True)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("supply lost", out)
        self.assertIn(["off"], r.writes())

    def test_link_down_with_exit_0_counts_as_lost(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(disconnected=True)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("supply lost", out)

    def test_token_error_mid_run(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(status_exit=4)
        out, err = pr.communicate(timeout=60)
        # A refused token refuses the confirming read too: OFF unconfirmed (3) outranks the token (4).
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("the plan ended: token", out)
        self.assertIn(["off"], r.writes())
        self.assertTrue(r.rows()[-1]["note"].startswith("OFF NOT CONFIRMED"))

    def test_relay2_switched_on_mid_run_stops(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.relay("on")
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("relay 2 on", out)
        self.assertFalse(r.state()["output"])


class Parsing(unittest.TestCase):
    def module(self):
        spec = importlib.util.spec_from_file_location("riden_step_under_test", STEP)
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        return m

    def test_sweep_and_durations(self):
        rs = self.module()
        s = rs.parse_sweep("2.40:2.00:0.02:2m")
        self.assertEqual((len(s), s[0], s[-1]), (21, (2400, 120.0), (2000, 120.0)))
        self.assertEqual(rs.parse_steps("3.7:3m,3.2:90s,3.1:10"), [(3700, 180.0), (3200, 90.0), (3100, 10.0)])
        up = rs.parse_sweep("3.10:4.10:0.025:3m")
        self.assertEqual((up[0][0], up[-1][0], len(up)), (3100, 4100, 41))
        with self.assertRaises(ValueError):
            rs.parse_sweep("2.40:2.24:0.10:1")

    def test_relay_interlock(self):
        sys.path.insert(0, HERE)
        import bench_flags as bf
        d = tempfile.mkdtemp(prefix="riden-step-test-")
        DIRS.append(d)
        flag = os.path.join(d, "f")
        self.assertIsNone(bf.relay2_on_refused(2, True, flag))
        bf.set_supply_on_pack(True, flag)
        self.assertIsNotNone(bf.relay2_on_refused(2, True, flag))
        self.assertIsNotNone(bf.relay2_on_refused(0, True, flag))   # "all"
        self.assertIsNone(bf.relay2_on_refused(2, False, flag))
        self.assertIsNone(bf.relay2_on_refused(1, True, flag))
        bf.set_supply_on_pack(False, flag)
        self.assertIsNone(bf.relay2_on_refused(2, True, flag))


if __name__ == "__main__":
    unittest.main(verbosity=1)
