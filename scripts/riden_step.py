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
  - unless `relay supply-on-pack on` has been run (scripts/bench_flags.py,
    one flag for the machine; the relay's guard then refuses relay 2 on)
    and relay 2 reads OFF (exit 3; read ON with the flag set, it is
    switched off first). The cable's 5 V would start the charger, which
    would push current back into a supply that can't sink it;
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
  - relay 2 reads ON, or can't be read twice in a row: relay 2 is then
    switched off and read back (retried for 15 s) before the supply, and a
    failure says to pull the keyboard's USB cable;
  - with --stop-below-ma: the supply's current under it with the output
    on, for --stop-samples samples in a row, while every logger row in that
    time is under it too, at least --stop-samples of them, each later than
    the last, the newest fresh: the keyboard has died. Then --after's
    V:HOLD runs once (does it come back?);
  - Ctrl-C or SIGTERM (exit 130), or any error in the script itself,
    including a CSV write.
On any stop OFF goes out before anything is logged, and once ridenctl has
acknowledged it (exit 0: the server's confirmation; never sent twice) a
connected read must show the output false, all within 30 s. --leave-on
keeps the output on only after a plan (and its --after) that ran to its
end, with the files closed and no signal. The console is a queue a thread
drains, so a pipe nobody reads can't hold an OFF.

--board reads HC_CONN and HC_BATTCFG each sample (the estimate in mV, the
5C median, the level, lights_cut, warned, reserve) in a worker thread with
a 2 s deadline (a native crash in hid would still end the process, and
the lease with it); pause the daemon first (`launchctl bootout
gui/$UID/com.jdlien.ak820pro.agent`). `present` is the keyboard
(0C45:8009, exact) in ioreg's USB plane, never an HID enumeration of the
machine, empty when ioreg fails. A 5 s sample: a reboot loop faster than
that needs the Mac's USB log (`log stream --predicate 'subsystem ==
"com.apple.iokit"'`) or the analyser.

The CSV: time, step, v_set, sup_v, sup_i_ma, sup_mode, sup_output,
sup_protect, log_vbus_mv, log_vcell_mv, log_ma, log_mah, log_age_s,
log_rows, present, relay2, est_mv, c5, level_pm, lights_cut, warned,
reserve, note.

Exit: 0 the plan ran to its end (or the keyboard died and --after ran);
2 a refusal (here or by ridenctl); 3 the supply or relay 2 (link, output
off by itself, relay 2, an OFF unconfirmed); 4 ridenctl's token; 130 a
signal; 1 anything else. Tested against a stand-in for ridenctl and a fake
relay (scripts/riden_step_test.py); reviewed by Astra
(plans/review-codex-riden-step-2026-12-03.md).
"""
import argparse
import csv
import fcntl
import json
import math
import os
import queue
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
MAX_STEPS = 1000
LOGGER_CSV = os.path.join(ROOT, "history/power-bench-2026-10-15/power.csv")
LOGGER_FRESH_S = 3.0      # the logger writes once a second
LOGGER_FUTURE_S = 2.0     # a row's epoch no further ahead than this
RELAY = [sys.executable, os.path.join(HERE, "usb_relay.py")]
AGENT = "com.jdlien.ak820pro.agent"
HC_CONN, HC_BATTCFG = 0x02, 0x0B
SET_VALUE, HEALTH_CHANNEL = 0x07, 0x13
OFF_DEADLINE_S = 30.0
ON_CONFIRM_S = 5.0
RELAY_OFF_S = 15.0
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


class Console:
    """The console through a bounded queue a daemon thread drains: a full
    or stalled pipe drops lines instead of holding the run."""

    def __init__(self):
        self.q = queue.Queue(maxsize=500)
        self.dropped = 0
        threading.Thread(target=self._drain, daemon=True).start()

    def _drain(self):
        while True:
            msg, err = self.q.get()
            try:
                print(msg, file=sys.stderr if err else sys.stdout, flush=True)
            except Exception:
                pass
            self.q.task_done()

    def say(self, msg, err=False):
        try:
            self.q.put_nowait((msg, err))
        except queue.Full:
            self.dropped += 1

    def flush(self, within=2.0):
        end = time.monotonic() + within
        while self.q.unfinished_tasks and time.monotonic() < end:
            time.sleep(0.02)


console = None


def say(msg, err=False):
    if console is not None:
        console.say(msg, err)
    else:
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
    if not v > 0:
        raise ValueError(f"a hold must be above 0: {s!r}")
    return v


def thousandths(s, what):
    """A plain decimal (up to three digits, then up to three places) in whole
    thousandths: mV from V, mA from A. Exact, from the text itself."""
    m = re.fullmatch(r"(\d{1,3})(?:\.(\d{1,3}))?", s.strip())
    if not m:
        raise ValueError(f"{what} {s!r}: a plain number with at most three decimals")
    return int(m.group(1)) * 1000 + int((m.group(2) or "").ljust(3, "0"))


def parse_steps(text):
    out = []
    for part in text.split(","):
        v, hold = part.split(":")
        out.append((thousandths(v, "voltage"), seconds(hold)))
    if len(out) > MAX_STEPS:
        raise ValueError(f"more than {MAX_STEPS} steps")
    return out


def parse_sweep(text):
    a, b, step, hold = text.split(":")
    a, b = thousandths(a, "voltage"), thousandths(b, "voltage")
    step, h = thousandths(step, "step"), seconds(hold)
    if step == 0:
        raise ValueError("a sweep's step must be above 0")
    if abs(b - a) % step:
        raise ValueError(f"the step {step} mV doesn't divide {a}-{b} mV")
    if abs(b - a) // step + 1 > MAX_STEPS:
        raise ValueError(f"more than {MAX_STEPS} steps")
    sign = -1 if b < a else 1
    return [(a + sign * i * step, h) for i in range(abs(b - a) // step + 1)]


# --- the supply, through ridenctl -------------------------------------------

class Supply:
    def __init__(self, exe, host=None):
        self.base = [exe] + (["--host", host] if host else [])

    def run(self, *args, timeout=CMD_TIMEOUT_S):
        timeout = min(CMD_TIMEOUT_S, timeout)
        if timeout < 0.2:
            return 124, "", f"ridenctl {args[0]}: no time left"
        try:
            r = subprocess.run(self.base + list(args), capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return 124, "", f"ridenctl {args[0]}: no answer in {timeout:.1f} s"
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
    never skipped; an unfinished line waits for the next read."""

    def __init__(self, path):
        self.path = path
        try:
            self.pos = os.path.getsize(path)
        except OSError:
            self.pos = 0
        self.last = {}

    def new_rows(self):
        """(the complete rows since the last read, how many complete lines were malformed)."""
        try:
            with open(self.path, "rb") as f:
                f.seek(0, os.SEEK_END)
                size = f.tell()
                if size < self.pos:          # a new file: start over
                    self.pos = 0
                f.seek(self.pos)
                data = f.read(size - self.pos)
        except OSError:
            return [], 0
        end = data.rfind(b"\n")
        if end < 0:
            return [], 0
        self.pos += end + 1
        rows, bad = [], 0
        for line in data[:end].decode(errors="replace").split("\n"):
            if not line.strip() or line.startswith("time,"):
                continue
            vals = line.strip().split(",")
            if len(vals) == len(LOG_COLS):
                rows.append(dict(zip(LOG_COLS, vals)))
            else:
                bad += 1
        if rows:
            self.last = rows[-1]
        return rows, bad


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


def relay2_force_off(within=RELAY_OFF_S):
    """Relay 2 off, read back by usb_relay.py, retried until `within` s:
    True once it reads off. Never interrupted: it stops a back-feed."""
    end = time.monotonic() + within
    while True:
        try:
            r = subprocess.run(RELAY + ["off", "2"], capture_output=True, text=True,
                               timeout=max(1.0, min(10.0, end - time.monotonic())))
            if r.returncode == 0:
                return True
        except (subprocess.TimeoutExpired, OSError):
            pass
        if time.monotonic() >= end:
            return False
        time.sleep(1.0)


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
        """True once closed within the deadline."""
        if self.worker is not None and self.worker.is_alive():
            return False
        t = threading.Thread(target=self._close, daemon=True)
        t.start()
        t.join(HID_DEADLINE_S)
        return not t.is_alive()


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
    """One run at a time on this machine: held from before the preflight
    through the shutdown (released when the process ends)."""
    p = bench_flags.lock_path()
    os.makedirs(os.path.dirname(p), exist_ok=True)
    fd = os.open(p, os.O_RDWR | os.O_CREAT, 0o666)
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
        self.relay_suspect = False # relay 2 seen ON, or lost from view: switch it off before the supply
        self.sup_low = 0           # samples in a row with the supply's current low and the output on
        self.log_low = 0           # logger rows in a row under the threshold
        self.last_ep = None        # the newest logger epoch accepted, across reads
        self.pending = []          # rows held until after OFF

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

    def stop(self, row, why, rc):
        self.pending.append(row)
        raise Stop(why, rc)

    def sample(self, step, mv, note=""):
        """One sample. A stop raises at once, its row held in `pending` until
        the power actions have gone out; the death rule is judged on fresh
        evidence before any optional reads (ioreg, HID)."""
        row = self.row(step, mv, note)
        st, code, err = self.sup.status()
        checkpoint()
        facts = live(st) if st is not None else None
        if code in (2, 4):
            self.stop(dict(row, note=(note + " " + err).strip()), "token" if code == 4 else "status refused", code)
        usable = facts is not None and facts["connected"] is True and facts["output"] is not None
        if usable:
            self.lost = 0
            row.update(sup_v=facts["vOut"], sup_i_ma=None if facts["iOut"] is None else round(facts["iOut"] * 1000, 3),
                       sup_mode=facts["mode"], sup_output=facts["output"], sup_protect=facts["protect"])
            if facts["output"] is False and self.turned_on:
                self.stop(row, "output off", 3)
        else:
            self.lost += 1
            row["note"] = (note + " " + (err or "the link is down or the output unknown")).strip()
            if self.lost >= 3:
                self.stop(row, "supply lost", 3)
        r2 = relay2()
        checkpoint()
        row["relay2"] = "" if r2 is None else int(r2)
        if r2 is True:
            self.relay_suspect = True
            self.stop(row, "relay 2 on", 3)
        self.relay_blind = self.relay_blind + 1 if r2 is None else 0
        if self.relay_blind >= 2:
            self.relay_suspect = True
            self.stop(row, "relay 2 unreadable", 3)
        rows, bad = self.logger.new_rows()
        lg = self.logger.last
        ep = number(lg.get("epoch"))
        row.update(log_vbus_mv=lg.get("vbus_mv"), log_vcell_mv=lg.get("vcell_mv"), log_ma=lg.get("current_ma"),
                   log_mah=lg.get("charge_mah"), log_age_s=None if ep is None else round(time.time() - ep, 1),
                   log_rows=len(rows))
        if self.a.stop_below_ma is not None and step.isdigit():
            if self.judge_death(facts if usable else None, rows, bad):
                self.stop(row, "died", 0)
        if not self.a.no_presence:
            p = board_present()
            row["present"] = "" if p is None else int(p)
        if self.board is not None:
            row.update(self.board.read())
        checkpoint()
        self.log(row)

    def judge_death(self, facts, rows, bad, now=None):
        """The supply's current low with the output on, for --stop-samples
        samples in a row, while every logger row in that time is low, at
        least --stop-samples of them, each later than the last accepted, the
        newest fresh. A sample with no new row keeps the streak while the
        last row is fresh. A high reading on either meter, a malformed,
        replayed, out-of-order or future-dated row, or stale evidence
        restarts the count."""
        thr = self.a.stop_below_ma
        now = time.time() if now is None else now
        broken = bad > 0
        new = []
        for r in rows:
            ep, c = number(r.get("epoch")), number(r.get("current_ma"))
            if ep is None or c is None or (self.last_ep is not None and ep <= self.last_ep):
                broken = True
                continue
            self.last_ep = ep
            new.append(c)
        si = None if facts is None or facts["output"] is not True else facts["iOut"]
        age = None if self.last_ep is None else now - self.last_ep
        if (broken or si is None or abs(si * 1000) >= thr or any(abs(c) >= thr for c in new)
                or age is None or not -LOGGER_FUTURE_S <= age <= LOGGER_FRESH_S):
            self.sup_low = self.log_low = 0
            return False
        self.sup_low += 1
        self.log_low += len(new)
        return self.sup_low >= self.a.stop_samples and self.log_low >= self.a.stop_samples

    def write(self, *args):
        """A write that must succeed, or Stop; a signal during it wins."""
        code, msg = self.sup.write(*args)
        checkpoint()
        if code != 0:
            raise Stop(f"{args[0]} failed (exit {code}): {msg}", 4 if code == 4 else 2 if code == 2 else 3)

    def confirm_on(self):
        """A connected read showing the output on at exactly our settings,
        within ON_CONFIRM_S (a status read can lag the write)."""
        end = time.monotonic() + ON_CONFIRM_S
        while True:
            checkpoint()
            st, code, err = self.sup.status(timeout=end - time.monotonic())
            checkpoint()
            if code in (2, 4):
                raise Stop("token" if code == 4 else "status refused", code)
            f = live(st) if st is not None else None
            if f and f["connected"] is True and f["output"] is True:
                if (f["vSet"] is None or round(f["vSet"] * 1000) != self.set_mv
                        or f["iSet"] is None or round(f["iSet"] * 1000) != self.a.imax_ma):
                    raise Stop(f"on at other settings ({f['vSet']} V, {f['iSet']} A): another client?", 3)
                return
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
                left = end - time.monotonic()
                if left <= 0:
                    break
                wait(min(self.a.every, left))
        checkpoint()
        return "done"

    def shut_off(self):
        """OFF until ridenctl acknowledges it (exit 0: the server's
        confirmation), then reads until a connected one shows the output
        false, within --off-deadline. OFF is never sent after an
        acknowledgement (OFF ends any lease, a new one included). Returns
        (confirmed, the last facts, a note)."""
        end = time.monotonic() + self.a.off_deadline
        notes, facts, acked = [], None, False
        while True:
            left = end - time.monotonic()
            if left < 0.2:
                return False, facts, "; ".join(notes[-3:])
            try:
                if not acked:
                    code, msg = self.sup.write("off", timeout=min(10.0, left))
                    if code == 0:
                        acked = True
                    else:
                        notes.append(f"off exit {code}: {msg}")
                if acked:
                    st, scode, err = self.sup.status(timeout=min(10.0, end - time.monotonic()))
                    facts = live(st) if st is not None else None
                    if facts and facts["connected"] is True and facts["output"] is False:
                        return True, facts, "; ".join(notes)
                    notes.append(err or f"read: connected {facts and facts['connected']}, output "
                                        f"{facts and facts['output']}")
            except Exception as e:          # whatever happens, keep trying until the deadline
                notes.append(f"error: {e!r}")
            time.sleep(max(0.0, min(1.0, end - time.monotonic() - 0.2)))


def main(argv=None):
    global console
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
        if stop_requested:
            return 130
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
    if os.path.realpath(out) == os.path.realpath(a.logger):
        return refuse("--out is the logger's own file")
    if os.path.exists(out):
        return refuse(f"{out} exists: the output must be a new file")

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
    if stop_requested:
        return 130
    if r2 is True:                            # armed, yet ON: the back-feed is happening now
        ok = relay2_force_off()
        say("riden_step: relay 2 read ON with supply-on-pack set: " +
            ("switched off and read back" if ok else "NOT switched off -- pull the keyboard's USB cable"), err=True)
        return 3
    if r2 is None:
        return refuse("relay 2's state can't be read (another bench process holding the relay?)", 3)
    if a.board and agent_running():
        return refuse(f"the daemon is running and holds raw HID: `launchctl bootout gui/$UID/{AGENT}` first")
    if stop_requested:
        return 130

    sup = Supply(a.ridenctl, a.host)
    st, code, err = sup.status()
    if stop_requested:
        return 130
    if st is None:
        return refuse(err, code if code in (2, 4) else 3)
    facts = live(st)
    if facts["connected"] is not True or facts["writable"] is not True:
        return refuse(f"the supply isn't ready (connected {facts['connected']}, writable {facts['writable']}); "
                      "check it's on and ridenboard has its link", 3)
    if facts["output"] is not False:
        return refuse(f"the supply's output reads {facts['output']}, not off: turn it off and check what's on "
                      "the terminals first", 3)

    console = Console()
    board = Board() if a.board else None
    logger = Logger(a.logger)
    f = open(out, "x", newline="")
    run = Run(a, sup, csv.DictWriter(f, fieldnames=Run.FIELDS), f, board, logger)
    outcome, rc = None, 1
    try:
        run.w.writeheader()
        say(f"riden_step: {len(plan)} step(s), {sum(h for _, h in plan) / 60:.1f} min; logging to {out}")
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

    # The power actions, in order, each guarded: relay 2 first (OFF at the
    # supply doesn't stop a back-feed), then the supply.
    complete = outcome in ("done", "died, after done") and not stop_requested
    if not complete and outcome in ("done", "died, after done"):
        outcome, rc = "signal", 130
    if run.relay_suspect:
        ok = relay2_force_off()
        run.pending.append(run.row("end", None, "relay 2 off " + ("confirmed" if ok else "FAILED")))
        if not ok:
            say("riden_step: WARNING relay 2 could not be switched off: pull the keyboard's USB cable now",
                err=True)
            rc = 3
    leave_on = run.live and a.leave_on and complete

    def supply_off():
        nonlocal rc
        confirmed, facts, note = run.shut_off()
        end = run.row("end", None, ("off confirmed" if confirmed else "OFF NOT CONFIRMED") +
                      (f" ({note})" if note else ""))
        if facts:
            end.update(sup_v=facts["vOut"], sup_output=facts["output"], sup_protect=facts["protect"])
        run.pending.append(end)
        if not confirmed:
            say("riden_step: WARNING the output's OFF was not confirmed: `ridenctl off`, and look at the supply",
                err=True)
            rc = 3

    if run.live and not leave_on:
        supply_off()
    for r in run.pending:
        run.log(r, strict=False)
    run.pending = []
    closed = True
    if board is not None:
        closed = board.close() and closed
    try:
        f.close()
    except Exception as e:
        closed = False
        say(f"riden_step: closing the CSV failed: {e}", err=True)
    if leave_on and (stop_requested or not closed):   # the hand-off needs a clean close and no signal
        outcome, rc = ("signal", 130) if stop_requested else ("close failed", 1)
        supply_off()
        for r in run.pending:
            say(f"  {r.get('time')}  step end  [{r.get('note')}]")
    say(f"riden_step: {outcome}; exit {rc}")
    if console.dropped:
        say(f"riden_step: {console.dropped} console lines dropped (the pipe was full)", err=True)
    console.flush()
    return rc


if __name__ == "__main__":
    sys.exit(main())
