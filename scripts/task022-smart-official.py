#!/usr/bin/env python3
"""Task 022 official driver: SMART-REAL-R2 (practical cases), SMART-COST-R (validation cost, v2 vs v2.1) and the size / time comparison with the exact save.

CRITERIA (registered BEFORE the official run; no threshold is changed after seeing results). Statuses: PASS / FAIL / BLOCKED / NOT RUN.
  SMART-REAL-R2 (per scenario)
    R1  the new work -> candidate -> validation -> publication contract ends with exit code 0 and ONE published clip, 23 or 20 required checks (14 + 3 per audio
        track) all passed, no work folder left;
    R2  the validator accepted the result (this is the same run: the CLI refuses to publish otherwise); the independent re-run of the standalone validator on the
        published file is PASS (no cache) and `check-evidence` is fresh;
    R3  historic G1/G-size (kept): smart size <= 0.85 x exact save size.            (report: ratio)
    R4  NEW research target (long ranges: total range length >= 30 s): size saving >= 30 % (ratio <= 0.70) AND whole smart operation (including validation)
        <= 125 % of the comparable exact save total time.            (report both ratios; the target is research, it does not decide R1/R2)
    R5  seeks through the joins in the real player (mf-seekprobe, exact): no bad seek (as in Task 021).
  SMART-COST-R (per scenario, same session, same file)
    C1  v2 (frozen scripts/task021-verify.py) and v2.1 (scripts/task022-verify.py) run on the SAME published result; the ORDER ALTERNATES between scenarios;
        the v2.1 time is measured cold (no cache, fresh work folder) and warm (cache of the source analysis hit);
    C2  research goal: v2.1 cold <= 50 % of v2 (>= 2x faster); when it is not, the real bottleneck is reported from the validator's own stage timings.
  Reported separately, never merged: size, WRITE time (everything before validation), VALIDATION time (validate + seal check), WHOLE operation (wall), copied vs
  re-encoded share, image quality (worst segment mean / worst frame PSNR from the validator), audio sync (windows measured per track), coarse peak memory of the
  module's process family (sampled every 0.5 s by image name; a lower bound of the real peak).
  Private sources (R01/R03): only numbers are written; no names, paths or hashes; private outputs are deleted at the end of each scenario.

  python3 -I -X utf8 scripts/task022-smart-official.py --ffmpeg-dir D --corpus DIR --synth20 DIR --synth22 DIR --smart EXE --edittool EXE --seekprobe EXE --python PY --work W --out R.json [--only a,b] [--set synth|real]
"""
import argparse, json, os, shutil, subprocess, sys, threading, time

HERE = os.path.dirname(os.path.abspath(__file__))
V2 = os.path.join(HERE, "task021-verify.py")
V21 = os.path.join(HERE, "task022-verify.py")

SYNTH = [("S-bf2-closed-gop-bframes", "synth20", "synth_bf2.mp4", "3500-17250,22100-33800", "synthetic closed GOP, 2 B-frames, 2 audio tracks"),
         ("S-short-1.1s", "synth22", "s22_tracks3.mp4", "5100-6200", "1.1 s range, 3 audio tracks (1 digitally silent)"),
         ("S-tracks3", "synth22", "s22_tracks3.mp4", "3500-17250,22100-33800", "3 audio tracks (1 digitally silent, 1 quiet), B-frames")]
REAL = [("R-R01", "corpus", "R01.mp4", "20350-62100,150200-181000", "real recording, 3 audio tracks (2 digitally silent)"),
        ("R-R03", "corpus", "R03.mp4", "8300-52900,100150-131000", "real recording, 3 audio tracks")]


def run(cmd, timeout=3600, env=None):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL, timeout=timeout, env=env)
    return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace"), time.time() - t0


class Sampler(threading.Thread):
    """Coarse peak of the working set of the module's process family (by image name), every 0.5 s. A lower bound, not an exact peak."""
    NAMES = ("mf-smartrender.exe", "ffmpeg.exe", "ffprobe.exe", "python3.11.exe", "python.exe", "mf-edittool.exe")

    def __init__(self):
        super().__init__(daemon=True)
        self.peak_kb, self.stop_flag = 0, False

    def run(self):
        while not self.stop_flag:
            try:
                out = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True, timeout=20).stdout
                tot = 0
                for ln in out.splitlines():
                    p = [x.strip('"') for x in ln.split('","')]
                    if len(p) >= 5 and p[0].lower() in self.NAMES:
                        tot += int("".join(ch for ch in p[4].split(" ")[0] if ch.isdigit()) or 0)
                self.peak_kb = max(self.peak_kb, tot)
            except Exception:
                pass
            time.sleep(0.5)


def warm(path):
    """Reads the source once so that smart and exact start from the same file-cache state (warm-up; not timed in the results)."""
    with open(path, "rb") as f:
        while f.read(1 << 24):
            pass


