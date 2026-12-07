#!/usr/bin/env python3
"""Task 020 (SMART-GOP-01 / SEEK-R01): stream characterisation of an H.264 MP4 for smart-rendering feasibility and seek diagnosis.

Reads only: the container is demuxed (stream copy -> Annex B) and the NAL structure is parsed here; NOTHING is decoded or shown to a model, nothing leaves the machine.
Output: one JSON object with ANONYMISED technical numbers (no file names, no hashes of the source).

Per access unit (AU): NAL types, slice types (I/P/B), IDR or not, recovery-point SEI, PTS/DTS from ffprobe packets (decode order).
A keyframe is a SAFE INDEPENDENT ACCESS POINT only if (rule used here, stricter than the container flag):
  - its first slice NAL is type 5 (IDR), OR it is a non-IDR I picture with a recovery-point SEI and recovery_frame_cnt == 0 (and no leading pictures);
  - AND no picture that follows it in DECODE order (until the next such point) has a PTS lower than its PTS (no leading/"open GOP" pictures).
Usage: python task020-gop-scan.py --ffmpeg-dir DIR --input FILE [--seconds N]
"""
import argparse, json, re, subprocess, sys, statistics, hashlib

def ue_bits(data):
    """Exp-Golomb reader over bytes (emulation prevention already removed)."""
    pos = 0
    def bit():
        nonlocal pos
        b = (data[pos >> 3] >> (7 - (pos & 7))) & 1
        pos += 1
        return b
    def ue():
        z = 0
        while bit() == 0:
            z += 1
            if z > 31 or (pos >> 3) >= len(data):
                raise ValueError
        v = 0
        for _ in range(z):
            v = (v << 1) | bit()
        return (1 << z) - 1 + v
    return ue

def unescape(b):
    return b.replace(b"\x00\x00\x03", b"\x00\x00")

def parse_sei_recovery(payload):
    """Return recovery_frame_cnt of a recovery-point SEI inside an SEI NAL payload (without the NAL header), or None."""
    d = unescape(payload)
    i = 0
    while i + 2 < len(d):
        pt = 0
        while d[i] == 0xFF:
            pt += 255; i += 1
        pt += d[i]; i += 1
        ps = 0
        while d[i] == 0xFF:
            ps += 255; i += 1
        ps += d[i]; i += 1
        body = d[i:i + ps]
        if pt == 6 and body:
            ue = ue_bits(body)
            try:
                return ue()
            except ValueError:
                return None
        i += ps
        if i < len(d) and d[i] == 0x80:
            break
    return None

