#!/usr/bin/env python3
"""Tests for scripts/riden_step.py and the supply-on-pack interlock.

    python3 scripts/riden_step_test.py
    RIDEN_STEP=/path/to/a/mutant.py python3 scripts/riden_step_test.py

Each test copies riden_step.py (or the mutant) and bench_flags.py into a
temp directory beside a fake usb_relay.py, and runs it with HOME there, so
the supply-on-pack flag and the bench lock are the test's own. The relay's
state is a file the test can flip (off, on, garbage, busy, stuck).

ridenctl is a stand-in that keeps the supply's state in state.json
(replaced atomically) and logs every call with its host. Faults come from
faults.json, which only the test writes: a status exit code or delay, a
lost or disconnected link, N lost reads then recovery, a reply without the
output field or with a malformed live block, the output going off by
itself, a refused or slow set, an `on` whose reply is lost or that lands at
other settings, OFFs that fail. The keyboard is a constant-power load
(0.3 W) that stops drawing below a set voltage.

The power logger is a thread in the test appending rows on its own clock
(the stand-in can also write one per status, for the plain runs), so the
death rule sees rows between samples, stale rows and disagreement.

The interlock's own tests drive usb_relay.main() with a fake hid module.

No hardware, no lease, no HID: --no-presence skips ioreg, --board is not
used.
"""
import csv
import importlib
import importlib.util
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import types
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
def save():
    tmp = sp + ".tmp"
    with open(tmp, "w") as f:
        json.dump(st, f)
    os.replace(tmp, sp)
def note(s):
    with open(os.path.join(d, "calls.log"), "a") as f:
        f.write(host + "|" + " ".join(args) + ("|" + s if s else "") + "\n")
def i_out():
    if not st["output"] or st["vSet"] < fa.get("dies_below", 0):
        return 0.0
    return round(0.3 / st["vSet"], 6)
def logger():
    if fa.get("logger", "follow") != "follow":
        return
    v = st["vSet"] * 1000 if st["output"] else 0
    with open(os.path.join(d, "power.csv"), "a") as f:
        f.write("t,%.3f,0,%.3f,0,%.4f,1.0,24,%.3f,90,0\n" % (time.time(), v, i_out() * 1000, v))
cmd = args[0]
if cmd == "status":
    st["status_n"] = st.get("status_n", 0) + 1
    if fa.get("off_after_status") and st["status_n"] >= fa["off_after_status"]:
        st["output"] = False
    save()
    if fa.get("status_sleep"):
        time.sleep(fa["status_sleep"])
    if fa.get("status_exit"):
        note("FAIL"); print("status failed", file=sys.stderr); sys.exit(fa["status_exit"])
    if fa.get("lost") or st.get("lost_used", 0) < fa.get("lost_next", 0):
        st["lost_used"] = st.get("lost_used", 0) + 1
        save(); note("FAIL"); print("supply not connected", file=sys.stderr); sys.exit(3)
    logger(); note("")
    lv = {"vSet": st["vSet"], "iSet": st["iSet"], "vOut": st["vSet"] if st["output"] else 0,
          "iOut": i_out(), "mode": "CV", "protect": ""}
    if not fa.get("no_output"):
        lv["output"] = st["output"]
    if fa.get("live_bad"):
        lv = ["lost"]
    print(json.dumps({"state": {"link": {"connected": not fa.get("disconnected", False)},
                                "writable": fa.get("writable", True), "live": lv}}))
elif cmd == "set":
    st["set_n"] = st.get("set_n", 0) + 1
    save()
    if fa.get("set_sleep"):
        time.sleep(fa["set_sleep"])
    if fa.get("refuse_set_at") == st["set_n"]:
        note("REFUSED"); print("refused: above the lease's caps", file=sys.stderr); sys.exit(2)
    st["vSet"] = float(args[1]); st["iSet"] = float(args[2])
    save(); note("")
elif cmd == "on":
    st["output"] = True
    st.update(fa.get("on_sets", {}))
    save(); note("")
    if fa.get("on_lost_reply"):
        print("no reply", file=sys.stderr); sys.exit(3)
elif cmd == "off":
    st["off_n"] = st.get("off_n", 0) + 1
    if st["off_n"] <= fa.get("off_fails", 0):
        save(); note("FAIL"); print("supply not connected", file=sys.stderr); sys.exit(3)
    st["output"] = False; save(); note("")
