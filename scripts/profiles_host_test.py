"""ak820profiles.py's block conversion between P5a/P5b's four slots and P5d's eight,
offline (no device): convert(), normalized(), decode_block(); since 10-28 the live
record's face: its decode, the backup's and the restore's pass-through, and the
retry without it onto an older firmware, against a fake board; since 10-30
Icon only, and its retry as Percent.

    venv-win/Scripts/python.exe scripts/profiles_host_test.py < /dev/null"""
import contextlib
import io
import json
import os
import sys
import tempfile
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "hostagent"))
import ak820profiles as ap

fails = 0
def check(c, what):
    global fails
    if not c:
        fails += 1
        print("FAIL", what)

def rec(h, name=b""):
    body = bytearray(25)
    body[0] = ap.PF_LIGHTING | ap.PF_LCD | (ap.PF_NAME if name else 0)
    body[1] = 1; body[2] = 3; body[3] = h; body[4] = 255; body[5] = 200; body[6] = 128; body[7] = 50
    body[13:13 + len(name)] = name
    return bytes([1]) + bytes(body) + bytes([ap.crc8(body)])

r0, r3 = rec(11), rec(22, b"Work")
check(ap.rec_ok(r0) and ap.rec_ok(r3), "records")
v1 = bytes([ap.MAGIC_V1, 3]) + r0 + bytes(27) * 2 + r3
check(len(v1) == 110 and ap.block_slots(v1) == 4, "v1 size")
g8, g4 = ap.Geometry(8, ap.MAGIC_V2), ap.Geometry(4, ap.MAGIC_V1)
check(g8.size == 218 and g8.pages == 9 and g4.size == 110 and g4.pages == 5, "geometry")
v2 = ap.convert(v1, g8)
check(len(v2) == 218 and v2[0] == ap.MAGIC_V2 and v2[1] == 3 and v2[2:2 + 4 * 27] == v1[2:], "4 into 8")
check(v2[2 + 4 * 27:] == bytes(4 * 27), "the four new slots empty")
check(ap.convert(v1, g4) == v1, "4 onto 4 unchanged")
check(ap.convert(v2, g4) == v1, "8 onto 4, slots 5-8 empty")
v2b = bytearray(v2); v2b[2 + 6 * 27:2 + 7 * 27] = rec(77)
try:
    ap.convert(bytes(v2b), g4)
    check(False, "8 onto 4 with slot 7 saved refused")
except SystemExit as e:
    check("slots 5-8" in str(e), "the refusal names the slots")
d = ap.decode_block(bytes(v2b))
check(d["formatted"] and len(d["slots"]) == 8 and d["active"] == 4 and d["slots"][6]["name"] == "Profile 7"
      and d["slots"][3]["name"] == "Work" and d["slots"][1] is None, "decode eight")
check(ap.decode_block(bytes([0, 0xFF]) + bytes(216)) == {"formatted": False}, "unformatted")
check(ap.decode_block(bytes([ap.MAGIC_V1]) + bytes(217)) == {"formatted": False}, "a v1 magic on eight slots")
n = bytearray(v2b); n[1] = 5
check(ap.normalized(bytes(n))[1] == 0xFF and ap.normalized(bytes(v2b))[1] == 3, "normalized")
n[1] = 6
check(ap.normalized(bytes(n))[1] == 6, "normalized keeps slot 7")

# 10-27: the active byte a side's (magic 0xA3): bits 0-3 Windows', 4-7 the Mac's.
g3 = ap.Geometry(8, ap.MAGIC_V3)
check(ap.SLOTS_OF[ap.MAGIC_V3] == 8 and ap.FORMAT_OF[ap.MAGIC_V3] == 3, "v3's slots and format")
v3 = ap.convert(bytes(v2b), g3)   # one active slot (4th) into both sides'
check(v3[0] == ap.MAGIC_V3 and v3[1] == 0x33 and v3[2:] == bytes(v2b)[2:], "v2 into v3: both sides the old slot")
check(ap.convert(v1, g3)[1] == 0x33 and len(ap.convert(v1, g3)) == 218, "v1 into v3")
none2 = bytearray(v2b); none2[1] = 0xFF
check(ap.convert(bytes(none2), g3)[1] == 0xFF, "none into none, none")
check(ap.convert(v3, g3) == v3, "v3 onto v3 unchanged")
p = bytearray(v3); p[1] = 0x6F   # Windows none, the Mac slot 7
check(ap.convert(bytes(p), g8)[1] == 6 and ap.convert(bytes(p), g8)[0] == ap.MAGIC_V2, "v3 into v2: the Mac's, Windows' none")
p[1] = 0x63
check(ap.convert(bytes(p), g8)[1] == 3, "v3 into v2: Windows' first")
p[1] = 0xFF
check(ap.convert(bytes(p), g8)[1] == 0xFF, "v3 into v2: none")
p[1] = 0x03                       # slots 1-4 hold 0 and 3 only
p[2 + 6 * 27] = 0                 # slot 7 empty again: 8 onto 4 allowed
c4 = ap.convert(bytes(p), g4)
check(c4[0] == ap.MAGIC_V1 and c4[1] == 3, "v3 onto four slots")
# normalized, each side's: slots 0, 3 and 6 saved in v2b (the board's commit, profiles_test.c's cases).
for a, want in ((0xF1, 0xFF), (0x1A, 0xFF), (0x03, 0x03), (0x6E, 0x6F), (0x9C, 0xFF), (0x36, 0x36)):
    q = bytearray(v3); q[1] = a
    check(ap.normalized(bytes(q))[1] == want, f"normalized v3 {a:#04x} -> {want:#04x}")
