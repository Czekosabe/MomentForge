#!/usr/bin/env python3
"""Task 020 (SMART-POC-01/02, SMART-NEG-01, SMART-REAL-01): LABORATORY prototype of "smart rendering" for H.264 sources, built from the pinned LGPL ffmpeg.

NOT a product feature and NOT used by the application: it answers whether copying whole closed GOPs and re-encoding only the frames at the range edges gives
a result that passes the criteria registered in docs/research/SMART_RENDERING_PLAN.md (section 4, as refined for Task 020), and what it costs.
Everything is local; no frame, sample, path or hash of a private source is printed (numbers only). Standard library only.

Subcommands
  make-synth  --ffmpeg-dir D --out-dir O            two synthetic 1080p30 H.264 clips (closed GOP; B-frames 0 and 2), two noise audio tracks with silent gaps
  smart       --ffmpeg-dir D --src S --out O --ranges a-b,c-d [--work W] [--cq N] [--refuse-open-gop]
                                                    frame-accurate ranges in milliseconds [a, b) of the container timeline (as `mf-edittool`), ONE output file
  verify      --ffmpeg-dir D --src S --out O --ranges ... [--report J]     the registered criteria, evaluated independently of the producer
  negative    --ffmpeg-dir D --src S --good O --ranges ... --work W [--report J]   builds deliberately broken results; every verifier check must catch its class

Method (per range, all frames in presentation order, a "safe point" = IDR picture without leading pictures, see task020-gop-scan.py):
  head  [fa, k1)   decoded from the source and re-encoded (NVENC, same profile/level/B-frame setting as the source, high quality)
  copy  [k1, k2)   whole GOPs, compressed packets copied bit for bit
  tail  [k2, fb)   decoded and re-encoded like the head
  k1 = first safe point >= fa, k2 = last safe point <= fb; when k1 >= k2 the range is encoded completely (no copy part).
  audio: ONE encode of the concatenated selected spans per track (no joins of separately encoded audio, one priming), all tracks kept, nothing mixed.
  The result is written under a temporary name and published only after the in-process checks pass.
"""
import argparse, bisect, importlib.util, json, math, os, re, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("gopscan", os.path.join(HERE, "task020-gop-scan.py"))
gop = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gop)


def run(cmd, check=True, cwd=None):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL, cwd=cwd)
    dt = time.time() - t0
    if check and p.returncode != 0:
        raise RuntimeError("command failed rc=%d: %s\n%s" % (p.returncode, " ".join(cmd[:6]) + " ...", p.stderr.decode("utf-8", "replace")[-600:]))
    return p.returncode, p.stdout, p.stderr.decode("utf-8", "replace"), dt


def ffbin(d, name):
    return d.rstrip("\\/") + "/" + name + ".exe"


# ---------------------------------------------------------------------------------------------------------------------------------------------
def make_synth(ff, outdir):
    os.makedirs(outdir, exist_ok=True)
    ffm = ffbin(ff, "ffmpeg")
    for bf in (0, 2):
        out = os.path.join(outdir, "synth_bf%d.mp4" % bf)
        if os.path.exists(out):
            print("exists, kept:", out)
            continue
        cmd = [ffm, "-hide_banner", "-v", "error", "-y",
               "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=40",
               "-f", "lavfi", "-i", "anoisesrc=d=40:c=white:r=48000:seed=11:a=0.5",
               "-f", "lavfi", "-i", "anoisesrc=d=40:c=pink:r=48000:seed=22:a=0.5",
               "-filter_complex",
               "[0:v]noise=alls=10:allf=t,format=yuv420p[v];"
               "[1:a]volume='if(lt(mod(t,1.5),0.9),1,0)':eval=frame,aformat=channel_layouts=stereo[a1];"
               "[2:a]volume='if(lt(mod(t,2.3),1.1),1,0)':eval=frame,aformat=channel_layouts=stereo[a2]",
               "-map", "[v]", "-map", "[a1]", "-map", "[a2]",
               "-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "24", "-b:v", "0", "-maxrate", "30M", "-bufsize", "60M",
               "-g", "60", "-bf", str(bf), "-profile:v", "high", "-pix_fmt", "yuv420p",
               "-c:a", "aac", "-b:a", "160k", "-ar", "48000", "-movflags", "+faststart", out]
        run(cmd)
        print("made", out)