else:
    note("UNKNOWN"); print("unknown " + cmd, file=sys.stderr); sys.exit(2)
'''

FAKE_RELAY = r'''
import os, sys
d = os.path.dirname(os.path.abspath(__file__))
p = os.path.join(d, "relay.txt")
st = open(p).read().strip()
args = sys.argv[1:]
with open(os.path.join(d, "relay-calls.log"), "a") as f:
    f.write(" ".join(args) + "\n")
if args == ["status"]:
    if st == "garbage":
        print("???")
    elif st == "busy":
        sys.exit("exclusive access and device already open")
    else:
        print("relay 1 off (key), relay 2 %s (power)" % ("ON" if st == "on" else "off"))
elif args == ["off", "2"]:
    if st == "stuck":
        sys.exit("read-back does not match the command")
    open(p, "w").write("off")
    print("relay 1 off (key), relay 2 off (power)")
else:
    sys.exit(2)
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


class LogWriter(threading.Thread):
    """The power logger: a row every `period` s, its current from `ma()`,
    its epoch shifted by `skew` (stale or future-dated rows)."""

    def __init__(self, path, ma, period=0.05, skew=0.0, rows=True):
        super().__init__(daemon=True)
        self.path, self.ma, self.period, self.skew, self.rows = path, ma, period, skew, rows
        self.halt = threading.Event()

    def run(self):
        while self.rows and not self.halt.is_set():
            with open(self.path, "a") as f:
                f.write("t,%.3f,0,2400,0,%.4f,1.0,24,2400,90,0\n" % (time.time() + self.skew, self.ma()))
            self.halt.wait(self.period)

    def stop(self):
        self.halt.set()
        self.join(2)


