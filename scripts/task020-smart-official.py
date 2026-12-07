#!/usr/bin/env python3
"""Task 020, SMART-POC-01/02 official scenario driver (frozen before the run). For every scenario: smart render -> independent verify (criteria V1..V8) -> exact-save
comparator (mf-edittool, the current exact save) for time and size -> Media Foundation exact seeks through every join (mf-seekprobe). Numbers only; synthetic material.
Usage: task020-smart-official.py --ffmpeg-dir D --synth DIR --edittool EXE --seekprobe EXE --work W --out RESULT.json [--only name,name]"""
import argparse, json, os, subprocess, sys, time, shutil

HERE = os.path.dirname(os.path.abspath(__file__))
POC = os.path.join(HERE, "task020-smart-poc.py")
FPS = 30.0
SCENARIOS = [
    # name, source, ranges (ms), note
    ("A-bf0-two-ranges", "synth_bf0.mp4", "3500-17250,22100-33800", "no B-frames, two ranges with edge fragments on both sides"),
    ("B-bf2-two-ranges", "synth_bf2.mp4", "3500-17250,22100-33800", "B-frames (2), same ranges"),
    ("C-bf2-gop-aligned", "synth_bf2.mp4", "4000-16000", "range starts and ends on safe access points: nothing to re-encode"),
    ("D-bf2-inside-one-gop", "synth_bf2.mp4", "5100-6200", "shorter than one GOP: complete re-encode, no copy"),
    ("E-bf2-three-ranges", "synth_bf2.mp4", "1000-9300,12050-20010,31000-39990", "three ranges, last reaches the end"),
]

# SMART-REAL-01: authorised private copies R01/R03 only (numbers only; outputs are deleted by the caller after the run). Ranges are chosen BEFORE the run.
REAL_SCENARIOS = [
    ("R-R01-two-ranges", "R01.mp4", "20350-62100,150200-181000", "real recording, no B-frames, closed GOP ~2.1 s, one audio set"),
    ("R-R03-two-ranges", "R03.mp4", "8300-52900,100150-131000", "real recording, no B-frames, closed GOP 2 s, 3 audio tracks"),
]

def run(cmd, timeout=1500):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL, timeout=timeout)
    return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace"), time.time() - t0

def main():
    ap = argparse.ArgumentParser()
    for n in ("ffmpeg-dir", "synth", "edittool", "seekprobe", "work", "out"):
        ap.add_argument("--" + n, required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--set", default="synth", choices=["synth", "real"])
    a = ap.parse_args()
    for k in ("ffmpeg_dir", "synth", "edittool", "seekprobe", "work", "out"):
        setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    if os.path.exists(a.out):
        sys.exit("result file exists, never overwritten: " + a.out)
    py = sys.executable
    res = {"task": "task020", "scenario_set": "SMART-REAL-01" if a.set == "real" else "SMART-POC-01/02", "rows": []}
    only = [x for x in a.only.split(",") if x]
    for name, srcn, ranges, note in (REAL_SCENARIOS if a.set == "real" else SCENARIOS):
        if only and name not in only:
            continue
        src = os.path.join(a.synth, srcn)
        work = os.path.join(a.work, name)
        os.makedirs(work, exist_ok=True)
        out = os.path.join(work, "smart.mp4")
        row = {"scenario": name, "source": srcn, "ranges_ms": ranges, "note": note}
        rc, so, se, dt = run([py, "-X", "utf8", "-I", POC, "smart", "--ffmpeg-dir", a.ffmpeg_dir, "--src", src, "--out", out, "--ranges", ranges, "--work", os.path.join(work, "w")])
        row["smart_rc"], row["smart_total_s"] = rc, round(dt, 2)
        if rc != 0:
            row["smart_error"] = (se or so)[-400:]
            res["rows"].append(row)
            continue
        rep = json.loads(so)
        row["smart_report"] = rep
        rc, vo, ve, vdt = run([py, "-X", "utf8", "-I", POC, "verify", "--ffmpeg-dir", a.ffmpeg_dir, "--src", src, "--out", out, "--ranges", ranges, "--work", os.path.join(work, "v"), "--report", os.path.join(work, "verify.json")])
        row["verify_rc"], row["verify_s"] = rc, round(vdt, 2)
        try:
            vj = json.load(open(os.path.join(work, "verify.json"), encoding="utf-8"))
            row["verify"] = {"overall": vj["overall"], "checks": [{"id": c["id"][:40], "status": c["status"]} for c in vj["checks"]]}
        except Exception as e:
            row["verify_error"] = str(e)
        row["smart_bytes"] = os.path.getsize(out)
        # comparator: the current exact save (re-encodes everything) with the same ranges
        cmp_dir = os.path.join(work, "exact")
        os.makedirs(cmp_dir, exist_ok=True)
        rng = []
        for r in ranges.split(","):
            rng += ["--range", r]
        rc, eo, ee, edt = run([a.edittool, "exact-save", "--ffmpeg-dir", a.ffmpeg_dir, "--input", src] + rng + ["--out-dir", cmp_dir, "--name", "exact"])
        row["exact_save_rc"], row["exact_save_s"] = rc, round(edt, 2)
        outs = [os.path.join(cmp_dir, f) for f in os.listdir(cmp_dir) if os.path.isfile(os.path.join(cmp_dir, f))]
        row["exact_save_bytes"] = max((os.path.getsize(f) for f in outs), default=None)
        # joins: cumulative frames of the segments (presentation order of the output)
        fps = rep["source_params"]["fps"]
        cum, joins = 0, []
        for sgm in rep["segments"]:
            cum += sgm["frames"]
            joins.append(round(cum / fps, 3))
        total = joins[-1]
        joins = joins[:-1]
        targets = []
        for j in joins:
            targets += [max(0.0, j - 0.2), j, j + 0.05, j + 1.0]
        targets = [t for t in targets if t < total - 2.0 / fps]
        if targets:
            rc, po, pe, pdt = run([a.seekprobe, "--file", out, "--targets", ",".join("%.3f" % t for t in targets), "--mode", "exact", "--reps", "2"])
            rows = [json.loads(l) for l in po.splitlines() if l.startswith("{")]
            bad = [r for r in rows if r.get("delivered_s") is None or r["delivered_s"] + 1e-6 < r["target_s"] or r["delivered_s"] - r["target_s"] > 1.05 / fps + 0.001]
            row["mf_seek_through_joins"] = {"rc": rc, "joins_s": joins, "seeks": len(rows), "bad": len(bad), "status": "PASS" if rc == 0 and rows and not bad else "FAIL"}
        res["rows"].append(row)
        shutil.rmtree(os.path.join(work, "w"), ignore_errors=True)
    json.dump(res, open(a.out, "w", encoding="utf-8"), indent=1)
    print("done", a.out)

if __name__ == "__main__":
    main()
