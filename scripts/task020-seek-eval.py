#!/usr/bin/env python3
"""Task 020, SEEK-R02 evaluator: applies the criteria S1..S6 registered in docs/phases/SEEK_SMART_UX.md to the result file of scripts/task020-seek-series.ps1.
Written and frozen BEFORE the official run was read. Prints a table and one status per criterion (PASS / FAIL / N/A / NOT RUN). Never changes the input."""
import json, sys, statistics

FRAME_MS = 34.0   # S1 bound: one frame at 30 fps

def pct(v, p):
    s = sorted(v)
    return s[min(len(s) - 1, int(round((len(s) - 1) * p)))] if s else float("nan")

def stats(v):
    return {"n": len(v), "median": statistics.median(v) if v else float("nan"), "p95": pct(v, 0.95), "max": max(v) if v else float("nan")}

def main(path):
    j = json.load(open(path, encoding="utf-8-sig"))
    rows = {(r["material"], r["variant"]): r for r in j["rows"] if "variant" in r}
    out = {}
    print(f"{'material':8} {'variant':14} {'n':>3} {'timeouts':>8} {'lat med':>8} {'lat p95':>8} {'lat max':>8} {'dev min':>8} {'dev max':>8}")
    for (m, v), r in sorted(rows.items()):
        if "error" in r and not r.get("rows"):
            print(f"{m:8} {v:14} ERROR {r['error']}")
            continue
        rr = r["rows"]
        lat = [x["ui_latency_ms"] for x in rr if x["ui_latency_ms"] == x["ui_latency_ms"]]
        dev = [x["deviation_ms"] for x in rr if x.get("deviation_ms") is not None]
        s = stats(lat)
        out[(m, v)] = {"lat": s, "dev": dev, "timeouts": r["timeouts"], "n": len(rr), "mem": (r.get("mem_start"), r.get("mem_end"))}
        print(f"{m:8} {v:14} {len(rr):3} {r['timeouts']:8} {s['median']:8.0f} {s['p95']:8.0f} {s['max']:8.0f} {min(dev) if dev else float('nan'):8.1f} {max(dev) if dev else float('nan'):8.1f}")
    res = {}
    def exact_ok(key):
        d = out.get(key)
        if not d or d["n"] < 20:
            return "NOT RUN"
        bad = [x for x in d["dev"] if x < -1.0 or x >= FRAME_MS]
        return "PASS" if not bad and d["timeouts"] == 0 and len(d["dev"]) == d["n"] else "FAIL"
    for m in ("R04", "R03"):
        for v in ("exact-pre2500", "exact-pre0", "burst-pre2500", "burst-pre0"):
            res[f"S1 {m} {v}"] = exact_ok((m, v))
    def med(m, v):
        d = out.get((m, v)); return d["lat"]["median"] if d else float("nan")
    def p95(m, v):
        d = out.get((m, v)); return d["lat"]["p95"] if d else float("nan")
    b, c = ("R04", "exact-pre2500"), ("R04", "exact-pre0")
    res["S2 R04 median <= 0.75 x baseline and p95 <= 1.05 x baseline"] = "PASS" if (med(*c) <= 0.75 * med(*b) and p95(*c) <= 1.05 * p95(*b)) else "FAIL"
    res["S3 R03 median not worse than +10 %"] = "PASS" if med("R03", "exact-pre0") <= 1.10 * med("R03", "exact-pre2500") else "FAIL"
    for m in ("R04", "R03"):
        res[f"S4 {m} preview median < exact-pre0 median"] = "PASS" if med(m, "preview-pre0") < med(m, "exact-pre0") else "FAIL"
        res[f"S5 {m} burst-pre0 median <= 1.5 x exact-pre0 median"] = "PASS" if med(m, "burst-pre0") <= 1.5 * med(m, "exact-pre0") else "FAIL"
    # S6: private bytes growth over the series (mem objects as written by the bench; field names are looked up defensively)
    def priv(o):
        if not isinstance(o, dict): return None
        for k in ("private_mib", "private_bytes_mib", "priv_mib"):
            if k in o: return o[k]
        return None
    for (m, v), d in sorted(out.items()):
        a, z = priv(d["mem"][0]), priv(d["mem"][1])
        res[f"S6 {m} {v} private growth <= 50 MiB"] = "NOT RUN (no memory fields)" if a is None or z is None else ("PASS" if z - a <= 50 else "FAIL")
    print()
    for k, v in res.items():
        print(f"{v:8} {k}")
    json.dump({"criteria": res, "table": {f"{m}|{v}": {"n": d["n"], "timeouts": d["timeouts"], **d["lat"]} for (m, v), d in out.items()}}, open(path.replace(".json", "-eval.json"), "w", encoding="utf-8"), indent=1)

if __name__ == "__main__":
    main(sys.argv[1])
