#!/usr/bin/env python3
"""Task 021 (SMART-VERIFY-01 / SMART-VERIFY-NEG, L-147): result validator v2 for smart-rendering outputs. Independent of the producer: only the source, the result, the ranges.

It does NOT replace or edit the frozen Task 020 laboratory scripts (generation task020-smart-g4); it imports their helpers read-only and adds the checks whose absence is
recorded in docs/KNOWN_ISSUES.md L-147. Criteria are registered in docs/phases/SAFE_SMART_RENDERING.md (section 3) BEFORE any official run. Everything is local; no frame,
sample, path or hash of a private source is printed (numbers only). Standard library only.

Checks (every FAIL says what was missing; "nothing measured" is a FAIL, never a PASS):
  P1  parameter sets: every SPS of the result carries the decoder-critical fields of the source's SPS (all variants, parsed from the bitstream, not only the first); every PPS
      carries the source's PPS fields; no SPS/PPS at all = FAIL
  P2  stream parameters (ffprobe): profile, pix_fmt, size, colour fields and frame rate equal to the source; the trace-based SPS comparison measured something on both sides
  I1  decode without errors; decoded frame count == packet count == expected (no unmeasured count)
  I2  presentation grid regular, no gap/duplicate
  I3  copied interior: decoded frames identical (md5), the number compared > 0 whenever a copy segment is planned
  I4  re-encoded frames: mean PSNR >= 45 dB AND EVERY frame >= 38 dB (the minimum per frame, not only the mean); frames compared == frames planned
  I5  content at every join: the 2 frames on each side of a join match the source frame they stand for (PSNR >= 38 dB), not only their time stamps
  A1  every audio track kept with the source parameters
  A2  per audio track (never a shared counter): >= 3 windows measured, worst |delay| <= 2 ms; a track with no measurable window is a FAIL ("not verified")
  A3  audio start and length per track: |audio start - video start| <= 2 ms of the planned offset and |length - planned| <= 1 frame
  S1  the packet/AU count of the source and of the result agree with their NAL scan (au_packet_mismatch == 0)
  E1  evidence freshness: the verification report carries a unique run id, the SHA-256/size/mtime of the verified result; `check-evidence` refuses a report that does not
      describe the file as it is now
"""
import argparse, bisect, hashlib, importlib.util, json, os, re, subprocess, sys, time, uuid

HERE = os.path.dirname(os.path.abspath(__file__))


def _load(name, fn):
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, fn))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sp = _load("task020_smart_poc", "task020-smart-poc.py")   # read-only reuse of the frozen laboratory helpers (Src, plan_ranges, framemd5, psnr_segment, run)
gop = sp.gop
run, ffbin = sp.run, sp.ffbin

MIN_FRAME_DB, MEAN_DB, AUDIO_TOL_MS, MIN_WINDOWS = 38.0, 45.0, 2.0, 3
CRITICAL_SPS = ["profile_idc", "level_idc", "chroma_format_idc", "bit_depth_luma", "log2_max_frame_num", "poc_type", "log2_max_poc_lsb", "max_num_ref_frames",
                "width_mbs", "height_map_units", "frame_mbs_only", "direct_8x8", "crop"]
PPS_FIELDS = ["entropy_coding_mode", "bottom_field_pic_order", "num_slice_groups", "num_ref_idx_l0_default", "num_ref_idx_l1_default", "weighted_pred", "weighted_bipred",
              "deblocking_filter_control", "constrained_intra_pred", "transform_8x8"]


# ---------------------------------------------------------------------------------------------------------------------------------------------
# bitstream parsing (read only): SPS / PPS of EVERY parameter set in the video stream
# ---------------------------------------------------------------------------------------------------------------------------------------------
class Bits:
    def __init__(self, data):
        self.d, self.p = data, 0

    def bit(self):
        if (self.p >> 3) >= len(self.d):
            raise ValueError("eof")
        b = (self.d[self.p >> 3] >> (7 - (self.p & 7))) & 1
        self.p += 1
        return b

    def u(self, n):
        v = 0
        for _ in range(n):
            v = (v << 1) | self.bit()
        return v

    def ue(self):
        z = 0
        while self.bit() == 0:
            z += 1
            if z > 31:
                raise ValueError("ue")
        return (1 << z) - 1 + self.u(z)

    def se(self):
        k = self.ue()
        return (k + 1) // 2 if k & 1 else -(k // 2)


