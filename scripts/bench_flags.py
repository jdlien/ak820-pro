"""Bench state flags shared by the bench scripts, with no hardware imports.

SUPPLY_ON_PACK: the bench supply (the Riden) stands in for the keyboard's
pack. While it is set, relay 2 (the cable's 5 V) must stay off: the charger
would push ~560 mA back into a supply that can't sink current, output on or
off. usb_relay.py refuses to switch relay 2 on while it is set, and
riden_step.py refuses to run unless it is. Set it with `relay supply-on-pack
on` (which switches relay 2 off first) before the pack comes out, and clear
it with `relay supply-on-pack off` once the pack is back in the harness.
"""
import os
import time

SUPPLY_ON_PACK = os.path.expanduser("~/.local/state/ak820pro/supply-on-pack")


def supply_on_pack(path=None):
    return os.path.exists(path or SUPPLY_ON_PACK)


def set_supply_on_pack(on, path=None):
    p = path or SUPPLY_ON_PACK
    if on:
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w") as f:
            f.write(f"set {time.strftime('%Y-%m-%d %H:%M:%S')}: the bench supply stands in for the pack\n")
    elif os.path.exists(p):
        os.remove(p)


def relay2_on_refused(n, on, path=None):
    """The reason to refuse switching relay n (0: all) on, or None."""
    if on and n in (0, 2) and supply_on_pack(path):
        return ("refused: the bench supply stands in for the pack, and relay 2 would push the charger's "
                "current into it. `relay supply-on-pack off` only once the pack is back in the harness")
    return None
