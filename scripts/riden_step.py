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

Refuses, before touching the supply (exit 2 unless noted):
  - any voltage above 4.25 V (an absolute ceiling, whatever --vmax says: a
    full pack rests at ~4.19 V) or below --vmin (2.0 V);
  - unless `relay supply-on-pack on` has been run (scripts/bench_flags.py;
    the relay's guard then refuses relay 2 on) and relay 2 reads OFF
    (exit 3). The cable's 5 V would start the charger, which would push
    current back into a supply that can't sink it;
  - a second run while one holds the bench's lock;
  - a supply that isn't connected and writable, or whose output isn't
    read as off (exit 3);
  - --board while the daemon runs (macOS's raw HID is exclusive);
  - an --out that exists, or is the logger's file.

Stops when:
  - the output reads off by itself (the lease ended, a protection tripped,
    a panel key: every end of a lease turns it off) -- never turned back
    on;
  - a ridenctl write fails, a status is refused (2) or the token is (4),
    three status reads in a row fail, show the link down or don't say
    whether the output is on;
  - relay 2 reads ON, or can't be read twice in a row (another bench
    process holding it): then relay 2 is switched off first, then the
    supply;
  - with --stop-below-ma: the supply's current under it, the output on, for
    --stop-samples samples in a row, and every logger row written in that
    time under it too (at least --stop-samples fresh rows): the keyboard
    has died. Then --after's V:HOLD runs once (does it come back?);
  - Ctrl-C or SIGTERM (exit 130), or any error in the script itself,
    including a CSV write.
On any stop OFF goes out first, before anything is logged, and is retried
within 30 s until ridenctl acknowledges it (exit 0, which it gives only
once the server confirms) AND a connected read shows the output false.
--leave-on keeps the output on only after a plan (and its --after) that
ran to its end with no signal.

--board reads HC_CONN and HC_BATTCFG each sample (the estimate in mV, the
5C median, the level, lights_cut, warned, reserve) in a worker thread with
a 2 s deadline, so a wedged HID call can't hold the run; pause the daemon
first (`launchctl bootout gui/$UID/com.jdlien.ak820pro.agent`). `present`
is the keyboard (0C45:8009, exact) in ioreg's USB plane, never an HID
enumeration of the machine, empty when ioreg fails. A 5 s sample: a reboot
loop faster than that needs the Mac's USB log (`log stream --predicate
'subsystem == "com.apple.iokit"'`) or the analyser.

The CSV: time, step, v_set, sup_v, sup_i_ma, sup_mode, sup_output,
sup_protect, log_vbus_mv, log_vcell_mv, log_ma, log_mah, log_age_s,
log_rows, present, relay2, est_mv, c5, level_pm, lights_cut, warned,
reserve, note.

Exit: 0 the plan ran to its end (or the keyboard died and --after ran);
2 a refusal (here or by ridenctl); 3 the supply (link, output off by
itself, relay 2, OFF unconfirmed); 4 ridenctl's token; 130 a signal; 1
anything else. Tested against a stand-in for ridenctl
(scripts/riden_step_test.py); reviewed by Astra
(plans/review-codex-riden-step-2026-12-03.md).
"""
import argparse
import csv
import decimal
import fcntl
import json
import math
import os
import re
import signal
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import bench_flags  # noqa: E402

V_CEILING_MV = 4250       # never above, whatever --vmax says
I_CEILING_MA = 500
LOGGER_CSV = os.path.join(ROOT, "history/power-bench-2026-10-15/power.csv")
LOGGER_FRESH_S = 3.0      # the logger writes once a second
LOGGER_FUTURE_S = 2.0     # a row's epoch no further ahead than this
RELAY = [sys.executable, os.path.join(HERE, "usb_relay.py")]
AGENT = "com.jdlien.ak820pro.agent"
HC_CONN, HC_BATTCFG = 0x02, 0x0B
SET_VALUE, HEALTH_CHANNEL = 0x07, 0x13
OFF_DEADLINE_S = 30.0
ON_CONFIRM_S = 5.0
CMD_TIMEOUT_S = 30.0
HID_DEADLINE_S = 2.0

stop_requested = False


class Interrupted(Exception):
    pass


class Refused(Exception):
    def __init__(self, msg, code=2):
        super().__init__(msg)
        self.code = code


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


def say(msg, err=False):
    """Best effort: a closed or full pipe must not stop the run's shutdown."""
    try:
        print(msg, file=sys.stderr if err else sys.stdout, flush=True)
    except Exception:
        pass


# --- the plan ---------------------------------------------------------------

def seconds(s):
    m = re.fullmatch(r"(\d{1,6}(?:\.\d{1,3})?)([smh]?)", s.strip())
    if not m:
        raise ValueError(f"not a duration: {s!r}")
    v = float(m.group(1)) * {"": 1, "s": 1, "m": 60, "h": 3600}[m.group(2)]
    if not (math.isfinite(v) and v > 0):
        raise ValueError(f"a hold must be above 0: {s!r}")
    return v


def thousandths(s, what):
    """A decimal string in whole thousandths (mV from V, mA from A), exactly."""
    try:
        d = decimal.Decimal(s.strip())
    except decimal.InvalidOperation:
        raise ValueError(f"{what} {s!r}: not a number")
    if not d.is_finite():
        raise ValueError(f"{what} {s!r}: not a number")
    t = d * 1000
    if t != t.to_integral_value():
        raise ValueError(f"{what} {s}: whole thousandths only")
    return int(t)


def parse_steps(text):
    out = []
    for part in text.split(","):
        v, hold = part.split(":")
        out.append((thousandths(v, "voltage"), seconds(hold)))
    return out


def parse_sweep(text):
    a, b, step, hold = text.split(":")
    a, b = thousandths(a, "voltage"), thousandths(b, "voltage")
    step, h = abs(thousandths(step, "step")), seconds(hold)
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

    def run(self, *args, timeout=CMD_TIMEOUT_S):
        timeout = max(0.5, min(CMD_TIMEOUT_S, timeout))
        try:
            r = subprocess.run(self.base + list(args), capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return 124, "", f"ridenctl {args[0]}: no answer in {timeout:.0f} s"
        except OSError as e:
            return 127, "", f"ridenctl: {e}"
        return r.returncode, r.stdout, r.stderr

    def status(self, timeout=CMD_TIMEOUT_S):
        """(the parsed status or None, ridenctl's exit code, an error or "")."""
        rc, out, err = self.run("status", "--json", timeout=timeout)
        if rc != 0:
            return None, rc, f"status exit {rc}: {(err or out).strip()}"
        try:
            st = json.loads(out)
        except ValueError as e:
            return None, 1, f"status: not JSON ({e})"
        if not isinstance(st, dict):
            return None, 1, "status: not an object"
        return st, 0, ""

    def write(self, *args, timeout=CMD_TIMEOUT_S):
        rc, out, err = self.run(*args, timeout=timeout)
        return rc, (err or out).strip()


def number(x):
    if isinstance(x, bool):
        return None
    try:
        v = float(x)
    except (TypeError, ValueError):
        return None
    return v if math.isfinite(v) else None


def live(st):
    """The status's facts. connected, writable and output only as explicit
    booleans (else None); a malformed reply gives Nones, never an error."""
    def d(x):
        return x if isinstance(x, dict) else {}

    def b(x):
        return x if isinstance(x, bool) else None
    s = d(d(st).get("state"))
    lv = d(s.get("live"))
    return {"connected": b(d(s.get("link")).get("connected")), "writable": b(s.get("writable")),
            "output": b(lv.get("output")), "vSet": number(lv.get("vSet")), "iSet": number(lv.get("iSet")),
            "vOut": number(lv.get("vOut")), "iOut": number(lv.get("iOut")),
            "mode": str(lv.get("mode", "")), "protect": str(lv.get("protect", ""))}


# --- the logger, the relay and the board ------------------------------------

LOG_COLS = ["time", "epoch", "qt_ms", "vbus_mv", "vshunt_uv", "current_ma", "charge_mah", "temp_c",
            "vcell_mv", "soc_pct", "crate_pct_h"]


class Logger:
    """The power logger's CSV, read from where the last read stopped: every
    complete (newline-ended) row since, so a row between two samples is
    never skipped."""

    def __init__(self, path):
        self.path = path
        try:
            self.pos = os.path.getsize(path)
        except OSError:
            self.pos = 0
        self.last = {}

    def new_rows(self):
        try:
            with open(self.path, "rb") as f:
                f.seek(0, os.SEEK_END)
                size = f.tell()
                if size < self.pos:          # a new file: start over
                    self.pos = 0
                f.seek(self.pos)
                data = f.read(size - self.pos)
        except OSError:
            return []
        end = data.rfind(b"\n")
        if end < 0:
            return []
        self.pos += end + 1
        rows = []
        for line in data[:end].decode(errors="replace").split("\n"):
            vals = line.strip().split(",")
            if len(vals) == len(LOG_COLS) and not line.startswith("time,"):
                rows.append(dict(zip(LOG_COLS, vals)))
        if rows:
            self.last = rows[-1]
        return rows


def relay2():
    """True (ON), False (off), or None (unreadable)."""
    try:
        r = subprocess.run(RELAY + ["status"], capture_output=True, text=True, timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return None
    if r.returncode != 0:
        return None
    if re.search(r"\brelay 2 ON\b", r.stdout):
        return True
    if re.search(r"\brelay 2 off\b", r.stdout):
        return False
    return None


def relay2_off():
    try:
        r = subprocess.run(RELAY + ["off", "2"], capture_output=True, text=True, timeout=10)
        return r.returncode == 0
    except (subprocess.TimeoutExpired, OSError):
        return False


def board_present():
    """The keyboard (0C45:8009) in ioreg's USB plane: True, False, or None if ioreg fails."""
    try:
        r = subprocess.run(["ioreg", "-p", "IOUSB", "-l", "-w0"], capture_output=True, text=True, timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return None
    if r.returncode != 0:
        return None
    for dev in r.stdout.split("+-o ")[1:]:
        if re.search(r'"idVendor" = 3141$', dev, re.M) and re.search(r'"idProduct" = 32777$', dev, re.M):
            return True
    return False


class Board:
    """The keyboard over raw HID, opened by its VID/PID (ak820health's
    path). Each read runs in a worker thread with a deadline: a wedged HID
    call is missing telemetry, never a hold on the run."""

    def __init__(self):
        sys.path.insert(0, os.path.join(ROOT, "hostagent"))
        self.h = None
        self.worker = None

    def _open(self):
        try:
            from ak820health import open_device
            self.h = open_device(tries=2, delay=0.1)
        except BaseException:          # SystemExit from open_device, or anything hid raises
            self.h = None
        return self.h is not None

    def _xfer(self, cmd, args=()):
        if self.h is None and not self._open():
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
            self._close()
        return None

    def _read(self, out):
        r = self._xfer(HC_CONN)
        if r is not None and r[31] >= 3:               # BATTERY_PROTO_VERSION 3 and up: the v3 layout
            out["c5"] = "" if r[21] == 0xFF else r[21]
            out["est_mv"] = "" if r[21] == 0xFF else r[26] | (r[27] << 8)
            lvl = r[24] | (r[25] << 8)
            out["level_pm"] = "" if lvl == 0xFFFF else lvl
        c = self._xfer(HC_BATTCFG, [0])
        if c is not None:
            out["lights_cut"], out["warned"], out["reserve"] = c[8], c[9], c[12]

    def read(self):
        if self.worker is not None and self.worker.is_alive():
            return {"note": "hid still wedged"}
        out = {}
        self.worker = threading.Thread(target=self._read, args=(out,), daemon=True)
        self.worker.start()
        self.worker.join(HID_DEADLINE_S)
        if self.worker.is_alive():
            return {"note": f"hid read past {HID_DEADLINE_S:.0f} s"}
        return dict(out)

    def _close(self):
        try:
            if self.h is not None:
                self.h.close()
        except Exception:
            pass
        self.h = None

    def close(self):
        if self.worker is None or not self.worker.is_alive():
            t = threading.Thread(target=self._close, daemon=True)
            t.start()
            t.join(HID_DEADLINE_S)


def agent_running():
    if sys.platform != "darwin":
        return False
    try:
        r = subprocess.run(["launchctl", "print", f"gui/{os.getuid()}/{AGENT}"], capture_output=True, text=True,
                           timeout=10)
    except (subprocess.TimeoutExpired, OSError):
        return True                      # can't tell: assume it holds raw HID
    return r.returncode == 0 and re.search(r"^\s*state = running", r.stdout, re.M) is not None


def take_lock():
    """One run at a time on this bench: held from before the preflight
    through the shutdown (released when the process ends)."""
    p = os.path.join(os.path.dirname(bench_flags.flag_path()), "riden-step.lock")
    os.makedirs(os.path.dirname(p), exist_ok=True)
    fd = os.open(p, os.O_RDWR | os.O_CREAT, 0o644)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        os.close(fd)
        raise Refused("another riden_step.py run holds the bench's lock")
    return fd


# --- the run ----------------------------------------------------------------

class Stop(Exception):
    def __init__(self, why, rc):
        super().__init__(why)
        self.why, self.rc = why, rc


class Run:
    FIELDS = ["time", "step", "v_set", "sup_v", "sup_i_ma", "sup_mode", "sup_output", "sup_protect",
              "log_vbus_mv", "log_vcell_mv", "log_ma", "log_mah", "log_age_s", "log_rows", "present", "relay2",
              "est_mv", "c5", "level_pm", "lights_cut", "warned", "reserve", "note"]

    def __init__(self, a, sup, writer, f, board, logger):
        self.a, self.sup, self.w, self.f, self.board, self.logger = a, sup, writer, f, board, logger
        self.live = False          # set BEFORE `on` goes out: the output may be on from then
        self.turned_on = False
        self.set_mv = None
        self.lost = 0
        self.relay_blind = 0
        self.sup_low = 0           # samples in a row with the supply's current low and the output on
        self.log_low = 0           # logger rows in a row under the threshold
        self.pending = []          # rows held until after OFF
        self.relay_on_seen = False

    def log(self, row, strict=True):
        """The CSV row, then the console. A CSV failure while energized raises
        (the run stops and turns off); after OFF it's best effort."""
        try:
            self.w.writerow(row)
            self.f.flush()
        except Exception as e:
            if strict:
                raise
            say(f"riden_step: the CSV write failed: {e}", err=True)
        parts = [row.get("time", ""), f"step {row.get('step')}", f"set {row.get('v_set')}",
                 f"sup {row.get('sup_v')} V {row.get('sup_i_ma')} mA",
                 f"logger {row.get('log_vcell_mv')} mV {row.get('log_ma')} mA"]
        if self.board is not None:
            parts.append(f"est {row.get('est_mv')} cut {row.get('lights_cut')} res {row.get('reserve')}")
        if row.get("note"):
            parts.append(f"[{row['note']}]")
        say("  " + "  ".join(str(p) for p in parts))

    def row(self, step, mv, note=""):
        return {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "step": step,
                "v_set": "" if mv is None else f"{mv / 1000:.3f}", "note": note}

    def sample(self, step, mv, note=""):
        """One sample, raising Stop the moment the supply's read says to: the
        row then waits in `pending` until OFF has gone out."""
        row = self.row(step, mv, note)
        st, code, err = self.sup.status()
        facts = live(st) if st is not None else None
        if code in (2, 4):
            self.pending.append(dict(row, note=(note + " " + err).strip()))
            raise Stop("token" if code == 4 else "status refused", code)
        usable = facts is not None and facts["connected"] is True and facts["output"] is not None
        if usable:
            self.lost = 0
            row.update(sup_v=facts["vOut"], sup_i_ma=None if facts["iOut"] is None else round(facts["iOut"] * 1000, 3),
                       sup_mode=facts["mode"], sup_output=facts["output"], sup_protect=facts["protect"])
            if facts["output"] is False and self.turned_on:
                self.pending.append(row)
                raise Stop("output off", 3)
        else:
            self.lost += 1
            row["note"] = (note + " " + (err or "the link is down or the output unknown")).strip()
            if self.lost >= 3:
                self.pending.append(row)
                raise Stop("supply lost", 3)
        r2 = relay2()
        row["relay2"] = "" if r2 is None else int(r2)
        if r2 is True:
            self.relay_on_seen = True
            self.pending.append(row)
            raise Stop("relay 2 on", 3)
        self.relay_blind = self.relay_blind + 1 if r2 is None else 0
        if self.relay_blind >= 2:
            self.pending.append(row)
            raise Stop("relay 2 unreadable", 3)
        rows = self.logger.new_rows()
        lg = self.logger.last
        ep = number(lg.get("epoch"))
        age = None if ep is None else time.time() - ep
        row.update(log_vbus_mv=lg.get("vbus_mv"), log_vcell_mv=lg.get("vcell_mv"), log_ma=lg.get("current_ma"),
                   log_mah=lg.get("charge_mah"), log_age_s=None if age is None else round(age, 1),
                   log_rows=len(rows))
        if not self.a.no_presence:
            p = board_present()
            row["present"] = "" if p is None else int(p)
        if self.board is not None:
            row.update(self.board.read())
        died = False
        if self.a.stop_below_ma is not None and step.isdigit():
            died = self.judge_death(facts if usable else None, rows, age)
        self.log(row)
        if died:
            raise Stop("died", 0)

    def judge_death(self, facts, rows, age):
        """The supply's current low with the output on, for --stop-samples
        samples in a row, and every logger row in that time low, at least
        --stop-samples of them, the newest fresh. Missing, stale or
        future-dated evidence restarts the count; so does any high row."""
        thr = self.a.stop_below_ma
        si = None if facts is None or facts["output"] is not True else facts["iOut"]
        cur = [number(r.get("current_ma")) for r in rows]
        eps = [number(r.get("epoch")) for r in rows]
        fresh = (age is not None and -LOGGER_FUTURE_S <= age <= LOGGER_FRESH_S and bool(rows)
                 and None not in cur and None not in eps and eps == sorted(eps))
        if si is None or not fresh or abs(si * 1000) >= thr or any(abs(c) >= thr for c in cur):
            self.sup_low = self.log_low = 0
            return False
        self.sup_low += 1
        self.log_low += len(rows)
        return self.sup_low >= self.a.stop_samples and self.log_low >= self.a.stop_samples

    def write(self, *args):
        """A write that must succeed, or Stop."""
        code, msg = self.sup.write(*args)
        if code != 0:
            raise Stop(f"{args[0]} failed (exit {code}): {msg}", 4 if code == 4 else 2 if code == 2 else 3)

    def confirm_on(self):
        """A connected read showing the output on at our settings, within
        ON_CONFIRM_S (a status read can lag the write)."""
        end = time.monotonic() + ON_CONFIRM_S
        while True:
            checkpoint()
            st, code, err = self.sup.status(timeout=end - time.monotonic())
            if code in (2, 4):
                raise Stop("token" if code == 4 else "status refused", code)
            f = live(st) if st is not None else None
            if f and f["connected"] is True and f["output"] is True:
                if (f["vSet"] is None or abs(f["vSet"] * 1000 - self.set_mv) > 1
                        or f["iSet"] is None or abs(f["iSet"] * 1000 - self.a.imax_ma) > 1):
                    raise Stop(f"on at other settings ({f['vSet']} V, {f['iSet']} A): another client?", 3)
                return
            checkpoint()
            left = end - time.monotonic()
            if left <= 0:
                raise Stop("on not confirmed", 3)
            wait(min(0.5, left))

    def steps(self, plan, label):
        for i, (mv, hold) in enumerate(plan):
            step = f"{label}{i}"
            checkpoint()
            self.write("set", f"{mv / 1000:.3f}", f"{self.a.imax_ma / 1000:.3f}")
            self.set_mv = mv
            checkpoint()
            if not self.turned_on:
                self.live = True                     # before `on`: its reply can be lost
                self.write("on")
                self.confirm_on()
                self.turned_on = True
            end = time.monotonic() + hold
            note = "step"
            while True:
                checkpoint()
                self.sample(step, mv, note)
                note = ""
                checkpoint()
                left = end - time.monotonic()
                if left <= 0:
                    break
                wait(min(self.a.every, left))
        checkpoint()
        return "done"

    def shut_off(self):
        """OFF until ridenctl acknowledges it (exit 0: confirmed by the
        server) and a connected read shows the output false, within
        --off-deadline. Returns (confirmed, the last facts, a note)."""
        end = time.monotonic() + self.a.off_deadline
        notes, facts = [], None
        while True:
            try:
                code, msg = self.sup.write("off", timeout=end - time.monotonic())
                if code != 0:
                    notes.append(f"off exit {code}: {msg}")
                st, scode, err = self.sup.status(timeout=end - time.monotonic())
                facts = live(st) if st is not None else None
                if code == 0 and facts and facts["connected"] is True and facts["output"] is False:
                    return True, facts, "; ".join(notes)
                if code == 0:
                    notes.append(err or f"read: connected {facts and facts['connected']}, output "
                                        f"{facts and facts['output']}")
            except Exception as e:          # whatever happens, keep trying until the deadline
                notes.append(f"error: {e!r}")
            left = end - time.monotonic()
            if left <= 0:
                return False, facts, "; ".join(notes[-3:])
            time.sleep(min(2.0, left))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--steps", help="V:HOLD[,V:HOLD...]")
    g.add_argument("--sweep", help="FROM:TO:STEP:HOLD")
    ap.add_argument("--imax", default="0.3", help="current limit, A, in whole mA (0.3; at most 0.5)")
    ap.add_argument("--vmax", default="4.25", help="highest voltage allowed (at most 4.25)")
    ap.add_argument("--vmin", default="2.0", help="lowest voltage allowed (2.0)")
    ap.add_argument("--every", type=float, default=5.0, help="seconds between samples (5)")
    ap.add_argument("--stop-below-ma", type=float, help="the keyboard has died under this current")
    ap.add_argument("--stop-samples", type=int, default=3, help="samples (and logger rows) in a row (3)")
    ap.add_argument("--after", help="V:HOLD to run once after a --stop-below-ma stop")
    ap.add_argument("--board", action="store_true", help="read the keyboard over raw HID (pause the daemon first)")
    ap.add_argument("--leave-on", action="store_true", help="leave the output on after a plan that ran to its end")
    ap.add_argument("--out", help="CSV path, new (default: ./riden-step-<time>.csv)")
    ap.add_argument("--logger", default=LOGGER_CSV, help="the power logger's CSV")
    ap.add_argument("--ridenctl", default=os.path.expanduser("~/.local/bin/ridenctl"))
    ap.add_argument("--host", help="ridenctl --host (ridenboard's simulator, say)")
    ap.add_argument("--no-presence", action="store_true", help=argparse.SUPPRESS)                    # tests
    ap.add_argument("--off-deadline", type=float, default=OFF_DEADLINE_S, help=argparse.SUPPRESS)   # tests
    a = ap.parse_args(argv)

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    def refuse(msg, code=2):
        say(f"riden_step: {msg}", err=True)
        return code

    try:
        plan = parse_steps(a.steps) if a.steps else parse_sweep(a.sweep)
        after = parse_steps(a.after) if a.after else []
        vmax, vmin = thousandths(a.vmax, "--vmax"), thousandths(a.vmin, "--vmin")
        a.imax_ma = thousandths(a.imax, "--imax")
    except ValueError as e:
        return refuse(str(e))
    if vmax > V_CEILING_MV:
        return refuse(f"--vmax {a.vmax} is above the {V_CEILING_MV / 1000} V ceiling")
    for mv, _ in plan + after:
        if not vmin <= mv <= vmax:
            return refuse(f"{mv / 1000} V is outside {vmin / 1000}-{vmax / 1000} V")
    if not 0 < a.imax_ma <= I_CEILING_MA:
        return refuse(f"--imax {a.imax}: above 0 and at most {I_CEILING_MA / 1000} A")
    if not (math.isfinite(a.every) and 0 < a.every <= 60):
        return refuse(f"--every {a.every}: above 0 and at most 60 s")
    if a.stop_below_ma is not None and not (math.isfinite(a.stop_below_ma) and a.stop_below_ma > 0):
        return refuse(f"--stop-below-ma {a.stop_below_ma}: a number above 0")
    if a.stop_samples < 1:
        return refuse("--stop-samples: at least 1")
    if a.after and a.stop_below_ma is None:
        return refuse("--after runs only after a --stop-below-ma stop")
    if not (math.isfinite(a.off_deadline) and 0 < a.off_deadline <= 120):
        return refuse("--off-deadline: above 0 and at most 120 s")
    out = a.out or f"riden-step-{time.strftime('%Y%m%d-%H%M%S')}.csv"
    if os.path.exists(out):
        return refuse(f"{out} exists: the output must be a new file")
    if os.path.realpath(out) == os.path.realpath(a.logger):
        return refuse("--out is the logger's own file")

    try:
        lock = take_lock()  # noqa: F841 -- held until the process ends
    except Refused as e:
        return refuse(str(e), e.code)
    if stop_requested:
        return 130
    s = bench_flags.supply_on_pack()
    if s is not True:
        return refuse("supply-on-pack isn't set" + (" (its flag can't be read)" if s is None else "") +
                      ": run `venv/bin/python scripts/usb_relay.py supply-on-pack on` (relay 2 off and held off) "
                      "before the pack comes out")
    r2 = relay2()
    if r2 is not False:
        return refuse("relay 2 must read off: " + ("it is ON" if r2 else "its state can't be read"), 3)
    if a.board and agent_running():
        return refuse(f"the daemon is running and holds raw HID: `launchctl bootout gui/$UID/{AGENT}` first")
    if stop_requested:
        return 130

    sup = Supply(a.ridenctl, a.host)
    st, code, err = sup.status()
    if st is None:
        return refuse(err, code if code in (2, 4) else 3)
    facts = live(st)
    if facts["connected"] is not True or facts["writable"] is not True:
        return refuse(f"the supply isn't ready (connected {facts['connected']}, writable {facts['writable']}); "
                      "check it's on and ridenboard has its link", 3)
    if facts["output"] is not False:
        return refuse(f"the supply's output reads {facts['output']}, not off: turn it off and check what's on "
                      "the terminals first", 3)
    if stop_requested:
        return 130

    board = Board() if a.board else None
    logger = Logger(a.logger)
    say(f"riden_step: {len(plan)} step(s), {sum(h for _, h in plan) / 60:.1f} min; logging to {out}")
    with open(out, "x", newline="") as f:
        w = csv.DictWriter(f, fieldnames=Run.FIELDS)
        w.writeheader()
        run = Run(a, sup, w, f, board, logger)
        outcome, rc = None, 1
        try:
            try:
                outcome, rc = run.steps(plan, ""), 0
            except Stop as e:
                if e.why != "died" or not after:
                    raise
                say("riden_step: the keyboard died; --after")
                run.steps(after, "after")
                outcome, rc = "died, after done", 0
        except Stop as e:
            outcome, rc = e.why, e.rc if e.why != "died" else 1
        except Interrupted:
            outcome, rc = "signal", 130
        except BaseException as e:
            outcome, rc = f"error: {e!r}", 1
        finally:
            complete = outcome in ("done", "died, after done") and not stop_requested
            if not complete and outcome in ("done", "died, after done"):
                outcome, rc = "signal", 130
            if run.relay_on_seen:
                ok = relay2_off()            # the back-feed first: OFF at the supply doesn't stop it
                run.pending.append(run.row("end", None, f"relay 2 off {'confirmed' if ok else 'FAILED'}"))
                if not ok:
                    rc = 3
            if run.live and not (a.leave_on and complete):
                confirmed, facts, note = run.shut_off()
                end = run.row("end", None, ("off confirmed" if confirmed else "OFF NOT CONFIRMED") +
                              (f" ({note})" if note else ""))
                if facts:
                    end.update(sup_v=facts["vOut"], sup_output=facts["output"], sup_protect=facts["protect"])
                run.pending.append(end)
                if not confirmed:
                    say("riden_step: WARNING the output's OFF was not confirmed: `ridenctl off`, and look at the "
                        "supply", err=True)
                    rc = 3
            for r in run.pending:
                run.log(r, strict=False)
            if board is not None:
                board.close()
    say(f"riden_step: {outcome}; exit {rc}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