class Rig:
    def __init__(self, faults=None, output=False, flag=True, relay="off"):
        self.dir = tempfile.mkdtemp(prefix="riden-step-test-")
        DIRS.append(self.dir)
        self.home = os.path.join(self.dir, "home")
        os.makedirs(self.home)
        shutil.copy(STEP, os.path.join(self.dir, "riden_step.py"))
        shutil.copy(os.path.join(HERE, "bench_flags.py"), self.dir)
        with open(os.path.join(self.dir, "usb_relay.py"), "w") as f:
            f.write(FAKE_RELAY)
        self.fake = os.path.join(self.dir, "ridenctl")
        with open(self.fake, "w") as f:
            f.write("#!" + sys.executable + "\n" + FAKE)
        os.chmod(self.fake, 0o755)
        self.relay(relay)
        write_json(os.path.join(self.dir, "state.json"), {"vSet": 3.3, "iSet": 0.002, "output": output})
        self.faults(**(faults or {}))
        self.logger = os.path.join(self.dir, "power.csv")
        with open(self.logger, "w") as f:
            f.write("time,epoch,qt_ms,vbus_mv,vshunt_uv,current_ma,charge_mah,temp_c,vcell_mv,soc_pct,crate_pct_h\n")
        if flag:
            self.flag(True)
        self.n = 0
        self.out = None

    def flag(self, on):
        p = os.path.join(self.home, ".local", "state", "ak820pro", "supply-on-pack")
        if on:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "w").close()
        elif os.path.exists(p):
            os.remove(p)

    def faults(self, **fa):
        write_json(os.path.join(self.dir, "faults.json"), fa)

    def relay(self, s):
        with open(os.path.join(self.dir, "relay.txt"), "w") as f:
            f.write(s)

    def relay_calls(self):
        p = os.path.join(self.dir, "relay-calls.log")
        return read(p).splitlines() if os.path.exists(p) else []

    def args(self, *extra):
        self.n += 1
        self.out = os.path.join(self.dir, f"out{self.n}.csv")
        return [sys.executable, os.path.join(self.dir, "riden_step.py"), "--ridenctl", self.fake,
                "--logger", self.logger, "--out", self.out, "--every", "0.05", "--no-presence",
                "--off-deadline", "3", *extra]

    def env(self):
        return dict(os.environ, FAKE_DIR=self.dir, HOME=self.home)

    def run(self, *extra):
        return subprocess.run(self.args(*extra), capture_output=True, text=True, env=self.env(), timeout=120)

    def start(self, *extra):
        return subprocess.Popen(self.args(*extra), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                env=self.env())

    def calls(self):
        p = os.path.join(self.dir, "calls.log")
        return [l.split("|") for l in read(p).splitlines()] if os.path.exists(p) else []

    def writes(self):
        return [c[1].split() for c in self.calls() if c[1].split()[0] in ("set", "on", "off")]

    def state(self):
        return json.loads(read(os.path.join(self.dir, "state.json")))

    def rows(self):
        if not self.out or not os.path.exists(self.out):
            return []
        with open(self.out) as f:
            return list(csv.DictReader(f))

    def wait_for(self, pred, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            try:
                if pred():
                    return True
            except (ValueError, OSError, KeyError):
                pass
            time.sleep(0.02)
        return False

    def sampling(self):
        """The run has logged a sample of its first step (past `on` and its check)."""
        return self.wait_for(lambda: any(x["step"] == "0" for x in self.rows()))


class Refusals(unittest.TestCase):
    def refused(self, rig, *args, code=2):
        p = rig.run(*args)
        self.assertEqual(p.returncode, code, p.stdout + p.stderr)
        self.assertEqual(rig.writes(), [], "no write may reach the supply")
        return p

    def test_no_supply_on_pack_flag(self):
        p = self.refused(Rig(flag=False), "--steps", "3.7:0.1")
        self.assertIn("supply-on-pack", p.stderr)

    def test_relay2_on_unreadable_or_busy(self):
        for s in ("on", "garbage", "busy"):
            self.refused(Rig(relay=s), "--steps", "3.7:0.1", code=3)

    def test_voltage_limits(self):
        self.refused(Rig(), "--steps", "4.3:0.1")
        self.refused(Rig(), "--steps", "3.7:0.1", "--vmax", "4.5")
        self.refused(Rig(), "--sweep", "2.4:1.9:0.1:0.1")
        self.refused(Rig(), "--steps", "3.7005:0.1")                 # under a millivolt
        self.refused(Rig(), "--sweep", "2.40:2.24:0.10:0.1")         # doesn't divide: would reach 2.20

    def test_argument_checks(self):
        for extra in (["--imax", "0.2506"], ["--imax", "0.2999999999"], ["--imax", "0.6"], ["--imax", "0"],
                      ["--imax", "nan"], ["--imax", "inf"], ["--every", "-1"], ["--stop-below-ma", "nan"],
                      ["--stop-below-ma", "5", "--stop-samples", "0"], ["--after", "3.7:0.1"],
                      ["--off-deadline", "inf"]):
            self.refused(Rig(), "--steps", "3.7:0.1", *extra)
        self.refused(Rig(), "--steps", "3.7:0")
        self.refused(Rig(), "--steps", "3.7:1" + "0" * 400)

    def test_out_must_be_new_and_not_the_logger(self):
        r = Rig()
        for out in (r.logger, os.path.join(r.dir, "exists.csv")):
            if not os.path.exists(out):
                open(out, "w").close()
            p = subprocess.run([sys.executable, os.path.join(r.dir, "riden_step.py"), "--ridenctl", r.fake,
                                "--logger", r.logger, "--out", out, "--steps", "3.7:0.1", "--no-presence"],
                               capture_output=True, text=True, env=r.env())
            self.assertEqual(p.returncode, 2, p.stderr)
        self.assertTrue(read(r.logger).startswith("time,epoch"))
        self.assertEqual(r.writes(), [])

    def test_supply_not_ready(self):
        self.refused(Rig(faults={"disconnected": True}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"writable": False}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"no_output": True}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"live_bad": True}), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(output=True), "--steps", "3.7:0.1", code=3)
        self.refused(Rig(faults={"status_exit": 4}), "--steps", "3.7:0.1", code=4)
        self.refused(Rig(faults={"status_exit": 2}), "--steps", "3.7:0.1", code=2)

    def test_one_run_at_a_time(self):
        r = Rig()
        pa = r.start("--steps", "3.70:30")
        self.assertTrue(r.sampling())
        out_a = r.out
        p = r.run("--steps", "3.70:0.1")
        self.assertEqual(p.returncode, 2, p.stderr)
        self.assertIn("lock", p.stderr)
        pa.send_signal(signal.SIGTERM)
        pa.communicate(timeout=30)
        self.assertEqual(sum(1 for w in r.writes() if w == ["on"]), 1)
        self.assertTrue(os.path.exists(out_a))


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
        r = Rig(faults={"off_after_status": 5})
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

    def test_on_with_lost_reply_still_turns_off(self):
        r = Rig(faults={"on_lost_reply": True})
        p = r.run("--steps", "3.70:0.1")
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        self.assertEqual(r.writes()[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_on_at_other_settings_stops(self):
        r = Rig(faults={"on_sets": {"vSet": 4.1, "iSet": 0.3}})
        p = r.run("--steps", "3.30:0.5", "--imax", "0.1")
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        self.assertIn("other settings", p.stdout)
        self.assertEqual(r.writes()[-1], ["off"])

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

    def test_a_failed_off_is_not_confirmed_by_a_stale_read(self):
        # Every OFF fails, while the status still reads output false (as a stale
        # pre-ON snapshot would): never confirmed.
        r = Rig()
        pr = r.start("--steps", "3.70:30")
        self.assertTrue(r.sampling())
        r.faults(off_fails=99, off_after_status=1)        # the next reads say off; OFF itself fails
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=60)
        self.assertNotEqual(pr.returncode, 0, out + err)
        self.assertTrue(r.rows()[-1]["note"].startswith("OFF NOT CONFIRMED"), r.rows()[-1])

    def test_unknown_or_malformed_output_at_shutdown_is_not_confirmation(self):
        for fault in ({"no_output": True}, {"live_bad": True}):
            r = Rig()
            pr = r.start("--steps", "3.70:30")
            self.assertTrue(r.sampling())
            r.faults(**fault)
            pr.send_signal(signal.SIGTERM)
            out, err = pr.communicate(timeout=60)
            self.assertEqual(pr.returncode, 3, out + err)
            self.assertTrue(r.rows()[-1]["note"].startswith("OFF NOT CONFIRMED"))


class Death(unittest.TestCase):
    def sweep(self, r, writer, *extra):
        writer.start()
        try:
            return r.run("--sweep", "2.40:2.00:0.05:0.4", "--every", "0.1", "--stop-below-ma", "5", *extra)
        finally:
            writer.stop()

    def test_both_meters_low_stops_then_after_runs(self):
        r = Rig(faults={"dies_below": 2.25, "logger": "none"})
        w = LogWriter(r.logger, lambda: 0.0 if r.state()["vSet"] < 2.25 else 120.0)
        p = self.sweep(r, w, "--stop-samples", "3", "--after", "3.70:0.1")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("the keyboard died", p.stdout)
        sets = [x[1] for x in r.writes() if x[0] == "set"]
        self.assertEqual(sets[-1], "3.700")
        self.assertIn("2.200", sets)
        self.assertNotIn("2.000", sets)
        self.assertEqual(r.writes()[-1], ["off"])

    def test_supply_low_logger_high_is_not_death(self):
        r = Rig(faults={"dies_below": 2.25, "logger": "none"})
        p = self.sweep(r, LogWriter(r.logger, lambda: 50.0))
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertNotIn("died", p.stdout)

    def test_logger_low_supply_high_is_not_death(self):
        r = Rig(faults={"logger": "none"})
        p = self.sweep(r, LogWriter(r.logger, lambda: 0.1))
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertNotIn("died", p.stdout)

    def test_stale_future_or_missing_logger_is_not_death(self):
        for skew, rows in ((-60.0, True), (60.0, True), (0.0, False)):
            r = Rig(faults={"dies_below": 9, "logger": "none"})
            p = self.sweep(r, LogWriter(r.logger, lambda: 0.0, skew=skew, rows=rows))
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
            self.assertNotIn("died", p.stdout)

    def test_a_high_row_between_samples_breaks_the_streak(self):
        # Mostly low rows, a high one every fourth: the newest row at a sample is
        # usually low, but every 0.3 s window between samples holds a high one.
        r = Rig(faults={"dies_below": 9, "logger": "none"})
        n = [0]

        def ma():
            n[0] += 1
            return 50.0 if n[0] % 4 == 0 else 0.0
        w = LogWriter(r.logger, ma, period=0.05)
        w.start()
        try:
            p = r.run("--steps", "2.40:2", "--every", "0.3", "--stop-below-ma", "5", "--stop-samples", "2")
        finally:
            w.stop()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertNotIn("died", p.stdout)

    def test_unknown_output_is_not_a_death_vote(self):
        r = Rig(faults={"dies_below": 9, "logger": "none"})
        w = LogWriter(r.logger, lambda: 0.0)
        w.start()
        try:
            pr = r.start("--steps", "2.40:30", "--every", "0.1", "--stop-below-ma", "5", "--stop-samples", "5")
            self.assertTrue(r.sampling())
            r.faults(dies_below=9, logger="none", no_output=True)
            out, err = pr.communicate(timeout=60)
        finally:
            w.stop()
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("supply lost", out)
        self.assertNotIn("died", out)


class Interruptions(unittest.TestCase):
    def test_sigterm_during_the_first_set_never_turns_on(self):
        r = Rig(faults={"set_sleep": 1.5})
        pr = r.start("--steps", "3.70:5")
        self.assertTrue(r.wait_for(lambda: r.state().get("set_n", 0) >= 1))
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

    def test_sigterm_during_the_final_sample_with_leave_on_turns_off(self):
        r = Rig()
        pr = r.start("--steps", "3.70:0.5", "--leave-on", "--every", "10")
        self.assertTrue(r.sampling())
        r.faults(status_sleep=2.0)                       # the final sample's status hangs
        time.sleep(1.0)
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 130, out + err)
        self.assertEqual(r.writes()[-1], ["off"])
        self.assertFalse(r.state()["output"])

    def test_sigterm_during_preflight_touches_nothing(self):
        r = Rig(faults={"status_sleep": 2.0})
        pr = r.start("--steps", "3.70:5")
        self.assertTrue(r.wait_for(lambda: r.state().get("status_n", 0) >= 1))
        pr.send_signal(signal.SIGTERM)
        out, err = pr.communicate(timeout=30)
        self.assertEqual(pr.returncode, 130, out + err)
        self.assertEqual(r.writes(), [])

    def test_two_lost_reads_recover_three_stop(self):
        r = Rig()
        pr = r.start("--steps", "3.70:1.5")
        self.assertTrue(r.sampling())
        r.faults(lost_next=2)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 0, out + err)
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(lost_next=3)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("supply lost", out)
        calls = r.calls()
        first_off = next(i for i, c in enumerate(calls) if c[1] == "off")
        failed = [c for c in calls[:first_off] if c[1].startswith("status") and c[-1] == "FAIL"]
        self.assertEqual(len(failed), 3)

    def test_link_down_with_exit_0_counts_as_lost(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(disconnected=True)
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("supply lost", out)

    def test_status_refused_mid_run(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(status_exit=2)
        out, err = pr.communicate(timeout=60)
        self.assertIn("status refused", out)
        self.assertIn(["off"], r.writes())
        self.assertNotEqual(pr.returncode, 0)

    def test_token_error_mid_run_sends_off_before_anything_else(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.faults(status_exit=4)
        out, err = pr.communicate(timeout=60)
        # A refused token refuses the confirming read too: OFF unconfirmed (3) outranks the token (4).
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("token", out)
        calls = r.calls()
        fail = next(i for i, c in enumerate(calls) if c[-1] == "FAIL")
        self.assertEqual(calls[fail + 1][1], "off")       # the very next call after the refused read

    def test_relay2_switched_on_mid_run_switches_it_off_then_the_supply(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.relay("on")
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("relay 2 on", out)
        self.assertIn("off 2", r.relay_calls())
        self.assertEqual(read(os.path.join(r.dir, "relay.txt")), "off")
        self.assertFalse(r.state()["output"])

    def test_relay_unreadable_twice_stops(self):
        r = Rig()
        pr = r.start("--steps", "3.70:60")
        self.assertTrue(r.sampling())
        r.relay("busy")
        out, err = pr.communicate(timeout=60)
        self.assertEqual(pr.returncode, 3, out + err)
        self.assertIn("relay 2 unreadable", out)
        self.assertFalse(r.state()["output"])


class FakeRelayDevice:
    """The DCT Tech relay for usb_relay.main(): feature reports in, its state byte out."""
    state = 0
    sent = []

    def __init__(self, path=None):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def send_feature_report(self, data):
        FakeRelayDevice.sent.append(bytes(data))
        cmd, n = data[1], data[2]
        if cmd == 0xFF:
            FakeRelayDevice.state |= 1 << (n - 1)
        elif cmd == 0xFD:
            FakeRelayDevice.state &= ~(1 << (n - 1))
        elif cmd == 0xFE:
            FakeRelayDevice.state |= 3
        elif cmd == 0xFC:
            FakeRelayDevice.state &= ~3

    def get_feature_report(self, rid, size):
        return bytes([0] * 8 + [FakeRelayDevice.state])


class Interlock(unittest.TestCase):
    def setUp(self):
        self.home = tempfile.mkdtemp(prefix="riden-step-test-")
        DIRS.append(self.home)
        self.old_home = os.environ.get("HOME")
        os.environ["HOME"] = self.home
        fake = types.ModuleType("hid")
        fake.enumerate = lambda vid, pid: [{"path": b"fake"}]
        fake.Device = FakeRelayDevice
        self.old_hid = sys.modules.get("hid")
        sys.modules["hid"] = fake
        sys.path.insert(0, HERE)
        for m in ("usb_relay", "bench_flags"):
            sys.modules.pop(m, None)
        self.ur = importlib.import_module("usb_relay")
        FakeRelayDevice.state, FakeRelayDevice.sent = 2, []     # relay 2 on, as the bench sits

    def tearDown(self):
        os.environ["HOME"] = self.old_home
        if self.old_hid is not None:
            sys.modules["hid"] = self.old_hid
        else:
            sys.modules.pop("hid", None)
        for m in ("usb_relay", "bench_flags"):
            sys.modules.pop(m, None)

    def cli(self, *argv):
        try:
            self.ur.main(list(argv))
            return None
        except SystemExit as e:
            return str(e.code)

    def test_arm_holds_relay2_off_until_disarmed(self):
        self.assertIsNone(self.cli("supply-on-pack", "on"))
        self.assertEqual(FakeRelayDevice.state & 2, 0)                    # switched off first
        self.assertTrue(os.path.exists(os.path.join(self.home, ".local/state/ak820pro/supply-on-pack")))
        sent = len(FakeRelayDevice.sent)
        for argv in (("on", "2"), ("on", "power"), ("power", "on"), ("on", "all"), ("toggle", "2")):
            self.assertIn("refused", self.cli(*argv) or "", argv)
        self.assertEqual(len(FakeRelayDevice.sent), sent)                 # nothing reached the relay
        self.assertEqual(FakeRelayDevice.state & 2, 0)
        self.assertIsNone(self.cli("on", "1"))                            # the key is unaffected
        self.assertIsNone(self.cli("off", "1"))
        self.assertIsNone(self.cli("supply-on-pack", "off"))
        self.assertIsNone(self.cli("on", "2"))
        self.assertEqual(FakeRelayDevice.state & 2, 2)

    def test_an_unreadable_flag_refuses(self):
        p = os.path.join(self.home, ".local/state/ak820pro/supply-on-pack")
        os.makedirs(p)                                                    # a directory: not a plain file
        self.assertIn("refused", self.cli("on", "2") or "")


class Parsing(unittest.TestCase):
    def module(self):
        spec = importlib.util.spec_from_file_location("riden_step_under_test", STEP)
        m = importlib.util.module_from_spec(spec)
        sys.path.insert(0, HERE)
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

    def test_csv_failure_while_energized_raises(self):
        rs = self.module()

        class Broken:
            def writerow(self, row):
                raise OSError("No space left on device")

        class A:
            board = None
        run = rs.Run(A(), None, Broken(), None, None, None)
        with self.assertRaises(OSError):
            run.log({"step": "0"})
        run.log({"step": "end"}, strict=False)          # after OFF: best effort

    def test_presence_matches_exact_ids(self):
        rs = self.module()
        fake = ('+-o Foo  <class IOUSBHostDevice>\n  "idProduct" = 32777\n  "idVendor" = 31410\n'
                '+-o Bar  <class IOUSBHostDevice>\n  "idProduct" = 327770\n  "idVendor" = 3141\n')
        real = rs.subprocess.run
        try:
            rs.subprocess.run = lambda *a, **k: types.SimpleNamespace(returncode=0, stdout=fake)
            self.assertFalse(rs.board_present())
            rs.subprocess.run = lambda *a, **k: types.SimpleNamespace(
                returncode=0, stdout=fake + '+-o AK  <class>\n  "idProduct" = 32777\n  "idVendor" = 3141\n')
            self.assertTrue(rs.board_present())
            rs.subprocess.run = lambda *a, **k: types.SimpleNamespace(returncode=1, stdout="")
            self.assertIsNone(rs.board_present())
        finally:
            rs.subprocess.run = real


if __name__ == "__main__":
    unittest.main(verbosity=1)