q = bytearray(v3); q[1] = 0x63
d3 = ap.decode_block(bytes(q))
check(d3["active"] == {"windows": 4, "mac": 7}, "decode v3's pair")
q[1] = 0xF3
check(ap.decode_block(bytes(q))["active"] == {"windows": 4, "mac": None}, "decode v3, the Mac none")
txt = ap.describe({"switch": "mac", "decoded": {"block": d3}})
check("the switch on the Mac" in txt and " W  slot 4" in txt and "  M slot 7" in txt, "describe's marks")
check(" *  slot 4" in ap.describe({"decoded": {"block": d}}), "describe, one slot")

# 10-27, later: magic 0xA4, seven profiles and the last record (the other side's settings as left).
g4v = ap.Geometry(8, ap.MAGIC_V4)
check(g4v.size == 218 and ap.USER_OF[ap.MAGIC_V4] == 7 and ap.FORMAT_OF[ap.MAGIC_V4] == 4, "v4's geometry")
v4 = ap.convert(v3, g4v)   # slots 1, 4 and 7 saved, slot 8 empty: only the magic changes
check(v4[0] == ap.MAGIC_V4 and v4[1:] == v3[1:], "v3 into v4: the records as they were")
check(ap.convert(bytes(v2b), g4v)[1] == 0x33 and ap.convert(bytes(v2b), g4v)[2:] == bytes(v2b)[2:], "v2 into v4")
# A profile in slot 8 moves to the first empty of 1-7, the active byte following it.
e = bytearray(v3); e[2 + 7 * 27:2 + 8 * 27] = rec(88, b"Eighth"); e[1] = 0x37   # the Mac on slot 8, Windows on 4
m = ap.convert(bytes(e), g4v)
check(m[2 + 1 * 27:2 + 2 * 27] == rec(88, b"Eighth") and m[2 + 7 * 27] == 0 and m[1] == 0x31,
      "slot 8's profile into slot 2, the Mac's nibble with it")
full = bytearray(e)
for s in range(8):
    full[2 + s * 27:2 + (s + 1) * 27] = rec(s + 1)
try:
    ap.convert(bytes(full), g4v)
    check(False, "eight profiles onto seven refused")
except SystemExit as x:
    check("seven" in str(x), "the refusal says seven")
# The last record: kept onto 0xA4, dropped off it.
def last_rec(side, h):
    body = bytearray(25)
    body[0] = 0x3F
    body[1] = 1; body[2] = 1; body[3] = h; body[4] = 64; body[5] = 191; body[6] = 102
    body[7] = 60; body[8] = 5; body[9] = 5; body[10] = 0; body[11] = 1
    return bytes([ap.PS_LAST | side]) + bytes(body) + bytes([ap.crc8(body)])
w = bytearray(v4); w[2 + 7 * 27:2 + 8 * 27] = last_rec(1, 36); w[1] = 0x03
check(ap.convert(bytes(w), g4v) == bytes(w), "v4 onto v4 unchanged, the last record kept")
d3 = ap.convert(bytes(w), g8)
check(d3[0] == ap.MAGIC_V2 and d3[1] == 3 and d3[2 + 7 * 27:] == bytes(27), "v4 into v2: the last record dropped")
check(ap.convert(bytes(w), ap.Geometry(8, ap.MAGIC_V3))[2 + 7 * 27] == 0, "v4 into v3: dropped too")
for a, want in ((0x37, 0x3F), (0x76, 0xF6), (0x03, 0x03), (0xF7, 0xFF)):   # 7 is no profile on v4
    q = bytearray(w); q[1] = a
    check(ap.normalized(bytes(q))[1] == want, f"normalized v4 {a:#04x} -> {want:#04x}")