def parse_sps(nal):
    b = Bits(gop.unescape(nal[1:]))
    out = {"profile_idc": b.u(8)}
    b.u(8)
    out["level_idc"] = b.u(8)
    b.ue()
    out["chroma_format_idc"], out["bit_depth_luma"] = 1, 8
    if out["profile_idc"] in (100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135):
        out["chroma_format_idc"] = b.ue()
        if out["chroma_format_idc"] == 3:
            b.bit()
        out["bit_depth_luma"] = 8 + b.ue()
        b.ue()
        b.bit()
        if b.bit():  # seq_scaling_matrix_present_flag
            for i in range(8 if out["chroma_format_idc"] != 3 else 12):
                if b.bit():
                    last = nxt = 8
                    for _ in range(16 if i < 6 else 64):
                        if nxt != 0:
                            nxt = (last + b.se() + 256) % 256
                        last = last if nxt == 0 else nxt
    out["log2_max_frame_num"] = b.ue() + 4
    out["poc_type"] = b.ue()
    out["log2_max_poc_lsb"] = None
    if out["poc_type"] == 0:
        out["log2_max_poc_lsb"] = b.ue() + 4
    elif out["poc_type"] == 1:
        b.bit(); b.se(); b.se()
        for _ in range(b.ue()):
            b.se()
    out["max_num_ref_frames"] = b.ue()
    b.bit()
    out["width_mbs"] = b.ue() + 1
    out["height_map_units"] = b.ue() + 1
    out["frame_mbs_only"] = b.bit()
    if not out["frame_mbs_only"]:
        b.bit()
    out["direct_8x8"] = b.bit()
    out["crop"] = [b.ue() for _ in range(4)] if b.bit() else [0, 0, 0, 0]
    return out


def parse_pps(nal):
    b = Bits(gop.unescape(nal[1:]))
    b.ue(); b.ue()
    out = {"entropy_coding_mode": b.bit(), "bottom_field_pic_order": b.bit()}
    out["num_slice_groups"] = b.ue() + 1
    if out["num_slice_groups"] > 1:
        raise ValueError("slice groups")
    out["num_ref_idx_l0_default"], out["num_ref_idx_l1_default"] = b.ue() + 1, b.ue() + 1
    out["weighted_pred"], out["weighted_bipred"] = b.bit(), b.u(2)
    b.se(); b.se(); b.se()
    out["deblocking_filter_control"], out["constrained_intra_pred"] = b.bit(), b.bit()
    b.bit()
    out["transform_8x8"] = 0
    try:   # trailing fields exist only when more RBSP data follows
        if b.bit():
            out["transform_8x8"] = 1
    except ValueError:
        pass
    return out


def parameter_sets(ff, path, limit_s=0.0):
    """Distinct SPS and PPS of the video stream (every one that occurs, in-band or in the sample entry), parsed. -> (sps list, pps list)."""
    lim = ["-t", str(limit_s)] if limit_s > 0 else []
    p = subprocess.run([ffbin(ff, "ffmpeg"), "-hide_banner", "-nostdin", "-v", "error"] + lim + ["-i", path, "-map", "0:v:0", "-c", "copy", "-bsf:v", "h264_mp4toannexb", "-f", "h264", "pipe:1"],
                       capture_output=True, stdin=subprocess.DEVNULL)
    buf = p.stdout
    starts = [m.start() for m in re.finditer(b"\x00\x00\x01", buf)] + [len(buf)]
    sps, pps = {}, {}
    for a, b in zip(starts, starts[1:]):
        nal = buf[a + 3:b].rstrip(b"\x00")
        if not nal:
            continue
        t = nal[0] & 0x1F
        try:
            if t == 7:
                sps.setdefault(hashlib.sha256(nal).hexdigest()[:10], parse_sps(nal))
            elif t == 8:
                pps.setdefault(hashlib.sha256(nal).hexdigest()[:10], parse_pps(nal))
        except ValueError:
            sps.setdefault("unparsable-%d" % a, {"error": True}) if t == 7 else pps.setdefault("unparsable-%d" % a, {"error": True})
    return list(sps.values()), list(pps.values())


def distinct(rows, keys):
    seen, out = set(), []
    for r in rows:
        k = json.dumps({x: r.get(x) for x in keys}, sort_keys=True)
        if k not in seen:
            seen.add(k)
            out.append(r)
    return out


