#!/usr/bin/env python3
"""Task 021 official scenario driver (frozen before the run): SMART-RUST-01 (synthetic), SMART-REAL-R / SMART-COST-01 (authorised copies R01/R03 only).
For every scenario: mf-smartrender (the Rust module, frozen binary) -> validator v2 (scripts/task021-verify.py) -> exact-save comparator (mf-edittool exact-save) for time and
size -> Media Foundation exact seeks through every join (mf-seekprobe). Stages are timed separately; G-size = smart bytes / exact bytes (<= 0.85), G-write = smart write time
vs exact save time, G-total = smart write + verification vs exact save. Numbers only; no names, paths or hashes of private sources are written. Private outputs are deleted
by this script (path checked) after the numbers are taken.
Usage: task021-smart-official.py --ffmpeg-dir D --synth DIR --corpus DIR --smart EXE --edittool EXE --seekprobe EXE --work W --out RESULT.json [--set synth|real] [--only a,b]"""
import argparse, json, os, shutil, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
VERIFY = os.path.join(HERE, "task021-verify.py")
SYNTH = [
    ("S-B-bf2-two-ranges", "synth_bf2.mp4", "3500-17250,22100-33800", "B-frames (2), two ranges with edges on both sides"),
    ("S-A-bf0-two-ranges", "synth_bf0.mp4", "3500-17250,22100-33800", "no B-frames, same ranges"),
    ("S-C-bf2-gop-aligned", "synth_bf2.mp4", "4000-16000", "range on safe access points: nothing to re-encode"),
    ("S-D-bf2-inside-one-gop", "synth_bf2.mp4", "5100-6200", "shorter than one GOP: complete re-encode, no copy"),
]
REAL = [  # ranges are those registered by Task 020 (SMART-REAL-01), unchanged
    ("R-R01-two-ranges", "R01.mp4", "20350-62100,150200-181000", "real recording, no B-frames, closed GOP ~2.1 s"),
    ("R-R03-two-ranges", "R03.mp4", "8300-52900,100150-131000", "real recording, no B-frames, closed GOP 2 s, 3 audio tracks"),
]


def run(cmd, timeout=1800, env=None):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL, timeout=timeout, env=env)
    return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace"), time.time() - t0


def main():
    ap = argparse.ArgumentParser()
    for n in ("ffmpeg-dir", "synth", "corpus", "smart", "edittool", "seekprobe", "work", "out"):
        ap.add_argument("--" + n, required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--set", default="synth", choices=["synth", "real"])
    a = ap.parse_args()
    for k in ("ffmpeg_dir", "synth", "corpus", "smart", "edittool", "seekprobe", "work", "out"):
        setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    if os.path.exists(a.out):
        sys.exit("result file exists, never overwritten: " + a.out)
    res = {"task": "task021", "scenario_set": "SMART-REAL-R" if a.set == "real" else "SMART-RUST-01", "rows": []}
    only = [x for x in a.only.split(",") if x]
    for name, srcn, ranges, note in (REAL if a.set == "real" else SYNTH):
        if only and name not in only:
            continue
        src = os.path.join(a.corpus if a.set == "real" else a.synth, srcn)
        work = os.path.join(a.work, name)
        os.makedirs(work, exist_ok=True)
        exp = os.path.join(work, "smart-experimental")
        row = {"scenario": name, "ranges_ms": ranges, "note": note}
        rc, so, se, dt = run([a.smart, "--ffmpeg-dir", a.ffmpeg_dir, "--src", src, "--ranges", ranges, "--experimental-dir", exp])
        row["smart_rc"], row["smart_wall_s"] = rc, round(dt, 2)
        if rc != 0:
            row["smart_error"] = se[-300:]
            res["rows"].append(row)
            continue
        rep = json.loads(so)
        row["smart_report"] = {k: rep[k] for k in ("fps", "frames_copied", "frames_encoded", "output_bytes", "stages_s", "total_s", "segments")}
        out = rep["output"].replace("\\", "/")
        rc, vo, ve, vdt = run([sys.executable, "-X", "utf8", "-I", VERIFY, "verify", "--ffmpeg-dir", a.ffmpeg_dir, "--src", src, "--out", out, "--ranges", ranges, "--report", os.path.join(work, "verify.json")])
        row["verify_rc"], row["verify_s"] = rc, round(vdt, 2)
        try:
            vj = json.load(open(os.path.join(work, "verify.json"), encoding="utf-8"))
            row["verify"] = {"overall": vj["overall"], "failed": [c["id"][:60] for c in vj["checks"] if c["status"] == "FAIL"], "checks": len(vj["checks"]), "run_id": vj["evidence"]["run_id"]}
        except Exception as e:
            row["verify_error"] = str(e)
        row["smart_bytes"] = os.path.getsize(out)
        cmp_dir = os.path.join(work, "exact")
        os.makedirs(cmp_dir, exist_ok=True)
        rng = []
        for r in ranges.split(","):
            rng += ["--range", r]
        rc, eo, ee, edt = run([a.edittool, "exact-save", "--ffmpeg-dir", a.ffmpeg_dir, "--input", src] + rng + ["--out-dir", cmp_dir, "--name", "exact"])
        row["exact_save_rc"], row["exact_save_s"] = rc, round(edt, 2)
        outs = [os.path.join(cmp_dir, f) for f in os.listdir(cmp_dir) if os.path.isfile(os.path.join(cmp_dir, f))]
        row["exact_save_bytes"] = max((os.path.getsize(f) for f in outs), default=None)
        if row["exact_save_bytes"]:
            row["G_size_ratio"] = round(row["smart_bytes"] / row["exact_save_bytes"], 3)
            row["G_write"] = {"smart_s": rep["total_s"], "exact_s": row["exact_save_s"]}
            row["G_total"] = {"smart_write_plus_verify_s": round(rep["total_s"] + row["verify_s"], 2), "exact_s": row["exact_save_s"]}
        fps = rep["fps"]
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
            row["mf_seek_through_joins"] = {"rc": rc, "seeks": len(rows), "bad": len(bad), "status": "PASS" if rc == 0 and rows and not bad else "FAIL"}
        res["rows"].append(row)
        if a.set == "real":   # private outputs never stay behind
            full = os.path.abspath(work)
            if full.startswith(os.path.abspath(a.work)) and os.path.basename(full) == name:
                shutil.rmtree(full, ignore_errors=True)
    json.dump(res, open(a.out, "w", encoding="utf-8"), indent=1)
    print("done", a.out)


if __name__ == "__main__":
    main()