d4 = ap.decode_block(bytes(w))
check(len(d4["slots"]) == 7 and d4["active"] == {"windows": 4, "mac": 1} and d4["last"]["side"] == "mac" and
      d4["last"]["lighting"]["hue"] == 36 and d4["last"]["screen"] == 60, "decode v4: seven, and the last record")
q = bytearray(w); q[2 + 7 * 27 + 4] ^= 1
check(ap.decode_block(bytes(q))["last"] == "damaged", "a damaged last record")
check("the Mac's settings as left: Solid h36" in ap.describe({"decoded": {"block": d4}}), "describe's last line")

# 10-28, the Font setting: the live record's readout byte carries the menu's face in bit 2 (set Small). The
# decode shows the readout and the face apart, for the live record only; the backup and the restore pass the
# bit through; a firmware from before refuses it, and the restore sends the record once more without it.
def live_rec(bview, h=36):
    body = bytearray(25)
    body[0] = ap.PF_LIVE
    body[1] = 1; body[2] = 1; body[3] = h; body[4] = 64; body[5] = 191; body[6] = 102
    body[7] = 60; body[8] = 5; body[9] = 5; body[10] = 0; body[11] = bview; body[12] = 1
    return bytes([1]) + bytes(body) + bytes([ap.crc8(body)])

small, large = live_rec(2 | ap.BV_SMALL), live_rec(2)
check(ap.rec_ok(small) and ap.rec_ok(large), "live records")
ds, dl = ap.decode(small), ap.decode(large)
check(ds["battery"] == "hours" and ds["font"] == "small" and dl["battery"] == "hours" and dl["font"] == "large",
      "decode: the readout and the face apart")
check(ap.decode(live_rec(3 | ap.BV_SMALL))["battery"] == "both", "decode: both, in Small")
check(ap.decode(live_rec(0x0E))["battery"] == 0x0E and "font" not in ap.decode(live_rec(0x0E)),
      "decode: a garbage byte (both face bits) as it is, no face")
check(ap.decode(live_rec(0x1A))["battery"] == 0x1A and "font" not in ap.decode(live_rec(0x1A)),
      "decode: a garbage byte (bit 4) as it is, no face")
reg = live_rec(2 | ap.BV_REG)   # 10-28: the third face, Regular, in bit 3
dr = ap.decode(reg)
check(dr["battery"] == "hours" and dr["font"] == "regular", "decode: Regular's bit")
check(ap.without_face(reg) == large and ap.rec_ok(ap.without_face(reg)), "without_face: Regular's bit out too")
check("font" not in ap.decode(rec(11)) and ap.decode(last_rec(0, 36))["font"] == "large",
      "decode: the face wherever the readout is (10-28: every record's), none without it")
# 10-28: a block whose records carry the face, sent again without it onto a firmware from before.
fb = bytearray(ap.normalized(bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * 27)))
lr = bytearray(last_rec(0, 36)); lr[12] |= ap.BV_REG; lr[26] = ap.crc8(lr[1:26])
fb[2 + 7 * 27:2 + 8 * 27] = lr
check(ap.block_faces(bytes(fb)) and not ap.block_faces(ap.block_without_faces(bytes(fb))), "block_faces / without")
nb = ap.block_without_faces(bytes(fb))
check(nb[2 + 7 * 27 + 26] == ap.crc8(nb[2 + 7 * 27 + 1:2 + 7 * 27 + 26]) and nb[2 + 7 * 27 + 12] == 1 and nb[:2 + 7 * 27] == bytes(fb[:2 + 7 * 27]),
      "block_without_faces: the bits out, the crc taken again, the rest untouched")
txt = ap.describe({"decoded": {"live": ds}})
check("battery hours, font small, power Balanced" in txt, "describe's live line: " + txt)
check("font" not in ap.describe({"decoded": {"live": ap.decode(rec(11))}}), "describe: no face without one")
nf = ap.without_face(small)
check(nf == large and ap.rec_ok(nf), "without_face: the bit out, the crc taken again")