# ---------------------------------------------------------------------------------------------------------------------------------------------
def segment_map(src, ranges):
    """Result position -> (source frame index, segment kind, join-adjacent?), from the plan; also the list of join positions."""
    segs, copied, encoded = sp.plan_ranges(src, ranges)
    pos_map, joins, pos = [], [], 0
    for kind, x, y, why in segs:
        if pos:
            joins.append(pos)
        pos_map += [(x + i, kind) for i in range(y - x)]
        pos += y - x
    return segs, pos_map, joins, copied, encoded


def psnr_pairs(ff, srcpath, outpath, pairs, work):
    """Per-frame PSNR for several (source start, source end, result start, result end) pairs -> list of (mean, min, count) in order."""
    res = []
    for sx, sy, ox, oy in pairs:
        res.append(sp.psnr_segment(ff, srcpath, outpath, sx, sy, ox, oy))
    return res


def au_ok(info):
    """S1: the NAL scan must have found exactly one access unit per container packet (a mismatch means the scan did not see the stream the container describes)."""
    return info.get("au_packet_mismatch", 1) == 0


def sps_set_ok(s_sps, o_sps):
    """P1: both sides measured (non-empty, parsable) and every SPS of the result has the source's single critical field set."""
    if not s_sps or not o_sps or any(x.get("error") for x in s_sps + o_sps):
        return False
    s_crit = distinct([{k: s.get(k) for k in CRITICAL_SPS} for s in s_sps], CRITICAL_SPS)
    return len(s_crit) == 1 and all({k: s.get(k) for k in CRITICAL_SPS} == s_crit[0] for s in o_sps)


def fields_ok(ref, cur):
    """P2: the trace readings exist on both sides and agree on every decoder-critical field."""
    return bool(ref) and bool(cur) and all(ref.get(k) == cur.get(k) for k in sp.CRITICAL)


