#!/usr/bin/env python3
"""Task 022 - SEEK-INTRA-R (L-150) and SEEK-SAFE-R2: exact-seek correctness of the product policy on controlled SYNTHETIC material.

CRITERIA (registered BEFORE the official run; not changed after seeing results). Statuses: PASS / FAIL / BLOCKED / NOT RUN.
  A frame is identified by the 16-bit pixel strip (not by a timestamp). `wrong` = the delivered frame number differs from the expected one.
  SEEK-INTRA-R
    I1  g_intra_refresh (12 s): the historic targeted list (20 frame numbers around the recovery points) with the product policy: 0 wrong, 0 refusals;
        a sequential read of 80 frames after an exact seek: 0 wrong.
    I2  g_intra_refresh (12 s): 4 seeds x 60 random exact seeks (`mf-play seek-bench --prove --first-at-or-after`): wrong == 0.
    I3  g_intra_refresh (45 s): targets within the 30 s bound: 0 wrong; targets beyond it: outcome ExactUnavailable and NO frame (got == -1) - a refusal,
        never a wrong frame and never a false success.
    I4  negative control: the SAME targeted list with the forced old behaviour (MF_SEEK_PREROLL_MS=2500) must show wrong > 0 (the check can fail).
  SEEK-SAFE-R2 (no regression of the other classes; product policy, `--prove`)
    S1  g_idr_closed 12 s and 45 s: 4 seeds x 60: wrong == 0.            S2  g_open_gop 12 s and 45 s: wrong == 0.
    S3  g_frag 12 s and 45 s (fragmented MP4, nothing proven): 4 x 60 pseudo-random exact seeks, wrong == 0. (Media Foundation reports no duration for this
        container, so `seek-bench` cannot pick targets; the same 4 x 60 targets are given explicitly to `seek-list`. Found in the development run.)
    S4  negative control: g_open_gop with the preroll forced to 0 (MF_SEEK_PREROLL_MS=0) must show wrong > 0 (the check can fail).
  A scenario that executed no seek (no output, process failed, zero seeks) is FAIL/BLOCKED, never PASS.

Usage: python3 -I -X utf8 scripts/task022-seek-regression.py --bin DIR --synth12 DIR --synth45 DIR --out FILE.json
"""
import argparse
import json
import os
import subprocess
import sys
import time

TARGETS = "60,61,119,120,121,150,179,180,181,182,200,239,240,241,242,243,299,300,301,302"
BEYOND = "1000,1100,1349"
WITHIN = "300,600,899"


def run(exe, args, env_extra=None, timeout=420):
    env = dict(os.environ)
    env.pop("MF_SEEK_PREROLL_MS", None)
    env.update(env_extra or {})
    t0 = time.time()
    p = subprocess.run([exe] + args, capture_output=True, text=True, env=env, timeout=timeout)
    try:
        j = json.loads(p.stdout)
    except Exception:
        j = None
    return p.returncode, j, p.stderr[-300:], round(time.time() - t0, 1)


def bench(exe, f, seed, env=None):
    rc, j, err, dt = run(exe, ["seek-bench", f, "--n", "60", "--seed", str(seed), "--fps", "30", "--prove", "--first-at-or-after"], env)
    if rc != 0 or not j:
        return {"seed": seed, "error": f"rc={rc} {err}", "seeks": 0, "wrong": None}
    return {"seed": seed, "seeks": j["seeks"], "wrong": j["wrong_frame_count"], "proof": j.get("access_proof"), "p50_ms": j["latency_to_converted_frame_ms"].get("p50")}


def bench4(exe, f, env=None):
    rows = [bench(exe, f, s, env) for s in (1, 2, 3, 4)]
    ok = all(r["wrong"] == 0 and r["seeks"] == 60 for r in rows)
    wrong = sum(r["wrong"] or 0 for r in rows)
    return rows, ok, wrong


def list_targets(frames_total, seed):
    """60 pseudo-random target frame numbers in [60, frames_total - 60] (xorshift, deterministic)."""
    x = (seed * 2654435761 + 12345) & 0xFFFFFFFFFFFFFFFF
    out = []
    for _ in range(60):
        x ^= (x << 13) & 0xFFFFFFFFFFFFFFFF
        x ^= x >> 7
        x ^= (x << 17) & 0xFFFFFFFFFFFFFFFF
        out.append(60 + x % (frames_total - 120))
    return out


