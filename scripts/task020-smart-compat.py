#!/usr/bin/env python3
"""Task 020 (SMART-GOP-01 / C1): anonymised compatibility matrix of authorised copies R01..R05. For each: stream parameters, GOP structure (task020-gop-scan.py), the
decoder-critical SPS fields of the SOURCE against those of a short NVENC edge segment encoded with the PoC's parameter matching (nothing is rewritten), and the expected
share of a range that could be copied. Numbers only: no names, hashes or paths of the sources are printed. Usage: task020-smart-compat.py --ffmpeg-dir D --corpus DIR --work W --out J"""
import argparse, importlib.util, json, os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
def load(name, fn):
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, fn)); m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); return m
sp = load("sp", "task020-smart-poc.py")
ap = argparse.ArgumentParser()
for n in ("ffmpeg-dir", "corpus", "work", "out"):
    ap.add_argument("--" + n, required=True)
a = ap.parse_args()
ff = os.path.abspath(a.ffmpeg_dir).replace("\\", "/")
os.makedirs(a.work, exist_ok=True)
rows = []
for name in ("R01", "R02", "R03", "R04", "R05"):
    path = os.path.abspath(os.path.join(a.corpus, name + ".mp4")).replace("\\", "/")
    src = sp.Src(ff, path)
    v = src.v
    seg = os.path.abspath(os.path.join(a.work, name + "-edge.ts")).replace("\\", "/")
    t0 = src.pres[min(len(src.pres) - 1, int(src.fps * 2))]
    cmd = [sp.ffbin(ff, "ffmpeg"), "-hide_banner", "-v", "error", "-y", "-ss", "%.6f" % (t0 - 0.25 * src.dt), "-i", path, "-map", "0:v:0", "-an", "-frames:v", "45"] + sp.encode_args(src, 14) + ["-f", "mpegts", seg]
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL)
    row = {"material": name, "profile": v["profile"], "level": v["level"], "b_frames": src.info["b_frames_present"], "fps": round(src.fps, 3), "size": "%dx%d" % (v["width"], v["height"]),
           "bitrate_mbps": round(int(v.get("bit_rate") or 0) / 1e6, 2), "idr": src.info["idr_count"], "key_non_idr": src.info["key_non_idr"], "key_with_leading": src.info["key_with_leading_pictures"],
           "safe_points": src.info["safe_access_points"], "gop_s": src.info["gop_seconds"] and src.info["gop_seconds"]["median"], "safe_gap_s_median": src.info["safe_gap_seconds"] and src.info["safe_gap_seconds"]["median"],
           "safe_gap_s_max": src.info["safe_gap_seconds"] and src.info["safe_gap_seconds"]["max"], "audio_tracks": len(src.audio), "sps_variants_in_source": src.info["sps_variants"],
           "pix_fmt": v["pix_fmt"], "color": [v.get("color_range"), v.get("color_space"), v.get("color_transfer"), v.get("color_primaries")]}
    if p.returncode != 0:
        row["edge_encode"] = "FAIL: " + p.stderr.decode("utf-8", "replace")[-160:]
    else:
        ref, cur = sp.sps_fields(ff, path), sp.sps_fields(ff, seg)
        row["critical_sps_differences"] = {k: [ref.get(k), cur.get(k)] for k in sp.CRITICAL if ref.get(k) != cur.get(k)}
        row["other_sps_differences"] = {k: [ref.get(k), cur.get(k)] for k in set(ref) | set(cur) if k not in sp.CRITICAL and ref.get(k) != cur.get(k)}
    gaps = src.info["_safe_pts"]
    # expected copied share for a range of L seconds: the range loses on average one safe gap to the two edges (half at each end)
    g = row["safe_gap_s_median"] or 0
    row["expected_copy_share"] = {str(L): round(max(0.0, (L - g) / L), 2) for L in (10, 30, 60)}
    rows.append(row)
    print(json.dumps(row))
json.dump({"rows": rows}, open(a.out, "w"), indent=1)