# ---------------------------------------------------------------------------------------------------------------------------------------------
def parse_ranges(text):
    out = []
    for part in text.split(","):
        a, b = part.split("-")
        out.append((float(a) / 1000.0, float(b) / 1000.0))
    return out


class Src:
    """A scanned source: presentation-ordered frame times, safe IDR frame indexes, stream parameters."""

    def __init__(self, ff, path):
        self.ff, self.path = ff, path
        self.info = gop.scan(ff, path)
        v = self.info["video"]
        self.pres = sorted(self.info["_frames_pts"])
        self.n = len(self.pres)
        num, den = [int(x) for x in v["avg_frame_rate"].split("/")]
        self.fps = num / den
        self.dt = 1.0 / self.fps
        self.safe_idx = sorted({bisect.bisect_left(self.pres, p - 1e-6) for p in self.info["_safe_pts"]})
        self.v = v
        self.audio = self.info["audio_tracks"]

    def time_of(self, idx):
        """Presentation time of frame `idx`; the index one past the last frame is the end of the video."""
        return self.pres[idx] if idx < self.n else self.pres[-1] + self.dt

    def frame_at_or_after(self, t):
        return bisect.bisect_left(self.pres, t - 1e-6)


def plan_ranges(src, ranges, allow_open_gop=False):
    """-> list of segments (kind, x, y) in frame indexes of the source, plus counters."""
    segs, copied, encoded = [], 0, 0
    for a, b in ranges:
        fa, fb = src.frame_at_or_after(a), src.frame_at_or_after(b)
        if fb <= fa:
            raise ValueError("empty range")
        k1 = next((k for k in src.safe_idx if k >= fa), None)
        k2 = max((k for k in src.safe_idx if k <= fb), default=None)
        if not src.safe_idx and not allow_open_gop:
            # no safe access point at all (open GOP or no IDR): copying is not safe
            segs.append(("encode", fa, fb, "no-safe-point"))
            encoded += fb - fa
            continue
        if k1 is None or k2 is None or k1 >= k2:
            segs.append(("encode", fa, fb, "no-whole-gop-inside"))
            encoded += fb - fa
            continue
        if fa < k1:
            segs.append(("encode", fa, k1, "head"))
            encoded += k1 - fa
        segs.append(("copy", k1, k2, "interior"))
        copied += k2 - k1
        if k2 < fb:
            segs.append(("encode", k2, fb, "tail"))
            encoded += fb - k2
    return segs, copied, encoded