class FakeBoard:
    """HC_PROFILES' subs 0-7 on an 0xA4 block, as a firmware answers them. `old`: one from before the Font
    setting, which refuses a record whose readout byte is out of 1-3 (bit 2 set) and never reports a face;
    `pre_icon` (10-30): one with the face but from before Icon only, which refuses bit 4; `refuse`: a record it
    refuses whatever its face. `side`: sub 7's [9], the switch (1 Windows, 2 the Mac). The 10-31 audit's review:
    the commit's [7] names the live settings' side, and on the switch's other side the board flips, its sub 7
    [10] bit 0 set for `flip_polls` polls, [9] the backup's side till then, the last record rewritten by it;
    `pre_side`: a firmware from before, whose commit ignores [7] and whose [10] is 0; `latch`: the flip's
    write fails (bit 1); `stuck`: the flip never ends; `switch`: the switch's reading ([10] bit 2) where it
    differs from the side settled ([9]): a countdown already running (codex's verify)."""
    def __init__(self, live, old=False, refuse=False, pre_icon=False, side=1, pre_side=False, latch=False,
                 stuck=False, flip_polls=2, switch=None, pre_music=False):
        self.live, self.old, self.refuse, self.pre_icon, self.sent, self.reply = live, old, refuse, pre_icon, [], None
        self.pre_music = pre_music or old or pre_icon   # 12-07: every firmware before the Music setting
        self.block = bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * ap.REC)
        self.staged, self.commits = None, 0
        self.side, self.pre_side, self.latch, self.stuck = side, pre_side, latch, stuck
        self.switch = switch or side
        self.flip_polls, self.pending, self.settled = flip_polls, (flip_polls if self.switch != side else 0), side
        self.subs, self.commit_sides, self.flipped = [], [], False

    def clock_bad(self, v):
        """The clock byte (12-07): the clock in bits 0-2 and Music in 3-4 (bits 5-7 clear); a firmware from
        before takes the clock alone, 0-5."""
        return v >= 6 if self.pre_music else bool(v & 0xE0) or (v & 7) >= 6

    def bv_bad(self, v):
        if self.old:
            return not 1 <= v <= 3
        if self.pre_icon:
            return not 1 <= v & ap.BV_VIEW <= 3 or v & ~(ap.BV_VIEW | ap.BV_FACE) or v & ap.BV_FACE == ap.BV_FACE
        return False

    def write(self, b):
        q = bytearray(b[1:])
        sub = q[3]
        self.subs.append(sub)
        if sub == 0:
            q[5] = 0
            page = self.block[q[4] * ap.PAGE:(q[4] + 1) * ap.PAGE]
            q[6:6 + len(page)] = page
        elif sub == 4:
            q[4:4 + ap.REC] = self.live
            q[31] = 0
        elif sub == 1:
            self.staged = bytearray(self.block)
            q[6] = 0
        elif sub == 2:
            p = q[4]
            self.staged[p * ap.PAGE:(p + 1) * ap.PAGE] = q[6:6 + ap.PAGE][:len(self.staged) - p * ap.PAGE]
            q[6] = 0
        elif sub == 3:
            self.commits += 1
            recs = [bytes(self.staged[2 + i * ap.REC:2 + (i + 1) * ap.REC]) for i in range(8)]
            bad = self.refuse or any(r[0] != 0 and (r[26] != ap.crc8(r[1:26]) or self.bv_bad(r[12]) or
                                                    self.clock_bad(r[11])) for r in recs)   # 12-07: the crc too
            if bad:
                self.block = bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * ap.REC)
            else:
                self.block = bytes(self.staged)
                self.commit_sides.append(q[7])
                if not self.pre_side:
                    self.settled = q[7] if q[7] in (1, 2) else self.settled
                    self.pending = self.flip_polls if self.settled != self.switch else 0
            q[6] = 4 if bad else 0
        elif sub == 5:
            r = bytes(q[4:4 + ap.REC])
            self.sent.append(r)
            bad = not ap.rec_ok(r) or self.refuse or self.bv_bad(r[12]) or self.clock_bad(r[11])
            q[31] = 4 if bad else 0
            if not bad:
                self.live = r
        elif sub == 6:
            q[4] = 0
        elif sub == 7:
            if self.pending and not self.stuck:
                self.pending -= 1
                if not self.pending:   # the flip: the side left's settings into the last record
                    left, self.settled, self.flipped = self.settled, self.switch, True
                    self.block = self.block[:2 + 7 * ap.REC] + bytes([0x10 | (left - 1)]) + bytes(ap.REC - 1)
            q[4:10] = bytes([8, ap.REC, 9, ap.PAGE, ap.MAGIC_V4, self.settled])
            if not self.pre_side:
                q[10] = 0x80 | (1 if self.pending else 0) | (2 if self.latch and self.flipped else 0) | \
                    (4 if self.switch == 2 else 0)
        self.reply = bytes(q)

    def read(self, n, timeout_ms):
        r, self.reply = self.reply, None
        return r

    def close(self):
        pass


