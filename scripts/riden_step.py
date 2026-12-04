#!/usr/bin/env python3
"""Step the bench supply (the Riden RD6006P, standing in for the keyboard's
pack) through a list of voltages, and log the supply, the power logger and,
optionally, the keyboard's own reading at every sample.

Run it inside a lease JD has granted, under ridenctl's heartbeat:

    ridenctl lease hold -- venv/bin/python scripts/riden_step.py \\
        --steps 3.70:3m,3.20:10m --board --out history/<dir>/step.csv

    # test 3, where the keyboard dies: 2.40 V down in 20 mV steps of 2 min
    ridenctl lease hold -- venv/bin/python scripts/riden_step.py \\
        --sweep 2.40:2.00:0.02:2m --stop-below-ma 5 --after 3.70:2m --board

--steps takes V:HOLD pairs; --sweep FROM:TO:STEP:HOLD makes them, in whole
millivolts, and refuses a step that doesn't divide the span. A hold is
seconds, or with s/m/h. --every sets the sampling (5 s). --imax is the
current limit at every step (0.3 A; at most 0.5, in whole mA).

Refuses, before touching the supply:
  - any voltage above 4.25 V (an absolute ceiling, whatever --vmax says: a
    full pack rests at ~4.19 V) or below --vmin (2.0 V);
  - unless `relay supply-on-pack on` has been run (scripts/bench_flags.py:
    usb_relay.py then refuses relay 2 on), and unless relay 2 reads OFF.
    The cable's 5 V would start the charger, which would push current back
    into a supply that can't sink it;
  - a supply that isn't connected and writable, or whose output is already
    on (ridenctl status --json);
  - --board while the daemon runs (macOS's raw HID is exclusive).

Stops, turning the output off and confirming it, when:
  - the output goes off by itself (the lease ended, a protection tripped, a
    panel key: every end of a lease turns it off) -- never turned back on;
  - a ridenctl write fails, three status reads in a row fail or show the
    link down, or a token error (exit 4);
  - relay 2 reads ON at a sample;
  - with --stop-below-ma: the supply's current and a fresh logger row both
    under it, for --stop-samples distinct logger rows in a row (the keyboard
    has died). Then --after's V:HOLD runs once (does it come back?);
  - Ctrl-C or SIGTERM (exit 130), or any error in the script itself.
The output's OFF is sent first, before any logging, and retried for up to
30 s until a connected read shows output false. --leave-on keeps it on only
after a plan (and its --after) that ran to its end.

--board reads HC_CONN and HC_BATTCFG each sample (the estimate in mV, the
5C median, the level, lights_cut, warned, reserve); pause the daemon first
(`launchctl bootout gui/$UID/com.jdlien.ak820pro.agent`). `present` comes
from ioreg (never an HID enumeration of the machine), empty when ioreg
fails. It is a 5 s sample: a reboot loop faster than that needs the Mac's
USB log (`log stream --predicate 'subsystem == "com.apple.iokit"'`) or the
analyser.

The CSV: time, step, v_set, sup_v, sup_i_ma, sup_mode, sup_output,
sup_protect, log_vbus_mv, log_vcell_mv, log_ma, log_mah, log_age_s,
present, relay2, est_mv, c5, level_pm, lights_cut, warned, reserve, note.

Exit: 0 the plan ran to its end (or the keyboard died and --after ran);
2 a refusal (here or by ridenctl); 3 the supply (link, output off by
itself, relay 2 on, OFF unconfirmed); 4 ridenctl's token; 130 a signal;
1 anything else. Tested against a stand-in for ridenctl
(scripts/riden_step_test.py).
"""
import argparse
import csv
import json
import math
import os
import re
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import bench_flags  # noqa: E402

V_CEILING_MV = 4250       # never above, whatever --vmax says
I_CEILING_MA = 500
LOGGER_CSV = os.path.join(ROOT, "history/power-bench-2026-10-15/power.csv")
LOGGER_FRESH_S = 3.0      # the logger writes once a second
RELAY_STATUS = [sys.executable, os.path.join(HERE, "usb_relay.py"), "status"]
AGENT = "com.jdlien.ak820pro.agent"
HC_CONN, HC_BATTCFG = 0x02, 0x0B
SET_VALUE, HEALTH_CHANNEL = 0x07, 0x13
BOARD_VID, BOARD_PID = 3141, 32777   # 0x0C45:0x8009, as ioreg prints them
OFF_DEADLINE_S = 30.0
CMD_TIMEOUT_S = 30