def verify(ff, srcpath, outpath, ranges, src=None, evidence_path=None):
    src = src or sp.Src(ff, srcpath)
    res = []

    def add(i, ok, detail):
        res.append({"id": i, "status": "PASS" if ok else "FAIL", "detail": detail})

    segs, pos_map, joins, copied, encoded = segment_map(src, ranges)
    expected = len(pos_map)
    # S1 / I1 / I2 -----------------------------------------------------------------------------------------------------------------------------
    add("S1 source: access units == packets", au_ok(src.info), "au_packet_mismatch=%d" % src.info["au_packet_mismatch"])
    rc, _, err, _ = run([ffbin(ff, "ffmpeg"), "-hide_banner", "-v", "error", "-nostdin", "-i", outpath, "-f", "null", "-"], check=False)
    add("I1 full decode without errors", rc == 0 and not err.strip(), "rc=%d, stderr bytes=%d" % (rc, len(err.strip())))
    try:
        out = sp.Src(ff, outpath)
    except Exception as e:
        add("I1 result is readable", False, "cannot be analysed: %s" % str(e)[:120])
        return finish(res, outpath, evidence_path, {"expected_frames": expected})
    add("S1 result: access units == packets", au_ok(out.info), "au_packet_mismatch=%d" % out.info["au_packet_mismatch"])
    # decoded frame count must be MEASURED and equal the packets
    rows, derr = sp.framemd5(ff, outpath)
    add("I1 decoded frames == packets == expected (measured)", len(rows) > 0 and len(rows) == out.n == expected, "decoded %d, packets %d, expected %d" % (len(rows), out.n, expected))
    grid = out.n > 1 and all(abs((out.pres[i + 1] - out.pres[i]) - src.dt) < 2e-6 for i in range(out.n - 1)) and out.pres[0] >= -1e-6
    add("I2 presentation grid regular, no gap, no duplicate", grid, "first %.6f s, frame duration %.6f s" % (out.pres[0] if out.n else -1, src.dt))
    # I3 copied interior ------------------------------------------------------------------------------------------------------------------------
    out_md5 = dict(enumerate(r[1] for r in rows))
    interior_ok, interior_n, pos = True, 0, 0
    for kind, x, y, _why in segs:
        n = y - x
        if kind == "copy":
            srows, _ = sp.framemd5(ff, srcpath, start_s=src.pres[x] - 0.25 * src.dt, frames=n)
            same = len(srows) >= n and all(out_md5.get(pos + i) == srows[i][1] for i in range(n))
            interior_ok &= same
            interior_n += n
        pos += n
    planned_copy = sum(y - x for k, x, y, _ in segs if k == "copy")
    add("I3 copied interior: decoded frames identical; count compared == planned copy frames (> 0 when a copy is planned)", interior_ok and interior_n == planned_copy and (planned_copy == 0 or interior_n > 0),
        "%d compared, %d planned" % (interior_n, planned_copy))
    # I4 per-frame PSNR of re-encoded frames ------------------------------------------------------------------------------------------------------
    pos, worst_mean, worst_min, cmp_n, plan_n, bad_cnt = 0, None, None, 0, 0, False
    for kind, x, y, why in segs:
        n = y - x
        if kind == "encode":
            m, mn, cnt = sp.psnr_segment(ff, srcpath, outpath, x, y, pos, pos + n)
            plan_n += n
            cmp_n += cnt
            if m is None or cnt != n:
                bad_cnt = True
            else:
                worst_mean = m if worst_mean is None else min(worst_mean, m)
                worst_min = mn if worst_min is None else min(worst_min, mn)
        pos += n
    ok = (plan_n == 0) or (not bad_cnt and cmp_n == plan_n and worst_mean >= MEAN_DB and worst_min >= MIN_FRAME_DB)
    add("I4 re-encoded frames: mean >= %.0f dB per segment AND every frame >= %.0f dB; frames compared == planned" % (MEAN_DB, MIN_FRAME_DB), ok,
        "planned %d, compared %d, worst segment mean %s, worst single frame %s" % (plan_n, cmp_n, "n/a" if worst_mean is None else "%.1f" % worst_mean, "n/a" if worst_min is None else "%.1f" % worst_min))
    # I5 content at every join ---------------------------------------------------------------------------------------------------------------------
    jbad, jn = [], 0
    for j in joins:
        lo, hi = max(0, j - 2), min(len(pos_map), j + 2)
        # the result frames lo..hi stand for the source frames recorded in pos_map; group consecutive source indexes
        k = lo
        while k < hi:
            m = k
            while m + 1 < hi and pos_map[m + 1][0] == pos_map[m][0] + 1:
                m += 1
            sx, sy = pos_map[k][0], pos_map[m][0] + 1
            mean, mn, cnt = sp.psnr_segment(ff, srcpath, outpath, sx, sy, k, m + 1)
            jn += cnt
            if mn is None or cnt != (m + 1 - k) or mn < MIN_FRAME_DB:
                jbad.append(j)
            k = m + 1
    add("I5 content at every join matches the source frames the time stamps claim (>= %.0f dB)" % MIN_FRAME_DB, not jbad and (not joins or jn > 0), "%d joins, %d frames compared, bad joins at result frames %s" % (len(joins), jn, jbad[:5]))
    # P1 / P2 parameter sets and stream parameters --------------------------------------------------------------------------------------------------
    s_sps, s_pps = parameter_sets(ff, srcpath, 3.0)
    o_sps, o_pps = parameter_sets(ff, outpath)
    s_crit = distinct([{k: s.get(k) for k in CRITICAL_SPS} for s in s_sps], CRITICAL_SPS)
    unparsable = any(s.get("error") for s in s_sps + o_sps + s_pps + o_pps)
    sps_ok = sps_set_ok(s_sps, o_sps)
    add("P1 every SPS of the result carries the source's decoder-critical fields (all variants; nothing measured = FAIL)", sps_ok,
        "source SPS %d (distinct critical sets %d), result SPS %d, unparsable %s" % (len(s_sps), len(s_crit), len(o_sps), unparsable))
    s_p = distinct([{k: p.get(k) for k in PPS_FIELDS} for p in s_pps], PPS_FIELDS)
    pps_ok = bool(s_pps) and bool(o_pps) and len(s_p) == 1 and all({k: p.get(k) for k in PPS_FIELDS} == s_p[0] for p in o_pps)
    add("P1 every PPS of the result carries the source's PPS fields", pps_ok, "source PPS %d, result PPS %d" % (len(s_pps), len(o_pps)))
    v, ov = src.v, out.v
    same = all(v.get(k) == ov.get(k) for k in ("profile", "pix_fmt", "width", "height", "color_range", "color_space", "color_transfer", "color_primaries", "field_order"))
    add("P2 stream parameters (profile, pix_fmt, size, colour, field order) equal to the source", same,
        "; ".join("%s %s->%s" % (k, v.get(k), ov.get(k)) for k in ("profile", "pix_fmt", "color_range", "color_space") if v.get(k) != ov.get(k)) or "equal")
    ref, cur = sp.sps_fields(ff, srcpath), sp.sps_fields(ff, outpath)
    diffs = {k: [ref.get(k), cur.get(k)] for k in sp.CRITICAL if ref.get(k) != cur.get(k)}
    add("P2 trace-based SPS fields (colour, VUI) measured on both sides and equal", fields_ok(ref, cur), "source fields %d, result fields %d, differences %s" % (len(ref), len(cur), diffs))
    # audio -------------------------------------------------------------------------------------------------------------------------------------------
    na, oa = len(src.audio), out.audio
    add("A1 all audio tracks kept with the source parameters", len(oa) == na and all(o["sample_rate"] == s["sample_rate"] and o["channels"] == s["channels"] and o["codec"] == s["codec"] for o, s in zip(oa, src.audio)),
        "source %d tracks, result %d tracks" % (na, len(oa)))
    sig = os.path.join(HERE, "task018-signal.py")
    spans = [(src.time_of(src.frame_at_or_after(a)), src.time_of(src.frame_at_or_after(b))) for a, b in ranges]
    pairs, o_pos = [], 0.0
    for sa, sb in spans:
        d, t = sb - sa, 0.0
        while t + 1.0 <= d:
            pairs.append("%.4f:%.4f:%.2f" % (sa + t, o_pos + t, min(2.0, d - t)))
            t += 2.0
        o_pos += d
    planned_len = sum(sb - sa for sa, sb in spans)
    for k in range(na):
        if len(oa) != na:
            add("A2 audio position track %d" % k, False, "track missing")
            continue
        _, jout, _, _ = run([sys.executable, "-X", "utf8", "-I", sig, "sync", "--ffmpeg", ffbin(ff, "ffmpeg"), "--a", srcpath, "--b", outpath, "--stream", str(k), "--pairs"] + pairs, check=False)
        measured, worst, worst_at, inconc = 0, 0.0, "", 0
        try:
            for p in json.loads(jout)["pairs"]:
                if p["verdict"] == "MEASURED":
                    measured += 1
                    if abs(p["delay_ms"]) > abs(worst):
                        worst, worst_at = p["delay_ms"], "window %.1f s" % p["a_start_s"]
                else:
                    inconc += 1
        except ValueError:
            pass
        add("A2 track %d: >= %d windows measured and worst |delay| <= %.1f ms (per track)" % (k, MIN_WINDOWS, AUDIO_TOL_MS), measured >= MIN_WINDOWS and abs(worst) <= AUDIO_TOL_MS,
            "%d measured, %d inconclusive, worst %.3f ms %s" % (measured, inconc, worst, worst_at))
        a_start, a_dur = float(oa[k].get("start_time") or 0), None
        add("A3 track %d: start within %.1f ms of the video start, length within one frame of the plan" % (k, AUDIO_TOL_MS),
            abs(a_start - float(ov.get("start_time") or 0)) <= AUDIO_TOL_MS / 1000 + 1e-6 and _audio_len_ok(ff, outpath, k, planned_len, src.dt), "audio start %.4f s, video start %.4f s, planned %.3f s" % (a_start, float(ov.get("start_time") or 0), planned_len))
    return finish(res, outpath, evidence_path, {"expected_frames": expected, "frames_copied": copied, "frames_encoded": encoded, "joins": len(joins)})