def level_text(level):
    return "%d.%d" % (level // 10, level % 10) if level else "auto"


def sps_fields(ff, path, seconds=0.5):
    """Decoder-relevant fields of the FIRST sequence parameter set, from ffmpeg's trace_headers (read-only)."""
    _, _, err, _ = run([ffbin(ff, "ffmpeg"), "-hide_banner", "-nostdin", "-i", path, "-map", "0:v:0", "-c", "copy", "-bsf:v", "trace_headers", "-t", str(seconds), "-f", "null", "-"], check=False)
    want = ["profile_idc", "constraint_set", "level_idc", "chroma_format_idc", "bit_depth_luma_minus8", "log2_max_frame_num_minus4", "pic_order_cnt_type",
            "log2_max_pic_order_cnt_lsb_minus4", "max_num_ref_frames", "gaps_in_frame_num_allowed_flag", "pic_width_in_mbs_minus1", "pic_height_in_map_units_minus1",
            "frame_mbs_only_flag", "direct_8x8_inference_flag", "frame_cropping_flag", "frame_crop_bottom_offset", "vui_parameters_present_flag", "aspect_ratio_info_present_flag",
            "video_signal_type_present_flag", "video_full_range_flag", "colour_primaries", "transfer_characteristics", "matrix_coefficients", "timing_info_present_flag",
            "num_units_in_tick", "time_scale", "fixed_frame_rate_flag", "bitstream_restriction_flag", "max_num_reorder_frames", "max_dec_frame_buffering"]
    vals = {}
    in_sps = False
    for line in err.splitlines():
        if "Sequence Parameter Set" in line:
            if vals:
                break
            in_sps = True
            continue
        if "Picture Parameter Set" in line and vals:
            break
        if not in_sps:
            continue
        m = re.search(r"\]\s+\d+\s+(\w+)\s+[01 ]*=\s*(-?\d+)", line)   # "] <bit position> <name> <bits> = <value>"
        if m and m.group(1) in want and m.group(1) not in vals:
            vals[m.group(1)] = int(m.group(2))
    return vals


# decoder-critical subset: any difference means the segments cannot be joined without risking a decoder reset (the PoC refuses; it never rewrites headers)
CRITICAL = ["profile_idc", "level_idc", "chroma_format_idc", "bit_depth_luma_minus8", "log2_max_frame_num_minus4", "pic_order_cnt_type", "log2_max_pic_order_cnt_lsb_minus4",
            "max_num_ref_frames", "pic_width_in_mbs_minus1", "pic_height_in_map_units_minus1", "frame_mbs_only_flag", "direct_8x8_inference_flag", "frame_cropping_flag",
            "frame_crop_bottom_offset", "video_full_range_flag", "colour_primaries", "transfer_characteristics", "matrix_coefficients"]


def encode_args(src, cq, bf=None, profile=None, level=None):
    v = src.v
    prof = profile or {"Constrained Baseline": "baseline", "Baseline": "baseline", "Main": "main", "High": "high"}.get(v["profile"], "high")
    b = (2 if src.info["b_frames_present"] else 0) if bf is None else bf
    lvl = level if level is not None else v.get("level")
    # NVENC refuses a rate above the limit of the level that is written to the SPS (found in the first dev run: "Invalid Level"); MaxBR of the level
    # (kbit/s, ISO/IEC 14496-10 Table A-1), x1.25 for High. A source that EXCEEDS its own declared level (a recorder that writes level 4.0 at 89 Mb/s) therefore
    # gets edges below its real bitrate when the level is matched - recorded as a finding, not hidden.
    max_br = {30: 10000, 31: 14000, 32: 20000, 40: 20000, 41: 50000, 42: 50000, 50: 135000, 51: 240000, 52: 240000}.get(int(lvl or 0))
    rate = "100M" if not max_br else "%dk" % int(max_br * (1.25 if prof == "high" else 1.0))
    buf = "200M" if not max_br else "%dk" % int(2 * max_br * (1.25 if prof == "high" else 1.0))
    args = ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", str(cq), "-b:v", "0", "-maxrate", rate, "-bufsize", buf,
            "-profile:v", prof, "-bf", str(b), "-g", "1000", "-forced-idr", "1", "-pix_fmt", "yuv420p", "-fps_mode", "passthrough"]
    lv = level_text(level if level is not None else v.get("level"))
    if lv != "auto":
        args += ["-level", lv]
    return args


