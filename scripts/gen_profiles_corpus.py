#!/usr/bin/env python3
"""Generate the profiles port's parity corpus, with ak820profiles.py as the oracle.

    venv/bin/python scripts/gen_profiles_corpus.py ak820-agent/tests/fixtures/profiles_corpus.json

The agent's firmware updates (plans/FIRMWARE-UPDATE-PLAN.md) port the
profiles tool's pure logic to Rust: the conversion between block geometries,
the active byte's encodings, the record checks, the normalization a commit
leaves, the fallbacks' field removal and the fits count. This runs the
Python's own functions over seeded random blocks and writes every answer,
an error included; ak820-agent/tests/profiles_parity.rs requires the Rust to
give the same. Seeded, so the file is reproducible: regenerate it, and
`git diff` shows what changed.
"""
import json, os, random, sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "hostagent"))
import ak820profiles as P  # noqa: E402

MAGICS = [P.MAGIC_V1, P.MAGIC_V2, P.MAGIC_V3, P.MAGIC_V4]
GEOMS = [(4, P.MAGIC_V1), (8, P.MAGIC_V2), (8, P.MAGIC_V3), (8, P.MAGIC_V4)]


def record(rnd, state):
    r = bytearray(rnd.randrange(256) for _ in range(P.REC))
    r[0] = state
    if rnd.random() < 0.5:
        r[P.PR_CLOCK] = rnd.choice([0, 1, 2, 3, 4, 5]) | rnd.choice([0, 0x08, 0x10, 0x18])
        r[P.PR_BVIEW] = rnd.choice([1, 2, 3, P.BV_ICON]) | rnd.choice([0, P.BV_SMALL, P.BV_REG])
    r[26] = P.crc8(r[1:26])
    if rnd.random() < 0.05:
        r[26] ^= 0x01   # damaged
    return bytes(r)


def block(rnd):
    magic = rnd.choice(MAGICS + [0x00])
    n = 4 if magic == P.MAGIC_V1 or (magic == 0 and rnd.random() < 0.3) else 8
    recs = []
    for s in range(n):
        if rnd.random() < 0.45:
            recs.append(bytes(P.REC))
        elif magic == P.MAGIC_V4 and s == P.LAST:
            recs.append(record(rnd, P.PS_LAST | rnd.randrange(2)))
        else:
            recs.append(record(rnd, 1))
    if magic in (P.MAGIC_V3, P.MAGIC_V4):
        a = rnd.choice([0, 1, 2, 3, 6, 7, 0xF]) | rnd.choice([0, 1, 2, 3, 6, 7, 0xF]) << 4
    else:
        a = rnd.choice([0, 1, 2, 3, 6, 7, 0xFF])
    return bytes([magic, a]) + b"".join(recs)


def attempt(fn):
    try:
        return {"ok": fn()}
    except SystemExit as e:
        return {"err": str(e)}


def main(out):
    rnd = random.Random(820)
    cases = []
    for _ in range(200):
        b = block(rnd)
        case = {"block": b.hex()}
        case["check"] = attempt(lambda: P.check_records(b) or True)
        case["held"] = P.held({"block": b.hex()})
        case["convert"] = [attempt(lambda g=g: P.convert(b, P.Geometry(*g)).hex()) for g in GEOMS]
        if b[0] in P.SLOTS_OF:
            case["normalized"] = P.normalized(b).hex()
        case["without"] = [P.block_without(b, bits, at).hex() for at, bits, _ in P.BLOCK_FALLBACKS]
        case["refusable"] = P.block_refusable(b)
        cases.append(case)
    actives = []
    for a in range(256):
        for src in MAGICS:
            for dst in MAGICS:
                actives.append([a, src, dst, P.active_as(a, src, dst)])
    lives = []
    for _ in range(200):
        r = record(rnd, 1)
        lives.append({"live": r.hex(), "without": [P.rec_without(r, bits, at).hex() for at, bits, _ in P.LIVE_FALLBACKS]})
    with open(out, "w") as f:
        json.dump({"blocks": cases, "active": actives, "lives": lives}, f, separators=(",", ":"))
        f.write("\n")
    print(f"{len(cases)} blocks, {len(actives)} active bytes, {len(lives)} live records -> {out}")


if __name__ == "__main__":
    main(sys.argv[1])