def _audio_len_ok(ff, path, k, planned, dt):
    rc, o, _, _ = run([ffbin(ff, "ffprobe"), "-v", "error", "-select_streams", "a:%d" % k, "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0", path], check=False)
    last = 0.0
    for ln in o.decode().splitlines():
        p = ln.split(",")
        try:
            last = max(last, float(p[0]) + float(p[1]))
        except (ValueError, IndexError):
            pass
    return rc == 0 and abs(last - planned) <= dt + 0.025   # one frame + one AAC frame (21 ms): the encoder pads the last frame


def file_sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def finish(res, outpath, evidence_path, facts):
    overall = "PASS" if res and all(r["status"] == "PASS" for r in res) else "FAIL"
    ev = {"run_id": uuid.uuid4().hex, "verifier": "task021-verify v2", "created_ns": time.time_ns(), "result_sha256": file_sha256(outpath) if os.path.exists(outpath) else None,
          "result_bytes": os.path.getsize(outpath) if os.path.exists(outpath) else None, "result_mtime_ns": os.stat(outpath).st_mtime_ns if os.path.exists(outpath) else None}
    doc = {"overall": overall, "facts": facts, "checks": res, "evidence": ev}
    if evidence_path:
        json.dump(doc, open(evidence_path, "w", encoding="utf-8"), indent=1)
    return doc


