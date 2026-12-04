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

--steps takes V:HOLD pairs; --sweep FROM:TO:STEP:HOLD makes them. A hold
is seconds, or with s/m/h. --every sets the sampling (5 s). --imax is the
supply's current limit at every step (0.3 A, docs/test-bench.md).

Refuses, before touching the supply:
  - any voltage above 4.25 V (an absolute ceiling, whatever --vmax says: a
    full pack rests at ~4.19 V) or below --vmin (2.0 V);
  - relay 2 ON: the cable's 5 V would start the charger, which would push
    current back into a supply that can't sink it (usb_relay.py status);
  - a supply that isn't connected and writable (ridenctl status --json).

Stops, turning the output off, when:
  - the output goes off by itself (the lease ended, a protection tripped, a
    panel key: every end of a lease turns it off) -- never turned back on;
  - a ridenctl write is refused or fails, or three status reads in a row
    fail (the supply's link lost);
  - with --stop-below-ma, both the supply's and the logger's current stay
    under it for --stop-samples samples in a row (the keyboard has died).
    Then --after's V:HOLD runs once (does it come back by itself?).
  - Ctrl-C or SIGTERM.
At the end the output goes off unless --leave-on.

--board reads HC_CONN and HC_BATTCFG each sample (the estimate in mV, the
5C median, the level, lights_cut, warned, reserve). macOS's raw HID is
exclusive to one opener, so pause the daemon first (`launchctl bootout
gui/$UID/com.jdlien.ak820pro.agent`); the script refuses while it runs.
The board's presence on USB comes from ioreg (never an HID enumeration of
the machine), so a brownout's reboots show as `present` flipping.

The CSV: time, step, v_set, sup_v, sup_i_ma, sup_mode, sup_output,
sup_protect, log_vbus_mv, log_vcell_mv, log_ma, log_mah, present, est_mv,
c5, level_pm, lights_cut, warned, reserve, note.

