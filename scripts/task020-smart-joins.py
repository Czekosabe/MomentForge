#!/usr/bin/env python3
"""Task 020: Media Foundation exact seeks through every join of smart-rendering outputs, with the join times computed from the REAL frame rate of the source
(the driver of the first run assumed 30 fps, which is wrong for 60 fps sources; found while analysing SMART-REAL-01). Reads the result JSON of task020-smart-official.py,
re-uses the outputs left in its work folder. Numbers only. Usage: task020-smart-joins.py RESULT.json WORKDIR SEEKPROBE.exe OUT.json"""
import json, os, subprocess, sys
res, work, probe, out = [os.path.abspath(x) for x in sys.argv[1:5]]
j = json.load(open(res))
rows = []
for r in j["rows"]:
    rep = r.get("smart_report")
    if not rep:
        continue
    fps = rep["source_params"]["fps"]
    f = os.path.join(work, r["scenario"], "smart.mp4")
    cum, joins = 0, []
    for s in rep["segments"]:
        cum += s["frames"]
        joins.append(cum / fps)
    total = joins[-1]
    joins = joins[:-1]
    dt = 1.0 / fps
    targets = []
    for t in joins:
        targets += [max(0.0, t - 0.2), t, t + 0.05, t + 1.0]
    targets = [t for t in targets if t < total - 2 * dt]
    p = subprocess.run([probe, "--file", f, "--targets", ",".join("%.3f" % t for t in targets), "--mode", "exact", "--reps", "2"], capture_output=True)
    seeks = [json.loads(l) for l in p.stdout.decode().splitlines() if l.startswith("{")]
    bad = [s for s in seeks if s["delivered_s"] is None or s["delivered_s"] + 1e-6 < s["target_s"] or s["delivered_s"] - s["target_s"] > 1.05 * dt + 0.001]
    rows.append({"scenario": r["scenario"], "fps": fps, "joins": len(joins), "seeks": len(seeks), "bad": len(bad), "rc": p.returncode, "status": "PASS" if p.returncode == 0 and seeks and not bad else "FAIL"})
json.dump({"rows": rows}, open(out, "w"), indent=1)
for r in rows:
    print(r)