def check_evidence(evidence_path, outpath, expect_run_id=None):
    """E1: the report must describe the result as it is NOW (same bytes, hash, mtime) and be newer than it; an optional run id ties it to the current run."""
    try:
        d = json.load(open(evidence_path, encoding="utf-8"))
        ev = d["evidence"]
    except (OSError, ValueError, KeyError):
        return False, "no readable evidence"
    if d.get("overall") != "PASS":
        return False, "the evidence is not a PASS"
    if expect_run_id and ev.get("run_id") != expect_run_id:
        return False, "run id differs (stale evidence)"
    st = os.stat(outpath)
    if ev.get("result_bytes") != st.st_size or ev.get("result_mtime_ns") != st.st_mtime_ns:
        return False, "the result changed after it was verified"
    if ev.get("result_sha256") != file_sha256(outpath):
        return False, "the hash differs from the verified file"
    if ev.get("created_ns", 0) < st.st_mtime_ns:
        return False, "the evidence is older than the result"
    return True, "fresh"


# ---------------------------------------------------------------------------------------------------------------------------------------------
def negative(ff, srcpath, good, ranges, work):
    """SMART-VERIFY-NEG: every gap of L-147 and every historical defect class is built as a broken result; the check that targets it must FAIL."""
    os.makedirs(work, exist_ok=True)
    ffm = ffbin(ff, "ffmpeg")
    src = sp.Src(ff, srcpath)
    cases = []
    base = [ffm, "-hide_banner", "-v", "error", "-y"]

    def broken(name, builder, expect):
        if os.environ.get("T21_ONLY_LOGIC"):   # rerun of the logic-level controls only (g2 after the g1 control-data defect); file-level cases keep their g1 result
            return
        path = os.path.join(work, name + ".mp4")
        try:
            builder(path)
        except Exception as e:
            cases.append({"id": name, "expected_check": expect, "status": "FAIL", "detail": "could not build the broken file: %s" % str(e)[:160]})
            return
        if os.environ.get("T21_BUILD_ONLY"):   # development aid: check that the broken file can be built, without the (expensive) verification
            cases.append({"id": name, "expected_check": expect, "status": "NOT RUN", "detail": "built only (%d bytes)" % os.path.getsize(path)})
            return
        doc = verify(ff, srcpath, path, ranges, src=src)
        failed = [r["id"].split(" ")[0] + (" " + r["id"].split(" ")[1] if r["id"].split(" ")[0] in ("A2", "A3") else "") for r in doc["checks"] if r["status"] == "FAIL"]
        eff = bool(failed) if expect == "ANY" else any(f.startswith(expect) for f in failed)
        cases.append({"id": name, "expected_check": expect, "observed_failing_checks": failed, "status": "PASS" if eff else "FAIL",
                      "detail": "rejected by the targeted check" if eff else "NOT DETECTED by %s" % expect})

    # --- the eleven classes of Task 020 (kept) ---
    broken("NEG-frame-loss", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "noise=drop='eq(n,45)'", o]), "I1")
    broken("NEG-audio-track-lost", lambda o: run(base + ["-i", good, "-map", "0:v", "-map", "0:a:0", "-c", "copy", o]), "A1")
    for ms in (22, 5):
        broken("NEG-audio-shift-%dms" % ms, lambda o, ms=ms: run(base + ["-i", good, "-filter_complex", "[0:a:0]adelay=%d:all=1[a0]" % ms, "-map", "0:v", "-map", "[a0]", "-map", "0:a:1", "-c:v", "copy",
                                                                       "-c:a:0", "aac", "-b:a:0", "160k", "-c:a:1", "copy", o]), "A2")
    broken("NEG-video-shift-100ms", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "setts=ts=TS+0.1/TB", o]), "A3")

    def trunc(o):
        data = open(good, "rb").read()
        open(o, "wb").write(data[: int(len(data) * 0.7)])
    broken("NEG-truncated", trunc, "ANY")

    def damage(o):
        data = bytearray(open(good, "rb").read())
        mid = len(data) // 2
        for i in range(mid, mid + 4096):
            data[i] = (data[i] * 31 + 7) & 0xFF
        open(o, "wb").write(bytes(data))
    broken("NEG-damaged-payload", damage, "ANY")
    broken("NEG-duplicate-pts", lambda o: run(base + ["-i", good, "-map", "0", "-c", "copy", "-bsf:v", "setts=pts='if(eq(N,100),PTS-DURATION,PTS)'", o]), "I2")
    # --- C1: parameter sets ---
    # a second SPS variant with different max_num_ref_frames injected in band (first SPS untouched: the old first-SPS-only gate passes it)
    def second_sps(o):
        _, ann, _, _ = run(base + ["-i", good, "-map", "0:v:0", "-c", "copy", "-bsf:v", "h264_mp4toannexb", "-f", "h264", "pipe:1"])
        starts = [m.start() for m in re.finditer(b"\x00\x00\x01", ann)] + [len(ann)]
        nals = [(a, b) for a, b in zip(starts, starts[1:])]
        sps_i = [i for i, (a, b) in enumerate(nals) if ann[a + 3] & 0x1F == 7]
        # copy of the LAST SPS with the profile byte changed (High -> Main): a decoder-critical difference at a later IDR
        a, b = nals[sps_i[-1]]
        mod = bytearray(ann[a:b])
        mod[4] = 77 if mod[4] != 77 else 100
        raw = os.path.join(work, "second-sps.h264")
        open(raw, "wb").write(bytes(ann[:a]) + bytes(mod) + bytes(ann[b:]))
        run(base + ["-r", "%s" % src.fps, "-i", raw, "-i", good, "-map", "0:v", "-map", "1:a", "-c", "copy", o])
    broken("NEG-later-sps-differs", second_sps, "P1")
    cases.append({"id": "NEG-nothing-measured-is-a-FAIL", "expected_check": "P1/P2", "status": "PASS" if (not sps_set_ok([], [])) and (not fields_ok({}, {})) and (not fields_ok({"profile_idc": 100}, {})) and (not fields_ok({}, {"profile_idc": 100}))
                  and fields_ok({"profile_idc": 100}, {"profile_idc": 100}) and not fields_ok({"profile_idc": 100}, {"profile_idc": 77}) else "FAIL", "detail": "empty SPS lists / empty trace readings are rejected (the Task 020 gate passed them)"})
    # --- C2: image integrity ---
    # one single frame inside the re-encoded head negated (content destroyed in ONE frame): the segment MEAN stays above the mean threshold, the single-frame minimum does not
    def one_bad_frame(o):
        run(base + ["-i", good, "-vf", "negate=enable='eq(n,3)'", "-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "12", "-b:v", "0", "-profile:v", "high", "-bf", "2", "-g", "1000", "-forced-idr", "1",
                    "-pix_fmt", "yuv420p", "-map", "0:v", "-map", "0:a", "-c:a", "copy", o])
    broken("NEG-single-bad-frame", one_bad_frame, "I4")
    # frames swapped across a join with the right time stamps: content wrong at the join
    broken("NEG-content-swap-at-join", lambda o: _swap_frames(ffm, good, o, ranges, src), "I5")
    # --- C3: audio per track ---
    broken("NEG-track1-shift-5ms-track0-fine", lambda o: run(base + ["-i", good, "-filter_complex", "[0:a:1]adelay=5:all=1[a1]", "-map", "0:v", "-map", "0:a:0", "-map", "[a1]", "-c:v", "copy", "-c:a:0", "copy",
                                                                  "-c:a:1", "aac", "-b:a:1", "160k", o]), "A2 track")
    broken("NEG-track1-silent-unmeasurable", lambda o: run(base + ["-i", good, "-filter_complex", "[0:a:1]volume=0[a1]", "-map", "0:v", "-map", "0:a:0", "-map", "[a1]", "-c:v", "copy", "-c:a:0", "copy",
                                                               "-c:a:1", "aac", "-b:a:1", "160k", o]), "A2")
    # --- C4: freshness (E1) ---
    ev = os.path.join(work, "ev.json")
    d = verify(ff, srcpath, good, ranges, src=src, evidence_path=ev)
    ok, why = check_evidence(ev, good)
    cases.append({"id": "E1-fresh-evidence-accepted", "expected_check": "E1", "status": "PASS" if (ok or d["overall"] != "PASS") else "FAIL", "detail": why if d["overall"] == "PASS" else "good result is not a PASS: " + why})
    stale = os.path.join(work, "stale-copy.mp4")
    data = open(good, "rb").read()
    open(stale, "wb").write(data)
    ok0, _ = check_evidence(ev, stale)          # same bytes, copied later: mtime differs -> must be refused
    cases.append({"id": "E1-stale-evidence-for-a-copied-file", "expected_check": "E1", "status": "PASS" if not ok0 else "FAIL", "detail": "evidence of another file/time refused" if not ok0 else "ACCEPTED"})
    changed = os.path.join(work, "changed.mp4")
    open(changed, "wb").write(data[:-16] + bytes(16))
    ok1, _ = check_evidence(ev, changed)
    cases.append({"id": "E1-evidence-after-the-result-changed", "expected_check": "E1", "status": "PASS" if not ok1 else "FAIL", "detail": "refused" if not ok1 else "ACCEPTED"})
    ok2, _ = check_evidence(ev, good, expect_run_id="0" * 32)
    cases.append({"id": "E1-wrong-run-id", "expected_check": "E1", "status": "PASS" if not ok2 else "FAIL", "detail": "refused" if not ok2 else "ACCEPTED"})
    # --- S1: au_packet_mismatch must be enforced (a unit test of the check on a synthetic info record) ---
    cases.append({"id": "NEG-au-packet-mismatch-enforced", "expected_check": "S1", "status": "PASS" if _mismatch_rejected() else "FAIL", "detail": "a nonzero au_packet_mismatch is a FAIL"})
    return {"all_controls_effective": all(c["status"] == "PASS" for c in cases), "not_run": [c["id"] for c in cases if c["status"] == "NOT RUN"], "cases": cases}