stop_requested = False


class Interrupted(Exception):
    pass


def die(msg, code=2):
    print(f"riden_step: {msg}", file=sys.stderr)
    sys.exit(code)


def checkpoint():
    if stop_requested:
        raise Interrupted()


def wait(seconds):
    """An interruptible sleep: a signal's flag ends it within 0.1 s."""
    end = time.monotonic() + seconds
    while not stop_requested:
        left = end - time.monotonic()
        if left <= 0:
            return
        time.sleep(min(0.1, left))


def on_signal(signum, frame):
    global stop_requested
    stop_requested = True


# --- the plan ---------------------------------------------------------------

def seconds(s):
    m = re.fullmatch(r"(\d+(?:\.\d+)?)([smh]?)", s.strip())
    if not m:
        raise ValueError(f"not a duration: {s!r}")
    v = float(m.group(1)) * {"": 1, "s": 1, "m": 60, "h": 3600}[m.group(2)]
    if not v > 0:
        raise ValueError(f"a hold must be above 0: {s!r}")
    return v


def millivolts(s):
    v = float(s)
    mv = round(v * 1000)
    if not math.isfinite(v) or abs(v * 1000 - mv) > 1e-6:
        raise ValueError(f"{s} V: whole millivolts only")
    return mv


def parse_steps(text):
    out = []
    for part in text.split(","):
        v, hold = part.split(":")
        out.append((millivolts(v), seconds(hold)))
    return out