def quiet(fn, *a):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        try:
            res = fn(*a)
        except SystemExit as e:
            res = e
    return res, out.getvalue()

# The backup: the face as the board reports it, in the file's bytes and its decode.
doc, _ = quiet(ap.snapshot, FakeBoard(small))
check(doc["live"] == small.hex() and doc["decoded"]["live"]["font"] == "small", "the backup keeps the face")
# The restore onto this firmware: sent once, as kept.
b = FakeBoard(large)
(res, out) = quiet(ap.apply_live, b, small)
check(res == (0, small) and b.sent == [small] and b.live == small and "refused" not in out, "the restore passes the face")
# Onto an older firmware: refused with the bit, taken without it, said so; Large is sent once.
b = FakeBoard(large, old=True)
(res, out) = quiet(ap.apply_live, b, small)
check(res == (0, large) and b.sent == [small, large] and b.live == large and "sent again without it" in out,
      "an older firmware: once more without the face")
b = FakeBoard(large, old=True)   # 10-28: Regular's bit onto a firmware without it: the same retry
(res, out) = quiet(ap.apply_live, b, reg)
check(res == (0, large) and b.sent == [reg, large] and "sent again without it" in out, "an older firmware: Regular's bit out")
b = FakeBoard(small, old=True)
(res, out) = quiet(ap.apply_live, b, large)
check(res == (0, large) and b.sent == [large] and "refused" not in out, "an older firmware, Large: sent once")
# Refused for something else: with the bit, the one retry and then the refusal; without it, no retry.
b = FakeBoard(large, refuse=True)
(res, out) = quiet(ap.apply_live, b, small)
check(isinstance(res, SystemExit) and "refused" in str(res) and b.sent == [small, large], "a refusal after the retry")
b = FakeBoard(large, refuse=True)
(res, out) = quiet(ap.apply_live, b, large)
check(isinstance(res, SystemExit) and b.sent == [large], "no retry for a record without the face")
# The whole live restore onto an older firmware: done, and no "clamped" note for the face it can't hold.
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "p.json")
    with open(path, "w", encoding="utf-8") as f:
        json.dump({"format": 4, "block": bytes([ap.MAGIC_V4, 0xFF]).hex() + "00" * (8 * ap.REC),
                   "live": small.hex()}, f)
    for old, want in ((False, small), (True, large)):
        b = FakeBoard(live_rec(1), old=old)
        ap.open_device = lambda: b
        (res, out) = quiet(ap.cmd_restore, path, False, True)
        check(res == 0 and b.live == want and "clamped" not in out and "live settings restored" in out,
              f"cmd_restore --live-only, {'an older' if old else 'this'} firmware: {out}")

# 10-30, Icon only: bit 4 of the readout byte, bits 0-1 clear; decoded; a firmware from before it refuses
# it, and the restore sends it once more as Percent, then (one from before the Font setting) without the face.
icon_s, icon_l = live_rec(ap.BV_ICON | ap.BV_SMALL), live_rec(ap.BV_ICON)
pct_s, pct_l = live_rec(1 | ap.BV_SMALL), live_rec(1)
check(ap.decode(icon_s)["battery"] == "icon only" and ap.decode(icon_s)["font"] == "small" and
      ap.decode(icon_l)["font"] == "large", "decode: Icon only, its face")
check(ap.decode(live_rec(ap.BV_ICON | 2))["battery"] == ap.BV_ICON | 2, "decode: Icon only beside a readout is garbage")
check(ap.rec_without(icon_s, ap.BV_ICON) == pct_s and ap.rec_without(icon_s, ap.BV_ICON | ap.BV_FACE) == pct_l,
      "rec_without: Icon only as Percent, the face out too")
for kw, want_sent, want_live, said in (({}, [icon_s], icon_s, ()),
                                       ({"pre_icon": True}, [icon_s, pct_s], pct_s, ("with Percent",)),
                                       ({"old": True}, [icon_s, pct_s, pct_l], pct_l, ("with Percent", "without it"))):
    b = FakeBoard(large, **kw)
    (res, out) = quiet(ap.apply_live, b, icon_s)
    check(res == (0, want_live) and b.sent == want_sent and b.live == want_live and all(w in out for w in said),
          f"apply_live, Icon only, {kw or 'this firmware'}: {res} {out}")
b = FakeBoard(large, refuse=True)
(res, out) = quiet(ap.apply_live, b, icon_s)
check(isinstance(res, SystemExit) and b.sent == [icon_s, pct_s, pct_l], "Icon only: a refusal after both retries")