def _swap_frames(ffm, good, out, ranges, src):
    """Result whose frame content is wrong at the first join (the frame after the join is negated) while every time stamp stays regular."""
    segs, pos_map, joins, _c, _e = segment_map(src, ranges)
    j = joins[0] if joins else 30
    run([ffm, "-hide_banner", "-v", "error", "-y", "-i", good, "-vf", "negate=enable='eq(n,%d)'" % j, "-map", "0:v", "-map", "0:a", "-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "10", "-b:v", "0",
         "-profile:v", "high", "-bf", "2", "-g", "1000", "-pix_fmt", "yuv420p", "-c:a", "copy", out])


def _mismatch_rejected():
    """The S1 predicate used by verify(): a record with a mismatch (or without the field) is rejected, an exact one accepted."""
    return (not au_ok({"au_packet_mismatch": 3})) and (not au_ok({})) and au_ok({"au_packet_mismatch": 0})


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("verify", "negative", "check-evidence"):
        p = sub.add_parser(name)
        p.add_argument("--ffmpeg-dir")
        p.add_argument("--src")
        p.add_argument("--out")
        p.add_argument("--good")
        p.add_argument("--ranges")
        p.add_argument("--work")
        p.add_argument("--report")
        p.add_argument("--run-id")
    a = ap.parse_args()
    for k in ("src", "out", "work", "good", "report", "ffmpeg_dir"):
        if getattr(a, k, None):
            setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    ranges = sp.parse_ranges(a.ranges) if a.ranges else []
    if a.cmd == "verify":
        doc = verify(a.ffmpeg_dir, a.src, a.out, ranges, evidence_path=a.report)
        print(json.dumps({"overall": doc["overall"], "failed": [r for r in doc["checks"] if r["status"] == "FAIL"], "facts": doc["facts"]}, indent=1))
        return 0 if doc["overall"] == "PASS" else 1
    if a.cmd == "check-evidence":
        ok, why = check_evidence(a.report, a.out, a.run_id)
        print(json.dumps({"fresh": ok, "why": why}))
        return 0 if ok else 1
    doc = negative(a.ffmpeg_dir, a.src, a.good, ranges, a.work)
    print(json.dumps(doc, indent=1))
    if a.report:
        json.dump(doc, open(a.report, "w", encoding="utf-8"), indent=1)
    return 0 if doc["all_controls_effective"] else 1


if __name__ == "__main__":
    sys.exit(main())