def scan(ffmpeg_dir, input_path, seconds=0.0):
    """Characterise `input_path`; returns the result dict. Keys starting with "_" are raw lists for other tools (not printed by the CLI)."""
    class A:
        pass
    a = A()
    a.ffmpeg_dir, a.input, a.seconds = ffmpeg_dir, input_path, seconds
    ffmpeg = a.ffmpeg_dir.rstrip("\\/") + "/ffmpeg.exe"
    ffprobe = a.ffmpeg_dir.rstrip("\\/") + "/ffprobe.exe"
    lim = ["-t", str(a.seconds)] if a.seconds > 0 else []

    probe = json.loads(subprocess.run([ffprobe, "-v", "error", "-of", "json", "-show_streams", "-show_format", a.input], capture_output=True, check=True).stdout)
    v = next(s for s in probe["streams"] if s["codec_type"] == "video")
    audio = [s for s in probe["streams"] if s["codec_type"] == "audio"]

    # packets of the video stream in decode (file) order: pts, dts, size, flags
    pk_cmd = [ffprobe, "-v", "error", "-select_streams", "v:0", "-show_entries", "packet=pts,dts,size,flags,pos", "-of", "csv=p=0"]
    if a.seconds > 0:
        pk_cmd += ["-read_intervals", "%+" + str(a.seconds)]
    pk_cmd.append(a.input)
    pkts = []
    for line in subprocess.run(pk_cmd, capture_output=True, check=True, text=True).stdout.splitlines():
        p = line.split(",")
        if len(p) < 5 or p[0] == "N/A":
            continue
        # csv order follows the entries: pts, dts, size, pos, flags (ffprobe prints in its own fixed order)
        pkts.append(p)
    # ffprobe's fixed packet field order: pts, dts, size, pos, flags  -> normalise
    pk = []
    for p in pkts:
        pk.append({"pts": int(p[0]), "dts": int(p[1]) if p[1] != "N/A" else None, "size": int(p[2]), "flags": p[4]})
    tb_num, tb_den = [int(x) for x in v["time_base"].split("/")]
    tb = tb_num / tb_den

    # Annex B stream of the same packets
    proc = subprocess.Popen([ffmpeg, "-hide_banner", "-nostdin", "-v", "error"] + lim + ["-i", a.input, "-map", "0:v:0", "-c", "copy", "-bsf:v", "h264_mp4toannexb", "-f", "h264", "pipe:1"],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    buf = proc.stdout.read()
    proc.wait()
    sc = [m.start() for m in re.finditer(b"\x00\x00\x01", buf)]
    sc.append(len(buf))
    aus = []          # access units: dict(idr, stype, recovery)
    sps_set, pps_set = {}, {}
    pending_rec = None
    for k in range(len(sc) - 1):
        s = sc[k] + 3
        e = sc[k + 1]
        nal = buf[s:e].rstrip(b"\x00")
        if not nal:
            continue
        t = nal[0] & 0x1F
        if t == 7:
            h = hashlib.sha256(nal).hexdigest()[:8]; sps_set[h] = sps_set.get(h, 0) + 1
        elif t == 8:
            h = hashlib.sha256(nal).hexdigest()[:8]; pps_set[h] = pps_set.get(h, 0) + 1
        elif t == 6:
            rc = parse_sei_recovery(nal[1:])
            if rc is not None:
                pending_rec = rc
        elif t in (1, 5):
            payload = unescape(nal[1:9])
            if len(payload) > 0 and (payload[0] & 0x80) != 0:      # first_mb_in_slice == 0: a new picture (access unit)
                ue = ue_bits(payload)
                try:
                    ue(); st = ue() % 5
                    stype = "PBISS"[st]
                except ValueError:
                    stype = "?"
                aus.append({"idr": t == 5, "stype": stype, "recovery": pending_rec})
                pending_rec = None
    # pair AUs with packets in decode order
    n = min(len(aus), len(pk))
    # keyframe classification
    info = []
    for i in range(n):
        au, p = aus[i], pk[i]
        info.append({"pts": p["pts"], "size": p["size"], "key_flag": "K" in p["flags"], "idr": au["idr"], "stype": au["stype"], "recovery": au["recovery"]})
    pts_sorted_positions = None
    # leading pictures: after a keyframe in decode order, any later picture (before the next key candidate) with pts < keyframe pts
    cands = [i for i, x in enumerate(info) if x["key_flag"] or x["idr"]]
    results = []
    for ci, i in enumerate(cands):
        j_end = cands[ci + 1] if ci + 1 < len(cands) else n
        leading = sum(1 for j in range(i + 1, j_end) if info[j]["pts"] < info[i]["pts"])
        safe = (info[i]["idr"] or (info[i]["stype"] == "I" and info[i]["recovery"] == 0)) and leading == 0
        results.append({"idx": i, "t": info[i]["pts"] * tb, "idr": info[i]["idr"], "type": info[i]["stype"], "recovery_cnt": info[i]["recovery"], "leading": leading, "safe": safe})
    gop_frames = [cands[k + 1] - cands[k] for k in range(len(cands) - 1)]
    gop_secs = [results[k + 1]["t"] - results[k]["t"] for k in range(len(results) - 1)]
    safe_pts = [r["t"] for r in results if r["safe"]]
    safe_gaps = [safe_pts[k + 1] - safe_pts[k] for k in range(len(safe_pts) - 1)]
    stypes = {}
    for x in info:
        stypes[x["stype"]] = stypes.get(x["stype"], 0) + 1
    # reorder depth: max over decode order of (number of pictures before in decode order that have larger pts)
    reorder = 0
    run_max = -1
    out_of_order = 0
    for x in info:
        if x["pts"] < run_max:
            out_of_order += 1
        run_max = max(run_max, x["pts"])
    fps = v.get("avg_frame_rate")
    dur = float(probe["format"].get("duration", 0))
    sizes = [x["size"] for x in info]
    key_sizes = [info[r["idx"]]["size"] for r in results]
    def q(vals, p):
        if not vals:
            return None
        s = sorted(vals)
        return s[min(len(s) - 1, int(round((len(s) - 1) * p)))]
    def stat(vals):
        return None if not vals else {"min": round(min(vals), 3), "median": round(statistics.median(vals), 3), "p95": round(q(vals, 0.95), 3), "max": round(max(vals), 3)}
    # audio
    aud = []
    for s in audio:
        aud.append({"codec": s.get("codec_name"), "profile": s.get("profile"), "sample_rate": s.get("sample_rate"), "channels": s.get("channels"), "start_time": s.get("start_time"), "time_base": s.get("time_base"), "bit_rate": s.get("bit_rate")})
    out = {
        "video": {"codec": v.get("codec_name"), "profile": v.get("profile"), "level": v.get("level"), "pix_fmt": v.get("pix_fmt"), "width": v.get("width"), "height": v.get("height"),
                  "r_frame_rate": v.get("r_frame_rate"), "avg_frame_rate": fps, "time_base": v.get("time_base"), "has_b_frames": v.get("has_b_frames"), "refs": v.get("refs"),
                  "color_range": v.get("color_range"), "color_space": v.get("color_space"), "color_transfer": v.get("color_transfer"), "color_primaries": v.get("color_primaries"),
                  "field_order": v.get("field_order"), "start_time": v.get("start_time"), "bit_rate": v.get("bit_rate"), "nb_frames": v.get("nb_frames")},
        "scanned_seconds": a.seconds if a.seconds > 0 else dur, "duration_s": dur,
        "access_units": n, "packets": len(pk), "au_packet_mismatch": len(aus) - len(pk),
        "slice_types": stypes, "out_of_order_pictures": out_of_order, "b_frames_present": stypes.get("B", 0) > 0,
        "sps_variants": len(sps_set), "pps_variants": len(pps_set), "inband_sps_count": sum(sps_set.values()), "inband_pps_count": sum(pps_set.values()),
        "keyframes_flagged": sum(1 for x in info if x["key_flag"]), "idr_count": sum(1 for x in info if x["idr"]),
        "key_non_idr": sum(1 for r in results if not r["idr"]), "key_with_leading_pictures": sum(1 for r in results if r["leading"] > 0),
        "safe_access_points": len(safe_pts), "unsafe_flagged_keyframes": sum(1 for r in results if not r["safe"]),
        "gop_frames": stat(gop_frames), "gop_seconds": stat(gop_secs), "safe_gap_seconds": stat(safe_gaps),
        "first_safe_s": safe_pts[0] if safe_pts else None,
        "frame_bytes": stat(sizes), "key_frame_bytes": stat(key_sizes),
        "audio_tracks": aud,
    }
    out["_frames_pts"] = [x["pts"] * tb for x in info]          # decode order
    out["_safe_pts"] = safe_pts
    out["_sizes"] = [x["size"] for x in info]
    return out

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg-dir", required=True)
    ap.add_argument("--input", required=True)
    ap.add_argument("--seconds", type=float, default=0.0, help="0 = whole file")
    a = ap.parse_args()
    out = scan(a.ffmpeg_dir, a.input, a.seconds)
    json.dump({k: v for k, v in out.items() if not k.startswith("_")}, sys.stdout, indent=1)

if __name__ == "__main__":
    main()