def bv_rec(bv, h=11):
    body = bytearray(25)
    body[0] = ap.PF_LIGHTING | ap.PF_LCD | ap.PF_BVIEW
    body[1] = 1; body[2] = 3; body[3] = h; body[4] = 255; body[5] = 200; body[6] = 128; body[7] = 50; body[11] = bv
    return bytes([1]) + bytes(body) + bytes([ap.crc8(body)])

ib = bytes([ap.MAGIC_V4, 0xF0]) + bv_rec(ap.BV_ICON | ap.BV_REG) + bv_rec(2, 22) + bytes(6 * ap.REC)
check(ap.block_has(ib, ap.BV_ICON) and not ap.block_has(ap.block_without(ib, ap.BV_ICON), ap.BV_ICON) and
      ap.block_without(ib, ap.BV_ICON)[2:2 + ap.REC] == bv_rec(1 | ap.BV_REG) and
      ap.block_without(ib, ap.BV_ICON)[2 + ap.REC:] == ib[2 + ap.REC:], "block_without: Icon only as Percent, the rest untouched")
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "p.json")
    with open(path, "w", encoding="utf-8") as f:
        json.dump({"format": 4, "block": ib.hex(), "live": icon_s.hex()}, f)
    for kw, commits, rec0, live in (({}, 1, bv_rec(ap.BV_ICON | ap.BV_REG), icon_s),
                                    ({"pre_icon": True}, 2, bv_rec(1 | ap.BV_REG), pct_s),
                                    ({"old": True}, 3, bv_rec(1), pct_l)):
        b = FakeBoard(live_rec(1), **kw)
        ap.open_device = lambda: b
        (res, out) = quiet(ap.cmd_restore, path, False, False)
        check(res == 0 and b.commits == commits and b.block[2:2 + ap.REC] == rec0 and
              b.block[2 + ap.REC:2 + 2 * ap.REC] == bv_rec(2, 22) and b.live == live and
              "profiles restored and read back" in out and "live settings restored" in out,
              f"cmd_restore, Icon only, {kw or 'this firmware'}: {res} {b.commits} {out}")

# Codex's review of the audit's fixes (P2) and its verify: a backup taken on one side of the Win/Mac switch,
# restored on the other. The pages first, the block unpublished; the live record applied and flushed; then the
# commit naming the live settings' side ([7]), so the owner byte is right from the magic on; the board flips to
# the switch's side, and the host polls sub 7 to its end. On the same side, with the live settings left out
# (--block-only) or no switch in the backup, [7] says nothing new; --live-only commits nothing. A firmware from
# before gets a note; a failed flip and one that never ends fail the restore.
ap.time.sleep = lambda s: None
real_monotonic = ap.time.monotonic   # ap.time is the time module itself: put back after
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "p.json")
    for swtch, board, kw, args, want7, said, fails_with in (
            ("windows", 2, {}, (False, False), [1], "the board flipped to the Mac's", None),
            ("mac", 1, {}, (False, False), [2], "the board flipped to Windows'", None),
            ("windows", 1, {}, (False, False), [1], None, None),
            (None, 2, {}, (False, False), [0], None, None),
            ("windows", 2, {}, (True, False), [0], None, None),      # --block-only: the board's own live settings
            ("windows", 2, {}, (False, True), [], None, None),       # --live-only: the board's own profiles
            ("windows", 2, {"pre_side": True}, (False, False), [1], "this firmware can't be told", None),
            ("windows", 2, {"latch": True}, (False, False), [1], None, "a write failed"),
            ("windows", 2, {"stuck": True}, (False, False), [1], None, "did not finish its flip"),
            # codex's verify: settled on Windows, the switch moved to the Mac before the restore (a countdown
            # running); a Windows backup's commit names Windows, and the flip to the Mac follows it
            ("windows", 1, {"switch": 2}, (False, False), [1], "the board flipped to the Mac's", None),
            ("windows", 1, {"switch": 2, "latch": True}, (False, False), [1], None, "a write failed")):
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"format": 4, "switch": swtch, "block": ib.hex(), "live": icon_s.hex()}, f)
        b = FakeBoard(live_rec(1), side=board, **kw)
        ap.open_device = lambda: b
        clock = [0.0]
        def mono():
            clock[0] += 0.05
            return clock[0]
        ap.time.monotonic = mono
        (res, out) = quiet(ap.cmd_restore, path, *args)
        order = [x for x in b.subs if x in (2, 3, 5, 6)]
        live_first = args[1] or args[0] or (3 in order and 5 in order and 6 in order and
                                           max(i for i, x in enumerate(order) if x == 2) < order.index(5) <
                                           order.index(6) < order.index(3))
        ok_res = (fails_with is None and res == 0) or (fails_with is not None and res != 0 and fails_with in str(res))
        check(ok_res and b.commit_sides == want7 and live_first and (said is None or said in out) and
              (said is not None or "flipped" not in out),
              f"cmd_restore, backup on {swtch}, board on {board}, {args} {kw}: [7] {b.commit_sides}, "
              f"subs {order}, {res} {out}")
    ap.time.monotonic = real_monotonic