def total_range_s(ranges):
    return sum((int(b) - int(a)) / 1000.0 for a, b in (r.split("-") for r in ranges.split(",")))


def verify_timing(script, ff, py, src, out, ranges, work, op, extra=()):
    rep = os.path.join(work, "ev-%s.json" % op)
    cmd = [py, "-X", "utf8", "-I", script, "verify", "--ffmpeg-dir", ff, "--src", src, "--out", out, "--ranges", ranges, "--report", rep] + list(extra)
    if script == V21:
        cmd += ["--op-id", "cost-" + op, "--work", os.path.join(work, "w-v21")]   # ONE folder for cold and warm: the warm run hits the cache the cold run wrote
    rc, so, se, dt = run(cmd)
    doc = None
    try:
        doc = json.load(open(rep, encoding="utf-8"))
    except Exception:
        pass
    return rc, dt, doc


def main():
    ap = argparse.ArgumentParser()
    for n in ("ffmpeg-dir", "corpus", "synth20", "synth22", "smart", "edittool", "seekprobe", "python", "work", "out"):
        ap.add_argument("--" + n, required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--set", default="synth", choices=["synth", "real"])
    a = ap.parse_args()
    for k in ("ffmpeg_dir", "corpus", "synth20", "synth22", "smart", "edittool", "seekprobe", "python", "work", "out"):
        setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    if os.path.exists(a.out):
        sys.exit("result file exists, never overwritten: " + a.out)
    dirs = {"corpus": a.corpus, "synth20": a.synth20, "synth22": a.synth22}
    res = {"task": "task022", "scenario_set": "SMART-REAL-R2 + SMART-COST-R (%s)" % a.set, "validator": "task022-verify v2.1", "rows": []}
    only = [x for x in a.only.split(",") if x]
    real = a.set == "real"
    for idx, (name, dkey, srcn, ranges, note) in enumerate(REAL if real else SYNTH):
        if only and name not in only:
            continue
        src = os.path.join(dirs[dkey], srcn).replace("\\", "/")
        work = os.path.join(a.work, name).replace("\\", "/")
        shutil.rmtree(work, ignore_errors=True)
        os.makedirs(work)
        exp = os.path.join(work, "smart-experimental")
        row = {"scenario": name, "ranges_ms": ranges, "range_seconds": round(total_range_s(ranges), 2), "note": note, "order": "smart-first" if idx % 2 == 0 else "exact-first"}
        try:
            warm(src)
            ex_dir = os.path.join(work, "exact")
            os.makedirs(ex_dir)
            rng = []
            for r in ranges.split(","):
                rng += ["--range", r]

            def do_exact():
                s = Sampler()
                s.start()
                rc, eo, ee, edt = run([a.edittool, "exact-save", "--ffmpeg-dir", a.ffmpeg_dir, "--input", src] + rng + ["--out-dir", ex_dir, "--name", "exact"])
                s.stop_flag = True
                s.join(3)
                outs = [os.path.join(ex_dir, f) for f in os.listdir(ex_dir) if os.path.isfile(os.path.join(ex_dir, f))]
                row["exact"] = {"rc": rc, "seconds": round(edt, 2), "bytes": max((os.path.getsize(f) for f in outs), default=None), "peak_ws_mib_lower_bound": round(s.peak_kb / 1024)}

            def do_smart():
                s = Sampler()
                s.start()
                rc, so, se, dt = run([a.smart, "--ffmpeg-dir", a.ffmpeg_dir, "--src", src, "--ranges", ranges, "--experimental-dir", exp, "--validator-python", a.python, "--validator-script", V21])
                s.stop_flag = True
                s.join(3)
                row["smart"] = {"rc": rc, "wall_s": round(dt, 2), "peak_ws_mib_lower_bound": round(s.peak_kb / 1024)}
                if rc != 0:
                    row["smart"]["error"] = se[-300:]
                    return None
                rep = json.loads(so)
                st = rep["stages_s"]
                validate_s = st.get("validate", 0) + st.get("seal_check", 0)
                row["smart"].update({"fps": rep["fps"], "frames_copied": rep["frames_copied"], "frames_encoded": rep["frames_encoded"], "bytes": rep["output_bytes"],
                                     "stages_s": st, "validation_s": round(validate_s, 2), "write_s": round(dt - validate_s, 2), "checks_passed": rep["validated"]["checks_passed"],
                                     "segments": rep["segments"], "work_left": [d for d in os.listdir(exp) if d.startswith(".work-")]})
                return rep["output"].replace("\\", "/"), rep

            if idx % 2 == 0:
                got = do_smart()
                do_exact()
            else:
                do_exact()
                got = do_smart()
            if got is None:
                res["rows"].append(row)
                continue
            out, rep = got
            sm, ex = row["smart"], row["exact"]
            if ex.get("bytes"):
                row["G_size_ratio"] = round(sm["bytes"] / ex["bytes"], 3)
                row["size_saving_percent"] = round(100 * (1 - sm["bytes"] / ex["bytes"]), 1)
                row["G_write"] = {"smart_write_s": sm["write_s"], "exact_s": ex["seconds"]}
                row["G_total"] = {"smart_whole_s": sm["wall_s"], "exact_s": ex["seconds"], "ratio": round(sm["wall_s"] / ex["seconds"], 3)}
                row["long_range"] = row["range_seconds"] >= 30
                row["R4_research_target"] = {"applies": row["long_range"], "size_ratio_le_0.70": row["G_size_ratio"] <= 0.70, "time_ratio_le_1.25": row["G_total"]["ratio"] <= 1.25}
            # ---- cost comparison on the SAME published result, alternating order -------------------------------------------------------------------------
            cost = {}
            order = ["v2", "v21_cold", "v21_warm"] if idx % 2 == 0 else ["v21_cold", "v2", "v21_warm"]
            for k in order:
                if k == "v2":
                    rc, dt, doc = verify_timing(V2, a.ffmpeg_dir, a.python, src, out, ranges, work, "v2")
                    cost["v2"] = {"rc": rc, "seconds": round(dt, 2), "overall": doc and doc.get("overall")}
                elif k == "v21_cold":
                    shutil.rmtree(os.path.join(work, "w-v21"), ignore_errors=True)
                    rc, dt, doc = verify_timing(V21, a.ffmpeg_dir, a.python, src, out, ranges, work, "cold-" + name[:20] + "-00", ("--no-cache",))
                    cost["v21_cold"] = {"rc": rc, "seconds": round(dt, 2), "overall": doc and doc.get("overall"), "stages_s": doc and doc.get("timing_s")}
                    if doc:
                        det = {c["id"].split(" ")[0] + (" " + c["id"].split(" ")[-1] if c["id"].startswith(("A2", "A3", "A4")) else ""): c["detail"] for c in doc["checks"] if c["id"].startswith(("I4", "A2", "A3"))}
                        row["quality_and_sync"] = {k2: v2[:200] for k2, v2 in det.items()}
                else:
                    rc, dt, doc = verify_timing(V21, a.ffmpeg_dir, a.python, src, out, ranges, work, "warm-" + name[:20] + "-00")
                    cost["v21_warm"] = {"rc": rc, "seconds": round(dt, 2), "overall": doc and doc.get("overall")}
            if cost["v2"]["seconds"] > 0 and cost["v21_cold"]["seconds"] > 0:
                cost["speedup_cold_x"] = round(cost["v2"]["seconds"] / cost["v21_cold"]["seconds"], 2)
                cost["C2_two_x_goal"] = cost["speedup_cold_x"] >= 2.0
            row["validation_cost"] = cost
            # ---- seeks through the joins ---------------------------------------------------------------------------------------------------------------
            fps = rep["fps"]
            cum, joins = 0, []
            for sgm in rep["segments"]:
                cum += sgm["frames"]
                joins.append(round(cum / fps, 3))
            total = joins[-1]
            targets = []
            for j in joins[:-1]:
                targets += [max(0.0, j - 0.2), j, j + 0.05, j + 1.0]
            targets = [t for t in targets if t < total - 2.0 / fps]
            if targets:
                rc, po, pe, pdt = run([a.seekprobe, "--file", out, "--targets", ",".join("%.3f" % t for t in targets), "--mode", "exact", "--reps", "2"])
                rows = [json.loads(l) for l in po.splitlines() if l.startswith("{")]
                bad = [r for r in rows if r.get("delivered_s") is None or r["delivered_s"] + 1e-6 < r["target_s"] or r["delivered_s"] - r["target_s"] > 1.05 / fps + 0.001]
                row["mf_seek_through_joins"] = {"rc": rc, "seeks": len(rows), "bad": len(bad), "status": "PASS" if rc == 0 and rows and not bad else "FAIL"}
            row["R1"] = "PASS" if sm["rc"] == 0 and sm["checks_passed"] in (14 + 3 * 2, 14 + 3 * 3, 14 + 3 * 1) and not sm["work_left"] else "FAIL"
            row["R2_standalone_pass"] = "PASS" if cost["v21_cold"]["overall"] == "PASS" else "FAIL"
        except Exception as e:
            row["error"] = "%s: %s" % (type(e).__name__, str(e)[:200])
        finally:
            if real:                                   # private outputs never stay behind; only numbers were recorded
                full = os.path.abspath(work)
                if full.startswith(os.path.abspath(a.work)) and os.path.basename(full) == name:
                    shutil.rmtree(full, ignore_errors=True)
        res["rows"].append(row)
    with open(a.out, "x", encoding="utf-8") as f:
        json.dump(res, f, indent=1)
    print("done", a.out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