def parse_sweep(text):
    a, b, step, hold = text.split(":")
    a, b, step, h = millivolts(a), millivolts(b), abs(millivolts(step)), seconds(hold)
    if step == 0:
        raise ValueError("a sweep's step must be above 0")
    if abs(b - a) % step:
        raise ValueError(f"the step {step} mV doesn't divide {a}-{b} mV")
    sign = -1 if b < a else 1
    return [(a + sign * i * step, h) for i in range(abs(b - a) // step + 1)]


# --- the supply, through ridenctl -------------------------------------------

class Supply:
    def __init__(self, exe, host=None):
        self.base = [exe] + (["--host", host] if host else [])

    def run(self, *args):
        try:
            r = subprocess.run(self.base + list(args), capture_output=True, text=True, timeout=CMD_TIMEOUT_S)
        except subprocess.TimeoutExpired:
            return 124, "", f"ridenctl {args[0]}: no answer in {CMD_TIMEOUT_S} s"
        except OSError as e:
            return 127, "", f"ridenctl: {e}"
        return r.returncode, r.stdout, r.stderr

    def status(self):
        """(the parsed status or None, ridenctl's exit code, an error or "")."""
        rc, out, err = self.run("status", "--json")
        if rc != 0:
            return None, rc, f"status exit {rc}: {(err or out).strip()}"
        try:
            return json.loads(out), 0, ""
        except ValueError as e:
            return None, 1, f"status: not JSON ({e})"

    def write(self, *args):
        rc, out, err = self.run(*args)
        return rc, (err or out).strip()


def live(st):
    """The status's facts, each None where the reply doesn't say: connected,
    writable and output are taken only as explicit booleans."""
    s = (st or {}).get("state") or {}
    lv = s.get("live") or {}

    def b(x):
        return x if isinstance(x, bool) else None
    return {"connected": b((s.get("link") or {}).get("connected")), "writable": b(s.get("writable")),
            "output": b(lv.get("output")), "vOut": lv.get("vOut"), "iOut": lv.get("iOut"),
            "mode": lv.get("mode", ""), "protect": lv.get("protect", "")}


def number(x):
    try:
        v = float(x)
    except (TypeError, ValueError):
        return None
    return v if math.isfinite(v) else None


# --- the logger, the relay and the board ------------------------------------

LOG_COLS = ["time", "epoch", "qt_ms", "vbus_mv", "vshunt_uv", "current_ma", "charge_mah", "temp_c",
            "vcell_mv", "soc_pct", "crate_pct_h"]


def logger_row(path):
    """The newest complete row (newline-ended), or {}."""
    try:
        with open(path, "rb") as f:
            f.seek(0, os.SEEK_END)
            n = f.tell()
            f.seek(max(0, n - 8192))
            text = f.read().decode(errors="replace")
    except OSError:
        return {}
    for line in reversed(text.split("\n")[:-1]):     # the last piece has no newline: partial, or empty
        vals = line.strip().split(",")
        if len(vals) == len(LOG_COLS) and not line.startswith("time,"):
            return dict(zip(LOG_COLS, vals))
    return {}


def relay2(cmd):
    """True (ON), False (off), or None (unreadable)."""
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return None
    if r.returncode != 0:
        return None
    if re.search(r"\brelay 2 ON\b", r.stdout):
        return True
    if re.search(r"\brelay 2 off\b", r.stdout):
        return False
    return None


def board_present():
    """True or False by ioreg's USB plane, None if ioreg fails."""
    try:
        r = subprocess.run(["ioreg", "-p", "IOUSB", "-l", "-w0"], capture_output=True, text=True, timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return None
    if r.returncode != 0:
        return None
    for dev in r.stdout.split("+-o ")[1:]:
        if f'"idProduct" = {BOARD_PID}' in dev and f'"idVendor" = {BOARD_VID}' in dev:
            return True
    return False


class Board:
    """The keyboard over raw HID, opened by its VID/PID (ak820health's path),
    reopened after it drops off USB. Any failure is missing telemetry, never
    an exception into the run."""

    def __init__(self):
        sys.path.insert(0, os.path.join(ROOT, "hostagent"))
        self.h = None

    def open(self):
        try:
            from ak820health import open_device
            self.h = open_device(tries=2, delay=0.1)
        except BaseException as e:      # SystemExit from open_device, or anything hid raises
            if isinstance(e, KeyboardInterrupt):
                raise
            self.h = None
        return self.h is not None

    def xfer(self, cmd, args=()):
        if self.h is None and not self.open():
            return None
        args = list(args)
        try:
            self.h.write(bytes([0x00, SET_VALUE, HEALTH_CHANNEL, cmd] + args + [0x00] * (29 - len(args))))
            for _ in range(5):
                rep = self.h.read(32, 500)
                if not rep:
                    break
                if len(rep) >= 32 and rep[0] == SET_VALUE and rep[1] == HEALTH_CHANNEL and rep[2] == cmd:
                    return bytes(rep)
        except Exception:
            self.close()
        return None

    def read(self):
        out = {}
        r = self.xfer(HC_CONN)
        if r is not None and r[31] >= 3:               # BATTERY_PROTO_VERSION 3 and up: the v3 layout
            out["c5"] = "" if r[21] == 0xFF else r[21]
            out["est_mv"] = "" if r[21] == 0xFF else r[26] | (r[27] << 8)
            lvl = r[24] | (r[25] << 8)
            out["level_pm"] = "" if lvl == 0xFFFF else lvl
        c = self.xfer(HC_BATTCFG, [0])
        if c is not None:
            out["lights_cut"], out["warned"], out["reserve"] = c[8], c[9], c[12]
        return out

    def close(self):
        try:
            if self.h is not None:
                self.h.close()
        except Exception:
            pass
        self.h = None


def agent_running():
    if sys.platform != "darwin":
        return False
    try:
        r = subprocess.run(["launchctl", "print", f"gui/{os.getuid()}/{AGENT}"], capture_output=True, text=True,
                           timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return True                      # can't tell: assume it holds raw HID
    return r.returncode == 0 and re.search(r"^\s*state = running", r.stdout, re.M) is not None


# --- the run ----------------------------------------------------------------

class Run:
    FIELDS = ["time", "step", "v_set", "sup_v", "sup_i_ma", "sup_mode", "sup_output", "sup_protect",
              "log_vbus_mv", "log_vcell_mv", "log_ma", "log_mah", "log_age_s", "present", "relay2",
              "est_mv", "c5", "level_pm", "lights_cut", "warned", "reserve", "note"]

    def __init__(self, a, sup, writer, f, board, relay_cmd):
        self.a, self.sup, self.w, self.f, self.board, self.relay_cmd = a, sup, writer, f, board, relay_cmd
        self.live = False          # set BEFORE `on` goes out: the output may be on from then
        self.turned_on = False
        self.lost = 0
        self.low_run = 0
        self.last_low_epoch = None
        self.rc = 0

    def log(self, row):
        try:
            self.w.writerow(row)
            self.f.flush()
        except Exception as e:      # a full disk mustn't stop the shutdown
            print(f"riden_step: the CSV write failed: {e}", file=sys.stderr)
        parts = [row.get("time", ""), f"step {row.get('step')}", f"set {row.get('v_set')}",
                 f"sup {row.get('sup_v')} V {row.get('sup_i_ma')} mA",
                 f"logger {row.get('log_vcell_mv')} mV {row.get('log_ma')} mA"]
        if self.board is not None:
            parts.append(f"est {row.get('est_mv')} cut {row.get('lights_cut')} res {row.get('reserve')}")
        if row.get("note"):
            parts.append(f"[{row['note']}]")
        try:
            print("  " + "  ".join(str(p) for p in parts), flush=True)
        except Exception:
            pass

    def sample(self, step, mv, note=""):
        """One sample. Returns (row, status facts or None, why to stop or None)."""
        row = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "step": step, "v_set": f"{mv / 1000:.3f}",
               "note": note}
        st, code, err = self.sup.status()
        facts = live(st) if st is not None else None
        stop = None
        if code == 4:
            stop, self.rc = "token", 4
        if facts is None or facts["connected"] is not True:
            self.lost += 1
            row["note"] = (note + " " + (err or "the link is down")).strip()
        else:
            self.lost = 0
            i = number(facts["iOut"])
            row.update(sup_v=facts["vOut"], sup_i_ma=None if i is None else round(i * 1000, 3),
                       sup_mode=facts["mode"], sup_output=facts["output"], sup_protect=facts["protect"])
            if facts["output"] is False and self.turned_on:
                stop, self.rc = "output off", 3
        if self.lost >= 3 and not stop:
            stop, self.rc = "supply lost", 3
        lg = logger_row(self.a.logger)
        ep = number(lg.get("epoch"))
        age = None if ep is None else time.time() - ep
        row.update(log_vbus_mv=lg.get("vbus_mv"), log_vcell_mv=lg.get("vcell_mv"), log_ma=lg.get("current_ma"),
                   log_mah=lg.get("charge_mah"), log_age_s=None if age is None else round(age, 1))
        if not self.a.no_presence:
            p = board_present()
            row["present"] = "" if p is None else int(p)
        r2 = relay2(self.relay_cmd)
        row["relay2"] = "" if r2 is None else int(r2)
        if r2 is True and not stop:
            stop, self.rc = "relay 2 on", 3
        if self.board is not None and not stop:
            row.update(self.board.read())
        if stop is None and self.a.stop_below_ma is not None and step.isdigit():
            stop = self.judge_death(facts, lg, age)
        self.log(row)
        return row, facts, stop

    def judge_death(self, facts, lg, age):
        """Both meters under the threshold, on a fresh logger row not counted
        before; missing or stale evidence breaks the streak."""
        thr = self.a.stop_below_ma
        si = None if facts is None or facts["connected"] is not True else number(facts["iOut"])
        li = number(lg.get("current_ma"))
        ep = number(lg.get("epoch"))
        if si is None or li is None or ep is None or age is None or age > LOGGER_FRESH_S:
            self.low_run, self.last_low_epoch = 0, None
            return None
        if abs(si * 1000) < thr and abs(li) < thr:
            if ep != self.last_low_epoch:
                self.low_run += 1
                self.last_low_epoch = ep
            return "died" if self.low_run >= self.a.stop_samples else None
        self.low_run, self.last_low_epoch = 0, None
        return None

    def write(self, *args):
        """A write that must succeed; returns why to stop, or None."""
        code, msg = self.sup.write(*args)
        if code != 0:
            self.rc = 4 if code == 4 else 2 if code == 2 else 3
            return f"{args[0]} failed (exit {code}): {msg}"
        return None

    def steps(self, plan, label):
        for i, (mv, hold) in enumerate(plan):
            step = f"{label}{i}"
            checkpoint()
            why = self.write("set", f"{mv / 1000:.3f}", f"{self.a.imax_ma / 1000:.3f}")
            checkpoint()
            if why:
                return why
            if not self.turned_on:
                self.live = True                     # before `on`: its reply can be lost
                why = self.write("on")
                checkpoint()
                if why:
                    return why
                why = self.confirm_on()              # a status read can lag the write
                if why:
                    return why
                self.turned_on = True
            end = time.monotonic() + hold
            note = "step"
            while True:
                checkpoint()
                _, _, stop = self.sample(step, mv, note)
                note = ""
                if stop:
                    return stop
                left = end - time.monotonic()
                if left <= 0:
                    break
                wait(min(self.a.every, left))
        return "done"

    def confirm_on(self, within=5.0):
        """None once a connected read shows the output on; else why not."""
        end = time.monotonic() + within
        while True:
            st, code, err = self.sup.status()
            if code == 4:
                self.rc = 4
                return "token"
            facts = live(st) if st is not None else None
            if facts and facts["connected"] is True and facts["output"] is True:
                return None
            checkpoint()
            if time.monotonic() >= end:
                self.rc = 3
                return "on not confirmed"
            wait(0.5)

    def shut_off(self):
        """OFF first, then a connected read showing output false, retried
        until --off-deadline (30 s). Returns (confirmed, the status facts, a note)."""
        end = time.monotonic() + self.a.off_deadline
        notes = []
        while True:
            code, msg = self.sup.write("off")
            if code != 0:
                notes.append(f"off exit {code}: {msg}")
            st, scode, err = self.sup.status()
            facts = live(st) if st is not None else None
            if facts and facts["connected"] is True and facts["output"] is False:
                return True, facts, "; ".join(notes)
            notes.append(err or f"read: connected {facts and facts['connected']}, output {facts and facts['output']}")
            if time.monotonic() >= end:
                return False, facts, "; ".join(notes[-3:])
            time.sleep(2)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--steps", help="V:HOLD[,V:HOLD...]")
    g.add_argument("--sweep", help="FROM:TO:STEP:HOLD")
    ap.add_argument("--imax", default="0.3", help="current limit, A, in whole mA (0.3; at most 0.5)")
    ap.add_argument("--vmax", default="4.25", help="highest voltage allowed (at most 4.25)")
    ap.add_argument("--vmin", default="2.0", help="lowest voltage allowed (2.0)")
    ap.add_argument("--every", type=float, default=5.0, help="seconds between samples (5)")
    ap.add_argument("--stop-below-ma", type=float, help="stop when both currents stay under this (the board died)")
    ap.add_argument("--stop-samples", type=int, default=3, help="fresh logger rows in a row under it (3)")
    ap.add_argument("--after", help="V:HOLD to run once after a --stop-below-ma stop")
    ap.add_argument("--board", action="store_true", help="read the keyboard over raw HID (pause the daemon first)")
    ap.add_argument("--leave-on", action="store_true", help="leave the output on after a plan that ran to its end")
    ap.add_argument("--out", help="CSV path (default: ./riden-step-<time>.csv)")
    ap.add_argument("--logger", default=LOGGER_CSV, help="the power logger's CSV")
    ap.add_argument("--ridenctl", default=os.path.expanduser("~/.local/bin/ridenctl"))
    ap.add_argument("--host", help="ridenctl --host (ridenboard's simulator, say)")
    ap.add_argument("--relay-status-cmd", default=None, help=argparse.SUPPRESS)   # tests
    ap.add_argument("--pack-flag", default=None, help=argparse.SUPPRESS)          # tests
    ap.add_argument("--no-presence", action="store_true", help=argparse.SUPPRESS)  # tests
    ap.add_argument("--off-deadline", type=float, default=OFF_DEADLINE_S, help=argparse.SUPPRESS)  # tests
    a = ap.parse_args(argv)

    try:
        plan = parse_steps(a.steps) if a.steps else parse_sweep(a.sweep)
        after = parse_steps(a.after) if a.after else []
        vmax, vmin = millivolts(a.vmax), millivolts(a.vmin)
        imax = float(a.imax)
    except ValueError as e:
        die(str(e))
    if vmax > V_CEILING_MV:
        die(f"--vmax {a.vmax} is above the {V_CEILING_MV / 1000} V ceiling")
    for mv, _ in plan + after:
        if not vmin <= mv <= vmax:
            die(f"{mv / 1000} V is outside {vmin / 1000}-{vmax / 1000} V")
    a.imax_ma = round(imax * 1000)
    if not math.isfinite(imax) or abs(imax * 1000 - a.imax_ma) > 1e-6 or not 0 < a.imax_ma <= I_CEILING_MA:
        die(f"--imax {a.imax}: whole mA, above 0 and at most {I_CEILING_MA / 1000} A")
    if not (math.isfinite(a.every) and 0 < a.every <= 60):
        die(f"--every {a.every}: above 0 and at most 60 s")
    if a.stop_below_ma is not None and not (math.isfinite(a.stop_below_ma) and a.stop_below_ma > 0):
        die(f"--stop-below-ma {a.stop_below_ma}: a number above 0")
    if a.stop_samples < 1:
        die("--stop-samples: at least 1")
    if a.after and a.stop_below_ma is None:
        die("--after runs only after a --stop-below-ma stop")

    if not bench_flags.supply_on_pack(a.pack_flag):
        die("supply-on-pack isn't set: run `venv/bin/python scripts/usb_relay.py supply-on-pack on` "
            "(relay 2 off and held off) before the pack comes out")
    relay_cmd = a.relay_status_cmd.split() if a.relay_status_cmd else RELAY_STATUS
    r2 = relay2(relay_cmd)
    if r2 is not False:
        die("relay 2 must read off: " + ("it is ON" if r2 else "its state can't be read"), 3)
    if a.board and agent_running():
        die(f"the daemon is running and holds raw HID: `launchctl bootout gui/$UID/{AGENT}` first")

    sup = Supply(a.ridenctl, a.host)
    st, code, err = sup.status()
    if st is None:
        die(err, 4 if code == 4 else 3)
    facts = live(st)
    if facts["connected"] is not True or facts["writable"] is not True:
        die(f"the supply isn't ready (connected {facts['connected']}, writable {facts['writable']}); "
            "check it's on and ridenboard has its link", 3)
    if facts["output"] is not False:
        die(f"the supply's output reads {facts['output']}, not off: turn it off and check what's on the "
            "terminals first", 3)

    out = a.out or f"riden-step-{time.strftime('%Y%m%d-%H%M%S')}.csv"
    board = Board() if a.board else None
    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)
    print(f"riden_step: {len(plan)} step(s), {sum(h for _, h in plan) / 60:.1f} min; logging to {out}", flush=True)

    with open(out, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=Run.FIELDS)
        w.writeheader()
        run = Run(a, sup, w, f, board, relay_cmd)
        outcome = None
        try:
            outcome = run.steps(plan, "")
            print(f"riden_step: the plan ended: {outcome}", flush=True)
            if outcome == "died" and after:
                o2 = run.steps(after, "after")
                print(f"riden_step: --after ended: {o2}", flush=True)
                outcome = "died, after done" if o2 == "done" else f"died, after: {o2}"
        except Interrupted:
            outcome, run.rc = "signal", 130
        except BaseException as e:
            outcome, run.rc = f"error: {e!r}", 1
            print(f"riden_step: {outcome}", file=sys.stderr)
        finally:
            ok_end = outcome in ("done", "died, after done")
            if run.live and not (a.leave_on and ok_end):
                confirmed, facts, note = run.shut_off()
                row = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "step": "end", "v_set": "",
                       "note": ("off confirmed" if confirmed else "OFF NOT CONFIRMED") + (f" ({note})" if note else "")}
                if facts:
                    row.update(sup_v=facts["vOut"], sup_output=facts["output"], sup_protect=facts["protect"])
                run.log(row)
                if not confirmed:
                    print("riden_step: WARNING the output's OFF was not confirmed: `ridenctl off`, and look at "
                          "the supply", file=sys.stderr)
                    run.rc = 3
            if board is not None:
                board.close()
    if outcome not in ("done", "died, after done") and run.rc == 0:
        run.rc = 1
    print(f"riden_step: {outcome}; exit {run.rc}", flush=True)
    return run.rc


if __name__ == "__main__":
    sys.exit(main())
