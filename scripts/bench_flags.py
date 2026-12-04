"""Bench state flags shared by the bench scripts, with no hardware imports.

SUPPLY_ON_PACK: the bench supply (the Riden) stands in for the keyboard's
pack. While it is set, relay 2 (the cable's 5 V) must stay off: the charger
would push ~560 mA back into a supply that can't sink current, output on or
off. usb_relay.py's switch() and sleep_baseline.py's held-handle write
refuse relay 2 on while it is set, and riden_step.py refuses to run unless
it is. Set it with `relay supply-on-pack on` (which switches relay 2 off and
reads it back first) before the pack comes out; clear it with `relay
supply-on-pack off` only once the pack is back in the harness.

One place for the whole machine, whoever runs the script and whatever HOME
says: BENCH_DIR (also the stepper's run lock). A flag that can't be read
counts as set for the relay's guard (fail closed) and as not set for
riden_step.py's requirement (refuse). The tests copy this file with
BENCH_DIR pointed at their own directory.
"""
import os
import stat
import sys
import time

BENCH_DIR = "/Users/Shared/ak820pro-bench" if sys.platform == "darwin" else "/var/tmp/ak820pro-bench"


def flag_path():
    return os.path.join(BENCH_DIR, "supply-on-pack")


def lock_path():
    return os.path.join(BENCH_DIR, "riden-step.lock")


def supply_on_pack():
    """True (set), False (absent), or None (it can't be read, or isn't a plain file)."""
    try:
        st = os.stat(flag_path())
    except FileNotFoundError:
        return False
    except OSError:
        return None
    return True if stat.S_ISREG(st.st_mode) else None


def set_supply_on_pack(on):
    p = flag_path()
    if on:
        os.makedirs(BENCH_DIR, exist_ok=True)
        with open(p, "w") as f:
            f.write(f"set {time.strftime('%Y-%m-%d %H:%M:%S')} by uid {os.getuid()}: "
                    "the bench supply stands in for the pack\n")
    else:
        try:
            os.remove(p)
        except FileNotFoundError:
            pass


def relay2_on_refused(n, on):
    """The reason to refuse switching relay n (0: all) on, or None."""
    if not on or n not in (0, 2):
        return None
    s = supply_on_pack()
    if s is True:
        return ("refused: the bench supply stands in for the pack, and relay 2 would push the charger's "
                "current into it. `relay supply-on-pack off` only once the pack is back in the harness")
    if s is None:
        return f"refused: can't tell whether supply-on-pack is set ({flag_path()} unreadable)"
    return None