def list4(exe, f, frames_total):
    rows = []
    for s in (1, 2, 3, 4):
        tg = list_targets(frames_total, s)
        rc, j, err, dt = run(exe, ["seek-list", f, "--prove", "--frames", ",".join(str(t) for t in tg)])
        if not j or len(j["exact_seeks"]) != 60:
            rows.append({"seed": s, "seeks": len((j or {}).get("exact_seeks", [])), "wrong": None, "error": err})
        else:
            rows.append({"seed": s, "seeks": 60, "wrong": j["wrong_exact"]})
    ok = all(r["wrong"] == 0 and r["seeks"] == 60 for r in rows)
    return rows, ok, sum(r["wrong"] or 0 for r in rows)


def status(ok):
    return "PASS" if ok else "FAIL"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--synth12", required=True)
    ap.add_argument("--synth45", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    if os.path.exists(a.out):
        raise SystemExit("refusing to overwrite " + a.out)
    exe = os.path.join(a.bin, "mf-play.exe")
    res = {}
    f12 = lambda n: os.path.join(a.synth12, n + ".mp4")
    f45 = lambda n: os.path.join(a.synth45, n + ".mp4")

    # I1
    rc, j, err, _ = run(exe, ["seek-list", f12("g_intra_refresh"), "--prove", "--frames", TARGETS, "--sequence", "170,80"])
    ok = bool(j) and j["wrong_exact"] == 0 and j["wrong_sequence"] == 0 and len(j["exact_seeks"]) == 20 and len(j["sequence_ids"]) == 80 and all(r["outcome"] != "ExactUnavailable" for r in j["exact_seeks"])
    res["I1"] = {"status": status(ok), "wrong_exact": j and j["wrong_exact"], "wrong_sequence": j and j["wrong_sequence"], "err": None if j else err}
    # I2
    rows, ok, wrong = bench4(exe, f12("g_intra_refresh"))
    res["I2"] = {"status": status(ok), "wrong": wrong, "rows": rows}
    # I3
    rc, jw, err, _ = run(exe, ["seek-list", f45("g_intra_refresh"), "--prove", "--frames", WITHIN])
    rc2, jb, err2, _ = run(exe, ["seek-list", f45("g_intra_refresh"), "--prove", "--frames", BEYOND])
    okw = bool(jw) and jw["wrong_exact"] == 0 and len(jw["exact_seeks"]) == 3
    okb = bool(jb) and len(jb["exact_seeks"]) == 3 and all(r["outcome"] == "ExactUnavailable" and r["got"] == -1 for r in jb["exact_seeks"])
    res["I3"] = {"status": status(okw and okb), "within_wrong": jw and jw["wrong_exact"], "beyond": jb and [(r["target_frame"], r["got"], r["outcome"]) for r in jb["exact_seeks"]], "err": None if (jw and jb) else (err + err2)}
    # I4
    rc, jn, err, _ = run(exe, ["seek-list", f12("g_intra_refresh"), "--frames", TARGETS], {"MF_SEEK_PREROLL_MS": "2500"})
    res["I4"] = {"status": status(bool(jn) and jn["wrong_exact"] > 0), "wrong_exact_forced_old_behaviour": jn and jn["wrong_exact"], "err": None if jn else err}
    # S1..S3
    for key, name in (("S1", "g_idr_closed"), ("S2", "g_open_gop"), ("S3", "g_frag")):
        if name == "g_frag":
            r12, ok12, w12 = list4(exe, f12(name), 360)
            r45, ok45, w45 = list4(exe, f45(name), 1350)
        else:
            r12, ok12, w12 = bench4(exe, f12(name))
            r45, ok45, w45 = bench4(exe, f45(name))
        res[key] = {"status": status(ok12 and ok45), "file": name, "wrong_12s": w12, "wrong_45s": w45, "rows12": r12, "rows45": r45}
    # S4
    rows, ok, wrong = bench4(exe, f12("g_open_gop"), {"MF_SEEK_PREROLL_MS": "0"})
    res["S4"] = {"status": status(not ok and wrong > 0), "wrong_with_preroll_forced_to_0": wrong}
    overall = all(v["status"] == "PASS" for v in res.values())
    out = {"task": "task022", "scenario": "SEEK-INTRA-R + SEEK-SAFE-R2", "bin": a.bin, "results": res, "overall": status(overall)}
    with open(a.out, "x", encoding="utf8") as fh:
        json.dump(out, fh, indent=1)
    for k, v in res.items():
        print(k, v["status"], {x: y for x, y in v.items() if x not in ("rows", "rows12", "rows45", "status")})
    print("OVERALL", out["overall"])
    return 0 if overall else 1


if __name__ == "__main__":
    sys.exit(main())