The supply side is tested against a stand-in for ridenctl
(scripts/riden_step_test.py); the live run is the first on hardware.
"""
import argparse
import csv
import json
import os
import re
import signal
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
V_CEILING = 4.25          # never above, whatever --vmax says
LOGGER_CSV = os.path.join(ROOT, "history/power-bench-2026-10-15/power.csv")
RELAY_STATUS = [sys.executable, os.path.join(ROOT, "scripts/usb_relay.py"), "status"]
AGENT = "com.jdlien.ak820pro.agent"
HC_CONN, HC_BATTCFG = 0x02, 0x0B
SET_VALUE, HEALTH_CHANNEL = 0x07, 0x13
BOARD_PID = 32777         # 0x8009, QMK's; ioreg prints it in decimal

stop_requested = False


def die(msg, code=1):
    print(f"riden_step: {msg}", file=sys.stderr)
    sys.exit(code)


def seconds(s):
    m = re.fullmatch(r"(\d+(?:\.\d+)?)([smh]?)", s.strip())
    if not m:
        raise ValueError(f"not a duration: {s!r}")
    return float(m.group(1)) * {"": 1, "s": 1, "m": 60, "h": 3600}[m.group(2)]


def parse_steps(text):
    out = []
    for part in text.split(","):
        v, hold = part.split(":")
        out.append((round(float(v), 3), seconds(hold)))
    return out


def parse_sweep(text):
    a, b, step, hold = text.split(":")
    a, b, step, h = float(a), float(b), abs(float(step)), seconds(hold)
    if step <= 0:
        raise ValueError("a sweep's step must be above 0")
    sign = -1 if b < a else 1
    n = int(round(abs(b - a) / step))
    return [(round(a + sign * i * step, 3), h) for i in range(n + 1)]


# --- the supply, through ridenctl -------------------------------------------

class Supply:
    def __init__(self, exe, host=None):
        self.base = [exe] + (["--host", host] if host else [])

    def run(self, *args, timeout=30):
        r = subprocess.run(self.base + list(args), capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout, r.stderr

    def status(self):
        rc, out, err = self.run("status", "--json")
        if rc != 0:
            return None, f"status exit {rc}: {err.strip() or out.strip()}"
        try:
            return json.loads(out), None
        except ValueError as e:
            return None, f"status: not JSON ({e})"

    def write(self, *args):
        rc, out, err = self.run(*args)
        return rc, (err.strip() or out.strip())


def live(st):
    """(connected, writable, output, vSet, iSet, vOut, iOut, mode, protect)."""
    s = st.get("state", {})
    lv = s.get("live") or {}
    return (bool((s.get("link") or {}).get("connected")), bool(s.get("writable")), bool(lv.get("output")),
            lv.get("vSet"), lv.get("iSet"), lv.get("vOut"), lv.get("iOut"), lv.get("mode", ""), lv.get("protect", ""))


# --- the power logger and the board -----------------------------------------

def logger_row(path):
    """The logger's newest row, read from the file's end; {} if none."""
    try:
        with open(path, "rb") as f:
            f.seek(0, os.SEEK_END)
            n = f.tell()
            f.seek(max(0, n - 4096))
            lines = f.read().decode(errors="replace").strip().splitlines()
    except OSError:
        return {}
    if not lines or lines[-1].startswith("time,"):
        return {}
    cols = ["time", "epoch", "qt_ms", "vbus_mv", "vshunt_uv", "current_ma", "charge_mah", "temp_c",
            "vcell_mv", "soc_pct", "crate_pct_h"]
    vals = lines[-1].split(",")
    return dict(zip(cols, vals)) if len(vals) == len(cols) else {}


def board_present():
    r = subprocess.run(["ioreg", "-p", "IOUSB", "-l"], capture_output=True, text=True)
    return f'"idProduct" = {BOARD_PID}' in r.stdout


class Board:
    """The keyboard over raw HID, opened by its VID/PID (ak820health's path),
    reopened after it drops off USB. Never exits on a missing reply."""

    def __init__(self):
        sys.path.insert(0, os.path.join(ROOT, "hostagent"))
        self.h = None

    def open(self):
        from ak820health import open_device
        try:
            self.h = open_device(tries=2, delay=0.1)
        except SystemExit:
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
                if rep[0] == SET_VALUE and rep[1] == HEALTH_CHANNEL and rep[2] == cmd:
                    return bytes(rep)
        except Exception:
            self.close()
        return None

    def read(self):
        r = self.xfer(HC_CONN)
        out = {}
        if r is not None and r[31] >= 3:                # BATTERY_PROTO_VERSION 3 and up: the v3 layout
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


# --- the run ----------------------------------------------------------------

def relay2_on(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        die(f"can't read the relays ({' '.join(cmd)}): {r.stderr.strip() or r.stdout.strip()}")
    return re.search(r"relay 2 ON", r.stdout) is not None


def agent_running():
    if sys.platform != "darwin":
        return False
    r = subprocess.run(["launchctl", "print", f"gui/{os.getuid()}/{AGENT}"], capture_output=True, text=True)
    return r.returncode == 0 and re.search(r"^\s*state = running", r.stdout, re.M) is not None


def on_signal(signum, frame):
    global stop_requested
    stop_requested = True


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--steps", help="V:HOLD[,V:HOLD...]")
    g.add_argument("--sweep", help="FROM:TO:STEP:HOLD")
    ap.add_argument("--imax", type=float, default=0.3, help="current limit, A (0.3)")
    ap.add_argument("--vmax", type=float, default=V_CEILING, help=f"highest voltage allowed (at most {V_CEILING})")
    ap.add_argument("--vmin", type=float, default=2.0, help="lowest voltage allowed (2.0)")
    ap.add_argument("--every", type=float, default=5.0, help="seconds between samples (5)")
    ap.add_argument("--stop-below-ma", type=float, help="stop when both currents stay under this (the board died)")
    ap.add_argument("--stop-samples", type=int, default=3, help="samples in a row under --stop-below-ma (3)")
    ap.add_argument("--after", help="V:HOLD to run once after a --stop-below-ma stop")
    ap.add_argument("--board", action="store_true", help="read the keyboard over raw HID (pause the daemon first)")
    ap.add_argument("--leave-on", action="store_true", help="leave the output on at the end")
    ap.add_argument("--out", help="CSV path (default: ./riden-step-<time>.csv)")
    ap.add_argument("--logger", default=LOGGER_CSV, help="the power logger's CSV")
    ap.add_argument("--ridenctl", default=os.path.expanduser("~/.local/bin/ridenctl"))
    ap.add_argument("--host", help="ridenctl --host (ridenboard's simulator, say)")
    ap.add_argument("--relay-status-cmd", default=None, help=argparse.SUPPRESS)   # tests
    ap.add_argument("--no-presence", action="store_true", help=argparse.SUPPRESS)  # tests
    a = ap.parse_args(argv)

    try:
        plan = parse_steps(a.steps) if a.steps else parse_sweep(a.sweep)
        after = parse_steps(a.after) if a.after else []
    except ValueError as e:
        die(str(e), 2)
    if a.vmax > V_CEILING:
        die(f"--vmax {a.vmax} is above the {V_CEILING} V ceiling", 2)
    for v, _ in plan + after:
        if not a.vmin <= v <= a.vmax:
            die(f"{v} V is outside {a.vmin}-{a.vmax} V", 2)
    if not 0 < a.imax <= 1.0:
        die(f"--imax {a.imax} A: expected above 0 and at most 1 A", 2)
    if a.after and not a.stop_below_ma:
        die("--after runs only after a --stop-below-ma stop", 2)

    relay_cmd = a.relay_status_cmd.split() if a.relay_status_cmd else RELAY_STATUS
    if relay2_on(relay_cmd):
        die("relay 2 is ON: the charger would push current into the supply. "
            "`venv/bin/python scripts/usb_relay.py off 2` first")
    if a.board and agent_running():
        die("the daemon is running and holds raw HID: "
            f"`launchctl bootout gui/$UID/{AGENT}` first (bootstrap it back after)")

    sup = Supply(a.ridenctl, a.host)
    st, err = sup.status()
    if st is None:
        die(err, 3)
    connected, writable, output, *_ = live(st)
    if not connected or not writable:
        die(f"the supply isn't ready (connected {connected}, writable {writable}); "
            "check it's on and ridenboard has its link", 3)

    out = a.out or f"riden-step-{time.strftime('%Y%m%d-%H%M%S')}.csv"
    board = Board() if a.board else None
    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)
    fields = ["time", "step", "v_set", "sup_v", "sup_i_ma", "sup_mode", "sup_output", "sup_protect",
              "log_vbus_mv", "log_vcell_mv", "log_ma", "log_mah", "present", "est_mv", "c5", "level_pm",
              "lights_cut", "warned", "reserve", "note"]
    print(f"riden_step: {len(plan)} step(s), {sum(h for _, h in plan) / 60:.1f} min; logging to {out}")

    rc = 0
    low_run = 0
    lost = [0]
    turned_on = False
    with open(out, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=fields)
        w.writeheader()

        def sample(step, v, note=""):
            st, err = sup.status()
            row = {"time": time.strftime("%Y-%m-%d %H:%M:%S"), "step": step, "v_set": v, "note": note}
            if st is None:
                row["note"] = (note + " " + err).strip()
                sup_out = None
            else:
                _, _, sup_out, _, _, vout, iout, mode, prot = live(st)
                row.update(sup_v=vout, sup_i_ma=None if iout is None else round(iout * 1000, 1), sup_mode=mode,
                           sup_output=int(sup_out), sup_protect=prot)
            lg = logger_row(a.logger)
            row.update(log_vbus_mv=lg.get("vbus_mv"), log_vcell_mv=lg.get("vcell_mv"),
                       log_ma=lg.get("current_ma"), log_mah=lg.get("charge_mah"))
            if not a.no_presence:
                row["present"] = int(board_present())
            if board is not None:
                row.update(board.read())
            w.writerow(row)
            f.flush()
            print(f"  {row['time']}  step {step}  set {v:.3f}  sup {row.get('sup_v')} V {row.get('sup_i_ma')} mA"
                  f"  logger {row.get('log_vcell_mv')} mV {row.get('log_ma')} mA"
                  + (f"  est {row.get('est_mv')} cut {row.get('lights_cut')} res {row.get('reserve')}" if board else "")
                  + (f"  [{row['note']}]" if row["note"] else ""), flush=True)
            return row, sup_out

        def run_steps(steps, label):
            nonlocal rc, low_run, turned_on
            for i, (v, hold) in enumerate(steps):
                if stop_requested:
                    return "signal"
                code, msg = sup.write("set", f"{v:.3f}", f"{a.imax:.3f}")
                if code != 0:
                    rc = code
                    sample(f"{label}{i}", v, f"set refused (exit {code}): {msg}")
                    return "refused"
                if not turned_on:
                    code, msg = sup.write("on")
                    if code != 0:
                        rc = code
                        sample(f"{label}{i}", v, f"on refused (exit {code}): {msg}")
                        return "refused"
                    turned_on = True
                end = time.monotonic() + hold
                first = True
                while True:
                    row, sup_out = sample(f"{label}{i}", v, "step" if first else "")
                    first = False
                    if sup_out is False:
                        rc = 3
                        return "output off"
                    lost[0] = lost[0] + 1 if sup_out is None else 0
                    if lost[0] >= 3:              # three status reads failed in a row
                        rc = 3
                        return "supply lost"
                    if a.stop_below_ma is not None and label == "":
                        lows = [x for x in (row.get("sup_i_ma"), row.get("log_ma")) if x not in (None, "")]
                        if lows and all(abs(float(x)) < a.stop_below_ma for x in lows):
                            low_run += 1
                            if low_run >= a.stop_samples:
                                return "died"
                        else:
                            low_run = 0
                    if stop_requested:
                        return "signal"
                    left = end - time.monotonic()
                    if left <= 0:
                        break
                    time.sleep(min(a.every, left))
            return "done"

        why = run_steps(plan, "")
        print(f"riden_step: the plan ended: {why}")
        if why == "died" and after:
            why2 = run_steps(after, "after")
            print(f"riden_step: --after ended: {why2}")
        if not a.leave_on or why in ("signal", "refused", "output off", "supply lost"):
            code, msg = sup.write("off")
            st, _ = sup.status()
            off_ok = st is not None and not live(st)[2]
            sample("end", 0.0, f"off {'confirmed' if off_ok else 'NOT CONFIRMED: ' + msg}")
            if not off_ok:
                print("riden_step: WARNING the output's OFF was not confirmed; `ridenctl off` by hand",
                      file=sys.stderr)
                rc = rc or 3
    if board is not None:
        board.close()
    return rc


if __name__ == "__main__":
    sys.exit(main())