# 12-07, the Music setting (plans/MUSIC-DISPLAY-PLAN.md): the clock byte's bits 3-4, beside the clock in 0-2.
# Decoded apart; a firmware from before refuses a record with them, the live one at its apply and the whole
# block at its commit (codex, the plan's review, P1 1), so the restore sends each once more with Elapsed,
# then, onto one from before the Font setting, without the face too.
def mrec(clock_byte, bview=2, h=36, state=1):
    body = bytearray(25)
    body[0] = ap.PF_LIVE if state == 1 else 0x3F
    body[1] = 1; body[2] = 1; body[3] = h; body[4] = 64; body[5] = 191; body[6] = 102
    body[7] = 60; body[8] = 5; body[9] = 5; body[10] = clock_byte; body[11] = bview; body[12] = 1
    return bytes([state]) + bytes(body) + bytes([ap.crc8(body)])

m_s, e_s, e_l = mrec(4 | 3 << 3, 2 | ap.BV_SMALL), mrec(4, 2 | ap.BV_SMALL), mrec(4, 2)
dm = ap.decode(m_s)
check(dm["clock"] == "24h" and dm["music"] == "off" and ap.decode(e_s)["music"] == "elapsed",
      f"decode: the clock and Music apart: {dm}")
check(ap.decode(mrec(1 | 2 << 3))["clock"] == "12h:ss" and ap.decode(mrec(1 | 2 << 3))["music"] == "music+clock",
      "decode: Music+clock beside 12h:ss")
check(ap.decode(mrec(0x20))["clock"] == 0x20 and "music" not in ap.decode(mrec(0x20)) and ap.decode(mrec(6))["clock"] == 6,
      "decode: a spare bit or a clock past 5, raw")
check(ap.rec_without(m_s, ap.CK_MUSIC, ap.PR_CLOCK) == e_s, "rec_without: Music out, the clock kept, the crc again")
check("clock 24h, music off" in ap.describe({"decoded": {"live": dm}}), "describe's live line: Music")
for kw, want_sent, said in (({}, [m_s], ()),
                            ({"pre_music": True}, [m_s, e_s], ("with Elapsed",)),
                            ({"old": True}, [m_s, e_s, e_l], ("with Elapsed", "without it"))):
    b = FakeBoard(large, **kw)
    (res, out) = quiet(ap.apply_live, b, m_s)
    check(res == (0, want_sent[-1]) and b.sent == want_sent and b.live == want_sent[-1] and all(w in out for w in said),
          f"apply_live, Music, {kw or 'this firmware'}: {res} {out}")
b = FakeBoard(large, refuse=True)
(res, out) = quiet(ap.apply_live, b, m_s)
check(isinstance(res, SystemExit) and b.sent == [m_s, e_s, e_l], "Music: a refusal after every retry")
# The block: Music in one saved slot only, or in the last record only, each enough for an older firmware to
# refuse the whole block at its commit; the live record Elapsed, so only the block's retry can save it.
slot_m = mrec(1 | 1 << 3, 1 | ap.BV_REG, 11)
last_m = mrec(2 << 3, 1, 36, ap.PS_LAST | 1)
for where in ("slot", "last"):
    blk = bytearray(bytes([ap.MAGIC_V4, 0xF0]) + bytes(8 * ap.REC))
    blk[2:2 + ap.REC] = slot_m if where == "slot" else mrec(1, 1 | ap.BV_REG, 11)
    blk[2 + 7 * ap.REC:2 + 8 * ap.REC] = last_m if where == "last" else mrec(0, 1, 36, ap.PS_LAST | 1)
    blk = bytes(blk)
    check(ap.block_refusable(blk) and ap.block_has(blk, ap.CK_MUSIC, ap.PR_CLOCK) and
          not ap.block_has(ap.block_without(blk, ap.CK_MUSIC, ap.PR_CLOCK), ap.CK_MUSIC, ap.PR_CLOCK),
          f"block_has / block_without, Music in the {where}")
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, "p.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"format": 4, "block": blk.hex(), "live": e_l.hex()}, f)
        for kw, commits in (({}, 1), ({"pre_music": True}, 2), ({"old": True}, 3)):
            b = FakeBoard(live_rec(1), **kw)
            ap.open_device = lambda: b
            (res, out) = quiet(ap.cmd_restore, path, False, False)
            got_slot, got_last = b.block[2:2 + ap.REC], b.block[2 + 7 * ap.REC:2 + 8 * ap.REC]
            music_kept = not kw
            check(res == 0 and b.commits == commits and b.block[0] == ap.MAGIC_V4 and
                  ((got_slot[11] >> 3) != 0) == (music_kept and where == "slot") and
                  ((got_last[11] >> 3) != 0) == (music_kept and where == "last") and
                  (got_slot[11] & 7) == 1 and ap.rec_ok(got_slot) and got_last[26] == ap.crc8(got_last[1:26]) and
                  ((got_slot[12] & ap.BV_REG) != 0) == (not kw.get("old")) and
                  "profiles restored and read back" in out and ("with Elapsed" in out) == bool(kw),
                  f"cmd_restore, Music in the {where}, {kw or 'this firmware'}: {res} {b.commits} {out}")