def smart_render(ff, srcpath, outpath, ranges, work, cq=14, refuse_open_gop=False, edge_overrides=None, cancel_after_s=None):
    t_all = time.time()
    ffm = ffbin(ff, "ffmpeg")
    os.makedirs(work, exist_ok=True)
    rep = {"stages_s": {}, "segments": []}
    t0 = time.time()
    src = Src(ff, srcpath)
    rep["stages_s"]["scan"] = round(time.time() - t0, 2)
    if refuse_open_gop and src.info["key_with_leading_pictures"] > 0:
        raise RuntimeError("REFUSED: the source has key frames with leading pictures (open GOP): no safe copy point")
    segs, copied, encoded = plan_ranges(src, ranges)
    rep["frames_copied"], rep["frames_encoded"] = copied, encoded
    tmp = outpath + ".partial"
    for f in (tmp,):
        if os.path.exists(f):
            os.remove(f)
    seg_files = []
    t_enc = t_copy = 0.0
    kw = edge_overrides or {}
    def cancelled():
        if cancel_after_s is not None and time.time() - t_all > cancel_after_s:
            for f in (tmp,):
                if os.path.exists(f):
                    os.remove(f)
            raise RuntimeError("CANCELLED: no output was published")
    for i, (kind, x, y, why) in enumerate(segs):
        cancelled()
        sf = os.path.join(work, "seg%02d.ts" % i)
        T = src.pres[x] - 0.25 * src.dt if kind == "encode" else src.pres[x] + 0.0005
        cmd = [ffm, "-hide_banner", "-v", "error", "-y", "-ss", "%.6f" % T, "-i", srcpath, "-map", "0:v:0", "-an", "-frames:v", str(y - x)]
        cmd += (encode_args(src, cq, **kw) if kind == "encode" else ["-c", "copy"]) + ["-f", "mpegts", sf]
        _, _, _, dt = run(cmd)
        if kind == "encode":
            t_enc += dt
        else:
            t_copy += dt
        seg_files.append(sf)
        rep["segments"].append({"kind": kind, "frames": y - x, "why": why, "seconds": round(dt, 2)})
    rep["stages_s"]["encode_edges"], rep["stages_s"]["copy_interior"] = round(t_enc, 2), round(t_copy, 2)
    # compatibility gate: every encoded segment must carry the decoder-critical parameters of the source (the PoC never rewrites a parameter set)
    t0 = time.time()
    ref = sps_fields(ff, srcpath)
    diffs = {}
    for sf, (kind, *_r) in zip(seg_files, segs):
        if kind != "encode":
            continue
        cur = sps_fields(ff, sf)
        d = {k: (ref.get(k), cur.get(k)) for k in CRITICAL if ref.get(k) != cur.get(k)}
        if d:
            diffs[os.path.basename(sf)] = d
    rep["stages_s"]["compat_check"] = round(time.time() - t0, 2)
    rep["sps_differences"] = diffs
    if diffs and copied > 0:
        raise RuntimeError("REFUSED: the re-encoded segments differ from the copied source in decoder-critical SPS fields: %s" % json.dumps(diffs))
    # audio: one encode of the concatenated spans per track
    t0 = time.time()
    ac = []
    na = len(src.audio)
    audio_out = os.path.join(work, "audio.mp4")
    if na:
        parts = []
        spans = [(src.time_of(src.frame_at_or_after(a)), src.time_of(src.frame_at_or_after(b))) for a, b in ranges]
        for k in range(na):
            for j, (sa, sb) in enumerate(spans):
                parts.append("[0:a:%d]atrim=start=%.6f:end=%.6f,asetpts=PTS-STARTPTS[t%d_%d]" % (k, sa, sb, k, j))
            parts.append("%sconcat=n=%d:v=0:a=1[a%d]" % ("".join("[t%d_%d]" % (k, j) for j in range(len(spans))), len(spans), k))
        cmd = [ffm, "-hide_banner", "-v", "error", "-y", "-i", srcpath, "-filter_complex", ";".join(parts)]
        for k in range(na):
            br = int(src.audio[k].get("bit_rate") or 160000)
            cmd += ["-map", "[a%d]" % k, "-c:a:%d" % k, "aac", "-b:a:%d" % k, str(max(96000, min(320000, br)))]
        cmd += ["-ar", "48000", audio_out]
        run(cmd)
        ac = ["-i", audio_out, "-map", "1:a"]
    rep["stages_s"]["audio_encode"] = round(time.time() - t0, 2)
    # join + mux
    t0 = time.time()
    lst = os.path.join(work, "list.txt")
    with open(lst, "w", encoding="utf-8") as fh:
        # every part's exact length is stated (frames / fps): without it the concat demuxer estimates the length from the part's time stamps, which with
        # B-frames is one reorder delay off and produced a duplicated time stamp and a repeated DTS at the join (found by the first official run, scenario B)
        for sf, (kind, x, y, _why) in zip(seg_files, segs):
            fh.write("file '%s'\n" % sf.replace("\\", "/"))
            fh.write("duration %.9f" % ((y - x) / src.fps) + chr(10))
    cmd = [ffm, "-hide_banner", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", lst] + ac + ["-map", "0:v:0", "-c", "copy", "-movflags", "+faststart", "-f", "mp4", tmp]
    run(cmd)
    rep["stages_s"]["join_mux"] = round(time.time() - t0, 2)
    rep["stages_s"]["total_without_verification"] = round(time.time() - t_all, 2)
    cancelled()
    os.replace(tmp, outpath)
    rep["output_bytes"] = os.path.getsize(outpath)
    rep["source_params"] = {"profile": src.v["profile"], "level": src.v["level"], "b_frames": src.info["b_frames_present"], "fps": src.fps}
    return rep


# ---------------------------------------------------------------------------------------------------------------------------------------------
def ffprobe_json(ff, path, entries):
    _, out, _, _ = run([ffbin(ff, "ffprobe"), "-v", "error", "-of", "json"] + entries + [path])
    return json.loads(out)


def framemd5(ff, path, start_s=None, frames=None):
    cmd = [ffbin(ff, "ffmpeg"), "-hide_banner", "-v", "error", "-nostdin"]
    if start_s is not None:
        cmd += ["-ss", "%.6f" % start_s]
    cmd += ["-i", path, "-map", "0:v:0"]
    if frames:
        cmd += ["-frames:v", str(frames)]
    cmd += ["-f", "framemd5", "-"]
    _, out, err, _ = run(cmd, check=False)
    rows = []
    for ln in out.decode().splitlines():
        if ln.startswith("#") or not ln.strip():
            continue
        p = [x.strip() for x in ln.split(",")]
        rows.append((float(p[2]), p[5]))
    return sorted(rows), err


def psnr_segment(ff, srcpath, outpath, sx, sy, ox, oy):
    """Mean and minimum PSNR (average over planes) of source frames [sx, sy) against output frames [ox, oy), aligned by position."""
    stat = os.path.join(os.path.dirname(outpath), "psnr.tmp.log")
    flt = ("[0:v]trim=start_frame=%d:end_frame=%d,setpts=PTS-STARTPTS[a];[1:v]trim=start_frame=%d:end_frame=%d,setpts=PTS-STARTPTS[b];[a][b]psnr=stats_file=%s" %
           (sx, sy, ox, oy, os.path.basename(stat)))
    run([ffbin(ff, "ffmpeg"), "-hide_banner", "-v", "error", "-nostdin", "-i", srcpath, "-i", outpath, "-filter_complex", flt, "-f", "null", "-"], cwd=os.path.dirname(stat))
    vals = []
    for ln in open(stat, encoding="utf-8"):
        m = re.search(r"psnr_avg:(\S+)", ln)
        if m:
            vals.append(100.0 if m.group(1) == "inf" else float(m.group(1)))
    os.remove(stat)
    return (sum(vals) / len(vals), min(vals), len(vals)) if vals else (None, None, 0)


def verify(ff, srcpath, outpath, ranges, work=None, psnr_min=45.0, sync_tol_ms=2.0, src=None):
    """The registered criteria. Returns (list of {id, status, detail}, overall). Independent of the producer: only the source, the result and the ranges."""
    src = src or Src(ff, srcpath)
    res = []

    def add(i, ok, detail):
        res.append({"id": i, "status": "PASS" if ok else "FAIL", "detail": detail})

    segs, copied, encoded = plan_ranges(src, ranges)
    expected = sum(src.frame_at_or_after(b) - src.frame_at_or_after(a) for a, b in ranges)
    # V1 decode without a single error message
    rc, _, err, _ = run([ffbin(ff, "ffmpeg"), "-hide_banner", "-v", "error", "-nostdin", "-i", outpath, "-f", "null", "-"], check=False)
    add("V1 full decode without errors", rc == 0 and not err.strip(), "rc=%d, stderr bytes=%d" % (rc, len(err.strip())))
    # V2 frame count and order
    try:
        out = Src(ff, outpath)
    except Exception as e:  # unreadable / truncated result
        add("V2 result is readable", False, "cannot be analysed: %s" % str(e)[:120])
        return res, "FAIL", {"expected_frames": expected, "frames_copied": copied, "frames_encoded": encoded}
    add("V2 frame count", out.n == expected, "expected %d, found %d" % (expected, out.n))
    grid_ok = out.n > 1 and all(abs((out.pres[i + 1] - out.pres[i]) - src.dt) < 2e-6 for i in range(out.n - 1)) and out.pres[0] >= -1e-6
    add("V3 presentation time grid (constant frame duration, ascending, no gap)", grid_ok, "first %.6f s; frame duration %.6f s" % (out.pres[0] if out.n else -1, src.dt))
    # V4 copied interior identical after decoding; V5 edges PSNR
    pos = 0
    interior_ok, interior_n, psnrs = True, 0, []
    out_md5 = None
    for a, b in ranges:
        fa, fb = src.frame_at_or_after(a), src.frame_at_or_after(b)
        sub, _, _ = plan_ranges(src, [(a, b)])
        for kind, x, y, why in sub:
            n = y - x
            if kind == "copy":
                if out_md5 is None:
                    out_md5, _ = framemd5(ff, outpath)
                src_md5, _ = framemd5(ff, srcpath, start_s=src.pres[x] - 0.25 * src.dt, frames=n)
                same = [out_md5[pos + i][1] for i in range(n)] == [r[1] for r in src_md5[:n]] if pos + n <= len(out_md5) and len(src_md5) >= n else False
                interior_ok &= same
                interior_n += n
            else:
                m, mn, cnt = psnr_segment(ff, srcpath, outpath, x, y, pos, pos + n)
                psnrs.append((why, n, m, mn))
            pos += n
    add("V4 copied interior: decoded frames identical to the source", interior_ok if interior_n else True, "%d frames compared (md5 of every decoded frame)" % interior_n)
    worst = min((p[2] for p in psnrs if p[2] is not None), default=None)
    add("V5 re-encoded edges: mean PSNR >= %.0f dB (average of the Y, U, V PSNR per frame; per segment mean, worst segment decides)" % psnr_min,
        (not psnrs and worst is None) or (worst is not None and worst >= psnr_min and all(p[2] is not None for p in psnrs)),
        "; ".join("%s %df mean %s min %s" % (w, n, "n/a" if m is None else "%.1f" % m, "n/a" if mn is None else "%.1f" % mn) for w, n, m, mn in psnrs) or "no re-encoded frames")
    # V6 audio: tracks kept, parameters, position (cross-correlation against the source at 8 kHz, tolerance sync_tol_ms), silence kept
    na = len(src.audio)
    oa = out.audio
    add("V6 all audio tracks kept with the source parameters", len(oa) == na and all(o["sample_rate"] == s["sample_rate"] and o["channels"] == s["channels"] and o["codec"] == s["codec"] for o, s in zip(oa, src.audio)),
        "source %d tracks, result %d tracks" % (na, len(oa)))
    sig = os.path.join(HERE, "task018-signal.py")
    worst_lag, worst_name, inconclusive, measured = 0.0, "", 0, 0
    if na and len(oa) == na:
        for k in range(na):
            pairs, o = [], 0.0
            for a, b in ranges:
                sa, sb = src.time_of(src.frame_at_or_after(a)), src.time_of(src.frame_at_or_after(b))
                d = sb - sa
                w = 2.0
                t = 0.0
                while t + 1.0 <= d:
                    pairs.append("%.4f:%.4f:%.2f" % (sa + t, o + t, min(w, d - t)))
                    t += 2.0
                o += d
            _, jout, _, _ = run([sys.executable, "-X", "utf8", "-I", sig, "sync", "--ffmpeg", ffbin(ff, "ffmpeg"), "--a", srcpath, "--b", outpath, "--stream", str(k), "--pairs"] + pairs, check=False)
            try:
                j = json.loads(jout)
            except ValueError:
                add("V7 audio position track %d" % k, False, "sync tool produced no result")
                continue
            for p in j["pairs"]:
                if p["verdict"] == "MEASURED":
                    measured += 1
                    if abs(p["delay_ms"]) > abs(worst_lag):
                        worst_lag, worst_name = p["delay_ms"], "track %d window %.1f s" % (k, p["a_start_s"])
                else:
                    inconclusive += 1
        add("V7 audio position: every measurable window within +-%.1f ms of the expected position (cross-correlation, 8 kHz: 0.125 ms steps)" % sync_tol_ms,
            measured > 0 and abs(worst_lag) <= sync_tol_ms, "%d windows measured, %d silent/inconclusive; worst delay %.3f ms (%s)" % (measured, inconclusive, worst_lag, worst_name))
    # V8: A/V start alignment in the result (the range start maps both streams to the same instant)
    if na and len(oa) == na:
        vstart, astart = float(out.v.get("start_time") or 0), float(oa[0].get("start_time") or 0)
        add("V8 A/V start alignment (|video start - audio start| <= half a frame)", abs(vstart - astart) <= 0.5 * src.dt + 1e-6, "video start %.4f s, audio start %.4f s" % (vstart, astart))
    overall = "PASS" if all(r["status"] == "PASS" for r in res) else "FAIL"
    return res, overall, {"expected_frames": expected, "frames_copied": copied, "frames_encoded": encoded}


# ---------------------------------------------------------------------------------------------------------------------------------------------
def negative(ff, srcpath, good, ranges, work):
    """SMART-NEG-01: every broken result must be rejected by the verifier, by the check that targets its defect class (the control is EFFECTIVE)."""
    os.makedirs(work, exist_ok=True)
    ffm = ffbin(ff, "ffmpeg")
    src = Src(ff, srcpath)
    cases = []

    def broken(name, builder, expect_check):
        path = os.path.join(work, name + ".mp4")
        try:
            builder(path)
        except Exception as e:
            cases.append({"id": name, "expected_check": expect_check, "status": "FAIL", "detail": "could not build the broken file: %s" % str(e)[:160]})
            return
        res, overall, _ = verify(ff, srcpath, path, ranges, src=src)
        failed = [r["id"].split(" ")[0] for r in res if r["status"] == "FAIL"]
        eff = bool(failed) if expect_check == "ANY" else expect_check in failed
        cases.append({"id": name, "expected_check": expect_check, "observed_failing_checks": failed, "status": "PASS" if eff else "FAIL",
                      "detail": "control effective: the verifier rejected the broken result" if eff else "NOT DETECTED by %s" % expect_check})

    base = [ffm, "-hide_banner", "-v", "error", "-y"]
    # frame lost in the copied interior (one packet dropped)
    broken("NEG-frame-loss", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "noise=drop='eq(n,45)'", o]), "V2")
    # one audio track lost
    broken("NEG-audio-track-lost", lambda o: run(base + ["-i", good, "-map", "0:v", "-map", "0:a:0", "-c", "copy", o]), "V6")
    # the historical defect class (D-093: audio 21-23 ms late) and smaller shifts
    for ms in (22, 5):
        broken("NEG-audio-shift-%dms" % ms, lambda o, ms=ms: run(base + ["-i", good, "-filter_complex", "[0:a:0]adelay=%d:all=1[a0]" % ms, "-map", "0:v", "-map", "[a0]", "-map", "0:a:1", "-c:v", "copy",
                                                                       "-c:a:0", "aac", "-b:a:0", "160k", "-c:a:1", "copy", o]), "V7")
    # a video timeline shifted against the audio (whole video 100 ms late): the PTS grid stays regular, only the A/V alignment shows it
    broken("NEG-video-shift-100ms", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "setts=ts=TS+0.1/TB", o]), "V8")
    # truncated file
    def trunc(o):
        data = open(good, "rb").read()
        open(o, "wb").write(data[: int(len(data) * 0.7)])
    broken("NEG-truncated", trunc, "V2")
    # damaged payload in the middle of the file
    def damage(o):
        data = bytearray(open(good, "rb").read())
        mid = len(data) // 2
        for i in range(mid, mid + 4096):
            data[i] = (data[i] * 31 + 7) & 0xFF
        open(o, "wb").write(bytes(data))
    broken("NEG-damaged-payload", damage, "ANY")
    # a duplicated presentation time stamp (the defect class found at a join with B-frames by the first official run)
    broken("NEG-duplicate-pts", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "setts=pts='if(eq(N,100),PTS-DURATION,PTS)'", o]), "V3")
    # refusals of the producer (no output may be published)
    def refuses(name, fn, needle):
        out = os.path.join(work, name + ".mp4")
        if os.path.exists(out):
            os.remove(out)
        try:
            fn(out)
            cases.append({"id": name, "expected_check": "producer refuses", "status": "FAIL", "detail": "the producer did NOT refuse"})
        except RuntimeError as e:
            ok = needle in str(e) and not os.path.exists(out)
            cases.append({"id": name, "expected_check": "producer refuses", "status": "PASS" if ok else "FAIL", "detail": str(e)[:200] + ("" if ok else " [wrong reason or a file was published]")})
    # cancellation in the middle of the work: no file may be published and no partial file may remain
    def cancel_case(o):
        smart_render(ff, srcpath, o, ranges, os.path.join(work, "w_cancel"), cancel_after_s=1.6)
    refuses("NEG-cancel", cancel_case, "CANCELLED")
    if os.path.exists(os.path.join(work, "NEG-cancel.mp4.partial")):
        cases[-1].update({"status": "FAIL", "detail": "a partial file remained after the cancellation"})
    # an open-GOP source (leading pictures after the key frames) must be refused when the caller demands safe points only
    og = os.environ.get("TASK020_OPEN_GOP_SOURCE")  # fallback; the command line (--open-gop-source) sets it in main()
    if og and os.path.exists(og):
        refuses("NEG-open-gop-source", lambda o: smart_render(ff, og, o, [(2.0, 6.0)], os.path.join(work, "w_og"), refuse_open_gop=True), "REFUSED")
    else:
        cases.append({"id": "NEG-open-gop-source", "expected_check": "producer refuses", "status": "NOT RUN", "detail": "TASK020_OPEN_GOP_SOURCE not set"})
    if src.info["b_frames_present"]:
        refuses("NEG-incompatible-edge-parameters",
                lambda o: smart_render(ff, srcpath, o, ranges, os.path.join(work, "w_sps"), edge_overrides={"profile": "baseline", "bf": 0}), "decoder-critical SPS")
    else:
        refuses("NEG-incompatible-edge-parameters",
                lambda o: smart_render(ff, srcpath, o, ranges, os.path.join(work, "w_sps"), edge_overrides={"profile": "high", "bf": 2, "level": 51}), "decoder-critical SPS")
    return {"all_controls_effective": all(c["status"] == "PASS" for c in cases), "not_run": [c["id"] for c in cases if c["status"] == "NOT RUN"], "cases": cases}


# ---------------------------------------------------------------------------------------------------------------------------------------------
def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("make-synth", "smart", "verify", "negative"):
        p = sub.add_parser(name)
        p.add_argument("--ffmpeg-dir", required=True)
        p.add_argument("--out-dir")
        p.add_argument("--src")
        p.add_argument("--out")
        p.add_argument("--good")
        p.add_argument("--ranges")
        p.add_argument("--work")
        p.add_argument("--report")
        p.add_argument("--cq", type=int, default=14)
        p.add_argument("--refuse-open-gop", action="store_true")
        p.add_argument("--open-gop-source")
    a = ap.parse_args()
    for k in ("src", "out", "work", "good", "report", "out_dir", "ffmpeg_dir"):
        if getattr(a, k, None):
            setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    if a.cmd == "make-synth":
        make_synth(a.ffmpeg_dir, a.out_dir)
        return 0
    ranges = parse_ranges(a.ranges) if a.ranges else []
    if a.cmd == "smart":
        rep = smart_render(a.ffmpeg_dir, a.src, a.out, ranges, a.work or (a.out + ".work"), cq=a.cq, refuse_open_gop=a.refuse_open_gop)
        print(json.dumps(rep, indent=1))
        if a.report:
            json.dump(rep, open(a.report, "w", encoding="utf-8"), indent=1)
        return 0
    if a.cmd == "verify":
        res, overall, facts = verify(a.ffmpeg_dir, a.src, a.out, ranges)
        doc = {"overall": overall, "facts": facts, "checks": res}
        print(json.dumps(doc, indent=1))
        if a.report:
            json.dump(doc, open(a.report, "w", encoding="utf-8"), indent=1)
        return 0 if overall == "PASS" else 1
    if a.cmd == "negative":
        if a.open_gop_source:
            os.environ["TASK020_OPEN_GOP_SOURCE"] = os.path.abspath(a.open_gop_source)
        doc = negative(a.ffmpeg_dir, a.src, a.good, ranges, a.work)
        print(json.dumps(doc, indent=1))
        if a.report:
            json.dump(doc, open(a.report, "w", encoding="utf-8"), indent=1)
        return 0 if doc["all_controls_effective"] else 1
    return 2


if __name__ == "__main__":
    sys.exit(main())