# Codex's review of the code (1): a damaged record in the backup is refused before anything is written, never
# taken for an older firmware's refusal and stamped valid by a fallback's crc. Its reproduction: a profile with
# Music set to Remaining, its hue flipped from 36 to 37 after its crc.
dmg = bytearray(mrec(4 | 1 << 3, 2, 36)); dmg[4] = 37
for where, at in (("slot 1", 0), ("the last record", 7)):
    blk = bytearray(bytes([ap.MAGIC_V4, 0xF0]) + bytes(8 * ap.REC))
    rec_ = bytearray(dmg)
    if at == 7:
        rec_[0] = ap.PS_LAST | 1
    blk[2 + at * ap.REC:2 + (at + 1) * ap.REC] = rec_
    try:
        ap.check_records(bytes(blk))
        check(False, f"check_records: a damaged {where} passed")
    except SystemExit as e:
        check("damaged" in str(e), f"check_records names it: {e}")
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, "p.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"format": 4, "block": bytes(blk).hex(), "live": e_l.hex()}, f)
        for kw in ({}, {"pre_music": True}):
            b = FakeBoard(live_rec(1), **kw)
            ap.open_device = lambda: b
            (res, out) = quiet(ap.cmd_restore, path, False, False)
            check(res == 4 and b.commits == 0 and not any(x in (1, 2, 3) for x in b.subs) and b.live == e_l and
                  "NOT restored" in out and "damaged" in out and "with Elapsed" not in out,
                  f"cmd_restore, a damaged {where}, {kw or 'this firmware'}: {res} {b.commits} {b.subs} {out}")
ok_blk = bytes([ap.MAGIC_V4, 0xF0]) + mrec(4 | 1 << 3, 2, 36) + bytes(6 * ap.REC) + mrec(0, 1, 36, ap.PS_LAST | 1)
try:
    ap.check_records(ok_blk)
    ap.check_records(bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * ap.REC))
    check(True, "")
except SystemExit as e:
    check(False, f"check_records refused a whole block: {e}")
# Codex (7): describe names Music only where the record holds the clock byte; show decodes a backup's bytes
# afresh, so an older tool's backup (no "music" in its decode) shows Elapsed as the board would.
check("music" not in ap.describe({"decoded": {"live": ap.decode(rec(11))}}), "describe: no Music without the clock byte")
old_doc = {"block": (bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * ap.REC)).hex(), "live": e_l.hex(),
           "decoded": {"block": {"formatted": True, "slots": []}, "live": {"clock": "24h"}}}
check("clock 24h, music elapsed" in ap.describe(ap.decoded_again(old_doc)) and
      "music" not in ap.describe(old_doc), "decoded_again: an older backup's records read as the board reads them")

for bad in ({"block": "a4ff", "live": e_l.hex()}, {"block": None, "live": e_l.hex()}, {"block": "zz", "live": "00"},
            {"block": (bytes([ap.MAGIC_V4, 0xFF]) + bytes(8 * ap.REC)).hex(), "live": "0100"}):
    bad = dict(bad, decoded={"live": {"clock": "24h"}})
    try:
        check(ap.decoded_again(bad)["decoded"] == bad["decoded"], f"decoded_again keeps a malformed backup's own decode: {bad}")
    except BaseException as e:   # noqa: BLE001
        check(False, f"decoded_again raised on a malformed backup: {e!r}")

print("host conversion:", "all checks passed" if not fails else f"{fails} failed")
sys.exit(1 if fails else 0)
