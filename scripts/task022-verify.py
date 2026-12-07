#!/usr/bin/env python3
"""Task 022 (VERIFY-*, L-151, L-152, L-154): independent result validator v2.1 for smart-rendering outputs. NEW version: the frozen Task 020/021 scripts and generations are
not changed (task020-smart-poc.py is only IMPORTED read-only for its source scanner and its plan, which are the facts both verifiers must agree on).

What v2.1 changes against v2 (scripts/task021-verify.py, kept as it was):
  * cost (L-152): one decode session of the result (video md5 + every audio track as PCM + error check of ALL streams), source frames decoded only for the compared spans
    (input-side seek, not `trim` from frame 0), the source scan and its parameter sets cached per (content hash, analysis version), every audio track decoded once per span
    and cut into windows in memory, join content derived from the per-frame verdicts of the copy/encode checks. NOTHING is sampled: every copied frame is compared, every
    re-encoded frame gets its PSNR, every planned audio window is classified, the full result is decoded (video and every audio track).
  * audio (L-151): per track and per window the class is decided: DIGITAL SILENCE of the source (the result must be silent too), signal LOST, QUIET but real, AMBIGUOUS
    (periodic/ties), INCONCLUSIVE, MEASURED (|delay| <= 2 ms). Required measured windows = min(3, informative windows the track offers); zero informative windows is a PASS
    ONLY for a digitally silent track whose silence, length, start and identity are all preserved - never a free PASS. Short spans use 0.5 s windows.
  * evidence (E1): bound to the operation id (mandatory), the source (SHA-256), the exact plan (ranges + tracks, hash), the closed result (SHA-256), the validator version
    (+ SHA-256 of this file) and the full list of required checks (a missing check blocks); source and result are hashed before and after the verification; the file is
    written atomically (temporary file, flush, fsync, rename). `check-evidence` re-hashes everything.
  * L-154 items: PPS transform_8x8 with a real more_rbsp_data(); a source/result without `au_packet_mismatch` is a FAIL (not an exception); the audio checks name and compare
    the track number AND the track identity (codec, layout, rate, tags); `negative` first runs the positive control and stops when it fails; work files are removed in `finally`.
Everything is local; no frame, sample, path or hash of a private source is printed (numbers only). Standard library only.
"""
import argparse, array, concurrent.futures, hashlib, importlib.util, json, math, os, re, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
VERSION = "task022-verify v2.1"
ANALYSIS = "an-v2.1"


def _load(name, fn):
    spec = importlib.util.spec_from_file_location(name, os.path.join(HERE, fn))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sp = _load("task020_smart_poc", "task020-smart-poc.py")   # read-only reuse: Src scanner, plan_ranges (the shared facts), run, ffbin
gop = sp.gop
run, ffbin = sp.run, sp.ffbin

MIN_FRAME_DB, MEAN_DB, AUDIO_TOL_MS, MIN_WINDOWS = 38.0, 45.0, 2.0, 3
SILENT_PEAK = 2            # 16-bit LSB: "digitally silent" (AAC decoding of a silent source may leave +-1)
LOSS_FLOOR_DBFS, LOSS_RATIO = -55.0, 0.1   # a 62.5 ms block above -55 dBFS in the source must not fall 20 dB (ratio 0.1) in the result
CODEC_SPILL = 400   # samples at 8 kHz = 50 ms: the tolerated AAC noise spill next to a signal onset or end
XCORR_RANGE = 320   # samples at 8 kHz = +-40 ms search window of the delay measurement
QUIET_DBFS = -60.0         # below this RMS a window is "quiet but real" (measured only if the correlation is clean)
PCM_RATE = 8000
CRITICAL_SPS = ["profile_idc", "level_idc", "chroma_format_idc", "bit_depth_luma", "log2_max_frame_num", "poc_type", "log2_max_poc_lsb", "max_num_ref_frames",
                "width_mbs", "height_map_units", "frame_mbs_only", "direct_8x8", "crop"]
PPS_FIELDS = ["entropy_coding_mode", "bottom_field_pic_order", "num_slice_groups", "num_ref_idx_l0_default", "num_ref_idx_l1_default", "weighted_pred", "weighted_bipred",
              "deblocking_filter_control", "constrained_intra_pred", "transform_8x8"]


# ---------------------------------------------------------------------------------------------------------------------------------------------
def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 22), b""):
            h.update(chunk)
    return h.hexdigest()


def identity(path):
    st = os.stat(path)
    return {"bytes": st.st_size, "sha256": sha256_file(path), "mtime_ns": st.st_mtime_ns}


def helpers_digest():
    """The facts both verifiers must agree on come from two laboratory modules (the source scanner and the planner); their content is part of the validator's identity."""
    parts = [sha256_file(os.path.join(HERE, n)) for n in ("task020-smart-poc.py", "task020-gop-scan.py")]
    return hashlib.sha256("".join(parts).encode()).hexdigest()


def canon(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"))


def atomic_write_json(path, doc):
    """Interrupted-write safe: temporary file in the same folder, flushed and synced, then renamed over the target."""
    d = os.path.dirname(os.path.abspath(path))
    fd, tmp = tempfile.mkstemp(prefix=".evidence-", suffix=".tmp", dir=d)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


# ---------------------------------------------------------------------------------------------------------------------------------------------
# bitstream parsing (read only)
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

    def more_rbsp_data(self):
        """H.264 7.2: true when RBSP data follows the current position before the rbsp_trailing_bits (the last 1 bit of the payload is the stop bit)."""
        last = None
        for i in range(len(self.d) - 1, -1, -1):
            if self.d[i]:
                low = (self.d[i] & -self.d[i]).bit_length() - 1      # position of the lowest set bit (counted from the LSB)
                last = i * 8 + (7 - low)
                break
        return last is not None and self.p < last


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
        if b.bit():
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
    b.bit()                                   # redundant_pic_cnt_present_flag
    out["transform_8x8"] = 0
    if b.more_rbsp_data():                    # the High-profile extension exists only when more RBSP data follows (H.264 7.3.2.2)
        out["transform_8x8"] = b.bit()
    return out


def scan_parameter_sets(annexb_path):
    """Distinct SPS and PPS of an Annex B file, read in bounded chunks (memory does not grow with the stream). -> (sps list, pps list)."""
    sps, pps = {}, {}
    pos_total, carry = 0, b""
    CH, KEEP = 8 << 20, 700

    def take(nal_bytes, at):
        nal = nal_bytes.rstrip(b"\x00")
        if not nal:
            return
        t = nal[0] & 0x1F
        try:
            if t == 7:
                sps.setdefault(hashlib.sha256(nal).hexdigest()[:10], parse_sps(nal))
            elif t == 8:
                pps.setdefault(hashlib.sha256(nal).hexdigest()[:10], parse_pps(nal))
        except ValueError:
            (sps if t == 7 else pps).setdefault("unparsable-%d" % at, {"error": True})
    with open(annexb_path, "rb") as f:
        while True:
            chunk = f.read(CH)
            buf = carry + chunk
            last = not chunk
            end = len(buf) if last else max(0, len(buf) - KEEP)
            for m in re.finditer(b"\x00\x00\x01", buf):
                s = m.start()
                if s >= end and not last:
                    break
                hdr = buf[s + 3] & 0x1F if s + 3 < len(buf) else 0
                if hdr in (7, 8):
                    nxt = buf.find(b"\x00\x00\x01", s + 3, s + 3 + 600)
                    take(buf[s + 3: nxt if nxt != -1 else s + 3 + 600], pos_total + s)
            if last:
                break
            carry = buf[end:]
            pos_total += end
    return list(sps.values()), list(pps.values())


def parameter_sets(ff, path, work, limit_s=0.0):
    lim = ["-t", str(limit_s)] if limit_s > 0 else []
    tmp = os.path.join(work, "ps-%s.h264" % hashlib.sha1(path.encode()).hexdigest()[:8])
    rc, _, err, _ = run([ffbin(ff, "ffmpeg"), "-hide_banner", "-nostdin", "-v", "error", "-y"] + lim + ["-i", path, "-map", "0:v:0", "-c", "copy", "-bsf:v", "h264_mp4toannexb", "-f", "h264", tmp], check=False)
    try:
        if rc != 0:
            return [], []
        return scan_parameter_sets(tmp)
    finally:
        try:
            os.remove(tmp)
        except OSError:
            pass


def distinct(rows, keys):
    seen, out = set(), []
    for r in rows:
        k = json.dumps({x: r.get(x) for x in keys}, sort_keys=True)
        if k not in seen:
            seen.add(k)
            out.append(r)
    return out


def sps_set_ok(s_sps, o_sps):
    if not s_sps or not o_sps or any(x.get("error") for x in s_sps + o_sps):
        return False
    s_crit = distinct([{k: s.get(k) for k in CRITICAL_SPS} for s in s_sps], CRITICAL_SPS)
    return len(s_crit) == 1 and all({k: s.get(k) for k in CRITICAL_SPS} == s_crit[0] for s in o_sps)


def pps_set_ok(s_pps, o_pps):
    if not s_pps or not o_pps or any(x.get("error") for x in s_pps + o_pps):
        return False
    s_p = distinct([{k: p.get(k) for k in PPS_FIELDS} for p in s_pps], PPS_FIELDS)
    return len(s_p) == 1 and all({k: p.get(k) for k in PPS_FIELDS} == s_p[0] for p in o_pps)


def fields_ok(ref, cur):
    return bool(ref) and bool(cur) and all(ref.get(k) == cur.get(k) for k in sp.CRITICAL)


def au_ok(info):
    """S1: the NAL scan found exactly one access unit per container packet. A record WITHOUT the field is a FAIL, never an exception."""
    return isinstance(info, dict) and info.get("au_packet_mismatch", 1) == 0


# ---------------------------------------------------------------------------------------------------------------------------------------------
class Src2(sp.Src):
    """The laboratory source description built from an already known scan (cache) instead of scanning again."""

    def __init__(self, ff, path, info):
        self.ff, self.path, self.info = ff, path, info
        import bisect
        v = info["video"]
        self.pres = sorted(info["_frames_pts"])
        self.n = len(self.pres)
        num, den = [int(x) for x in v["avg_frame_rate"].split("/")]
        self.fps = num / den
        self.dt = 1.0 / self.fps
        self.safe_idx = sorted({bisect.bisect_left(self.pres, p - 1e-6) for p in info["_safe_pts"]})
        self.v = v
        self.audio = info["audio_tracks"]


def load_source(ff, path, src_sha, work, use_cache=True):
    """-> (Src2, parameter sets (sps, pps), cache_hit). Cache key = SHA-256 of the source content + analysis version (a changed source never hits)."""
    cdir = os.path.join(work, "cache")
    os.makedirs(cdir, exist_ok=True)
    cf = os.path.join(cdir, "src-%s-%s.json" % (src_sha[:24], ANALYSIS))
    if use_cache and os.path.exists(cf):
        try:
            d = json.load(open(cf, encoding="utf-8"))
            if d.get("sha256") == src_sha and d.get("analysis") == ANALYSIS:
                return Src2(ff, path, d["info"]), (d["sps"], d["pps"]), True
        except (OSError, ValueError, KeyError):
            pass
    info = gop.scan(ff, path)
    ps = parameter_sets(ff, path, work)
    atomic_write_json(cf, {"sha256": src_sha, "analysis": ANALYSIS, "info": info, "sps": ps[0], "pps": ps[1]})
    return Src2(ff, path, info), ps, False


# ---------------------------------------------------------------------------------------------------------------------------------------------
def segment_map(src, ranges):
    segs, copied, encoded = sp.plan_ranges(src, ranges)
    pos_map, joins, pos = [], [], 0
    for kind, x, y, why in segs:
        if pos:
            joins.append(pos)
        pos_map += [(x + i, kind) for i in range(y - x)]
        pos += y - x
    return segs, pos_map, joins, copied, encoded


def plan_of(src, ranges, na):
    segs, pos_map, joins, copied, encoded = segment_map(src, ranges)
    return {"ranges_ms": [[round(a * 1000), round(b * 1000)] for a, b in ranges], "audio_tracks": na, "frames_expected": len(pos_map),
            "segments": [[k, x, y] for k, x, y, _ in segs]}


def probe_streams(ff, path):
    _, o, _, _ = run([ffbin(ff, "ffprobe"), "-v", "error", "-show_streams", "-of", "json", path], check=False)
    try:
        return json.loads(o)["streams"]
    except (ValueError, KeyError):
        return []


# ---------------------------------------------------------------------------------------------------------------------------------------------
# audio
# ---------------------------------------------------------------------------------------------------------------------------------------------
def windows_for_span(d):
    """Non-overlapping windows (offset, length) in seconds covering a span of d seconds: 2.0 s windows for spans of >= 2 s, 0.5 s windows for shorter spans."""
    out, t = [], 0.0
    w = 2.0 if d >= 2.0 else 0.5
    while t + 0.25 <= d + 1e-9:
        out.append((round(t, 4), round(min(w, d - t), 4)))
        t += w
    return out


def rms_dbfs(x):
    if not len(x):
        return None
    r = math.sqrt(sum(t * t for t in x) / len(x)) / 32768.0
    return 20 * math.log10(r) if r > 0 else None


def xcorr_scores(x, y, maxlag):
    """Coarse normalised scores over +-maxlag samples on a 4x decimated copy and the refined best lag -> (best_lag, normalised_peak, ambiguous)."""
    def dec(v, k):
        return [sum(v[i:i + k]) / k for i in range(0, len(v) - k + 1, k)]
    xs, ys = dec(x, 4), dec(y, 4)

    def score(p, q, lag):
        if lag >= 0:
            n = min(len(p), len(q) - lag)
            return sum(map(lambda t, u: t * u, p[:n], q[lag:lag + n])) if n > 0 else 0.0
        n = min(len(p) + lag, len(q))
        return sum(map(lambda t, u: t * u, p[-lag:-lag + n], q[:n])) if n > 0 else 0.0
    rng = range(-maxlag // 4, maxlag // 4 + 1)
    coarse = {L: score(xs, ys, L) for L in rng}
    best = max(coarse, key=coarse.get)
    # ambiguity: another coarse peak farther than 2 ms (2 coarse steps at 8 kHz / 4) from the best with a score >= 0.9 x the best (periodic or tied signals)
    far = [v for L, v in coarse.items() if abs(L - best) > 4]
    ambiguous = bool(far) and coarse[best] > 0 and max(far) >= 0.9 * coarse[best]
    scored = [(score(x, y, L), L) for L in range(best * 4 - 4, best * 4 + 5)]
    s, L = max(scored)
    ex = math.sqrt(sum(t * t for t in x)) or 1.0
    ey = math.sqrt(sum(t * t for t in y)) or 1.0
    return L, s / (ex * ey), ambiguous


def classify_window(x, y, front=0, back=0):
    """-> (class, delay_ms or None). Classes: SILENT_KEPT, SILENT_BROKEN, SIGNAL_LOST, QUIET_UNRESOLVED, NO_DATA, INCONCLUSIVE, AMBIGUOUS, MEASURED_OK, MEASURED_BAD, SHORT."""
    if len(x) < PCM_RATE // 4 or len(y) < len(x) - 16:
        return "NO_DATA", None
    n = min(len(x), len(y))
    x, y = x[:n], y[:n]
    px, py = max(abs(v) for v in x), max(abs(v) for v in y)
    if px == 0:
        # AAC spreads quantisation noise a few tens of ms around a signal onset/end: the first `front` / last `back` samples of a silent window are not judged when
        # the source carries signal right outside the window on that side (the rest of the window, and every window away from a signal, must be exactly silent)
        yy = y[front:n - back] if n - back > front else y[:0]
        return ("SILENT_KEPT", None) if (max((abs(v) for v in yy), default=0) <= SILENT_PEAK) else ("SILENT_BROKEN", None)
    if py <= SILENT_PEAK:
        return "SIGNAL_LOST", None
    quiet = (rms_dbfs(x) or -200.0) < QUIET_DBFS
    # partial loss inside a window (L-151, short fragments): every 62.5 ms block in which the source carries signal must carry signal in the result too
    bl = PCM_RATE // 16
    floor = 32768.0 * 10 ** (LOSS_FLOOR_DBFS / 20.0)
    for i in range(0, n - bl + 1, bl):
        ex = math.sqrt(sum(t * t for t in x[i:i + bl]) / bl)
        if ex > floor:
            ey = math.sqrt(sum(t * t for t in y[i:i + bl]) / bl)
            if ey < ex * LOSS_RATIO:
                return "SIGNAL_LOST", None
    lag, nc, amb = xcorr_scores(list(x), list(y), XCORR_RANGE)   # +-40 ms: a larger offset does not correlate (INCONCLUSIVE) and fails the track
    if nc < 0.5:
        return ("QUIET_UNRESOLVED" if quiet else "INCONCLUSIVE"), None
    if amb:
        return "AMBIGUOUS", lag / 8.0
    d = lag / 8.0
    if quiet:
        return ("MEASURED_OK" if abs(d) <= AUDIO_TOL_MS else "MEASURED_BAD"), d
    return ("MEASURED_OK" if abs(d) <= AUDIO_TOL_MS else "MEASURED_BAD"), d


def edge_active(src_pcm, j, k, a, b):
    """Does the SOURCE carry signal in [a, b) of span j, track k - or, where the window touches a span edge, in the adjoining 50 ms of the span that follows or
    precedes it in the RESULT (the result is the spans joined in order)? Used to allow codec spill next to a signal, nowhere else."""
    pcm = src_pcm[j][k]
    n = len(pcm)
    if a < 0:                                        # before the span: the end of the previous span (if any)
        prev = src_pcm[j - 1][k][a:] if j > 0 else []
        return any(prev) or any(pcm[0:b] if b > 0 else [])
    if b > n:                                        # after the span: the start of the next span (if any)
        nxt = src_pcm[j + 1][k][:b - n] if j + 1 < len(src_pcm) else []
        return any(nxt) or any(pcm[a:n])
    return any(pcm[a:b])


def read_pcm(path):
    a = array.array("h")
    try:
        data = open(path, "rb").read()
    except OSError:
        return a
    a.frombytes(data[: len(data) // 2 * 2])
    return a


def track_verdict(classes, silent_src_all, res_all_silent):
    """-> (ok, reason, counts). Decision rules of the audio criteria (per track; see the module docstring)."""
    c = {}
    for k in classes:
        c[k] = c.get(k, 0) + 1
    bad = [k for k in ("SILENT_BROKEN", "SIGNAL_LOST", "MEASURED_BAD") if c.get(k)]
    if bad:
        return False, "failing windows: " + ", ".join("%s=%d" % (k, c[k]) for k in bad), c
    informative = sum(c.get(k, 0) for k in ("MEASURED_OK", "AMBIGUOUS", "INCONCLUSIVE", "MEASURED_BAD", "SIGNAL_LOST"))
    quiet_unres = c.get("QUIET_UNRESOLVED", 0)
    measured = c.get("MEASURED_OK", 0)
    if informative == 0 and quiet_unres == 0:
        total = sum(c.values())
        if silent_src_all and total > 0 and c.get("SILENT_KEPT", 0) == total and res_all_silent:
            return True, "digital silence of the source preserved in every window and in the whole result track", c
        return False, "no window could be measured (nothing proven)", c
    need = min(MIN_WINDOWS, informative)
    if informative == 0:
        return False, "only quiet windows that could not be measured (nothing proven)", c
    if measured < need:
        return False, "measured %d of the required %d (unresolved: %d)" % (measured, need, informative - measured), c
    return True, "measured %d of the %d informative windows (required %d)" % (measured, informative, need), c


# ---------------------------------------------------------------------------------------------------------------------------------------------
REQUIRED_STATIC = ["X1 source and result unchanged during the verification", "S1 source: access units == packets", "S1 result: access units == packets",
                   "I1 full decode of every stream without errors", "I1 decoded frames == packets == expected (measured)", "I2 presentation grid",
                   "I3 copied interior", "I4 re-encoded frames", "I5 content at every join", "P1 SPS", "P1 PPS", "P2 stream parameters", "P2 trace-based SPS fields",
                   "A1 audio tracks kept"]


def required_checks(na):
    out = list(REQUIRED_STATIC)
    for k in range(na):
        out += ["A2 track %d" % k, "A3 track %d" % k, "A4 track %d" % k]
    return out


def verify(ff, srcpath, outpath, ranges, op_id, work, evidence_path=None, use_cache=True, expect_plan=None):
    """Runs every check. Returns the evidence document. A check that did not run is reported as missing by check_evidence (never as a pass)."""
    t_all = time.time()
    os.makedirs(work, exist_ok=True)
    res, timing = [], {}
    res_dir = tempfile.mkdtemp(prefix="v21-", dir=work)

    def add(i, ok, detail):
        res.append({"id": i, "status": "PASS" if ok else "FAIL", "detail": detail})

    def clock(name, t0):
        timing[name] = round(time.time() - t0, 2)

    try:
        ffm = ffbin(ff, "ffmpeg")
        t0 = time.time()
        src_id, out_id = identity(srcpath), identity(outpath)
        clock("identity", t0)
        t0 = time.time()
        src, (s_sps, s_pps), hit = load_source(ff, srcpath, src_id["sha256"], work, use_cache)
        timing["source_cache_hit"] = hit
        clock("source_scan_and_params", t0)
        na = len(src.audio)
        plan = plan_of(src, ranges, na)
        segs, pos_map, joins, copied, encoded = segment_map(src, ranges)
        expected = len(pos_map)
        plan_mismatch = expect_plan is not None and canon(expect_plan) != canon(plan)
        add("S1 source: access units == packets", au_ok(src.info), "au_packet_mismatch=%s" % src.info.get("au_packet_mismatch", "missing"))
        t0 = time.time()
        try:
            out = sp.Src(ff, outpath)
        except Exception as e:
            add("I1 full decode of every stream without errors", False, "the result cannot be analysed: %s" % str(e)[:120])
            return finish(res, VERSION, op_id, src_id, out_id, plan, outpath, srcpath, evidence_path, timing, t_all, na, {"expected_frames": expected})
        clock("result_scan", t0)
        add("S1 result: access units == packets", au_ok(out.info), "au_packet_mismatch=%s" % out.info.get("au_packet_mismatch", "missing"))

        # ---- the four independent decode jobs run in a BOUNDED pool (at most 3 ffmpeg decoders at a time): the result decode (video md5 + every audio track as PCM
        # + the error check of ALL streams), the source frames of the copied spans, the PSNR comparison of the re-encoded spans, the source audio of the spans -----
        spans = [(src.time_of(src.frame_at_or_after(a)), src.time_of(src.frame_at_or_after(b))) for a, b in ranges]
        pcm_res = [os.path.join(res_dir, "res-a%d.pcm" % k) for k in range(len(out.audio))]

        def timed(name, fn):
            t = time.time()
            r = fn()
            timing[name] = round(time.time() - t, 2)
            return r

        def job_result():
            cmd = [ffm, "-hide_banner", "-v", "error", "-nostdin", "-i", outpath, "-map", "0:v:0", "-f", "framemd5", "-"]
            for k, f in enumerate(pcm_res):
                cmd += ["-map", "0:a:%d" % k, "-ac", "1", "-ar", str(PCM_RATE), "-f", "s16le", f]
            rc_, so_, err_, _ = run(cmd, check=False)
            return rc_, so_, err_

        def job_copy():
            outl, pos_ = [], 0
            for kind, x, y, _why in segs:
                n = y - x
                if kind == "copy":
                    cmdv = [ffm, "-hide_banner", "-v", "error", "-nostdin", "-ss", "%.6f" % (src.pres[x] - 0.25 * src.dt), "-i", srcpath, "-map", "0:v:0", "-frames:v", str(n), "-f", "framemd5", "-"]
                    rc_c, so_c, err_c, _ = run(cmdv, check=False)
                    srows_ = sorted((float(l.split(",")[2]), l.split(",")[5].strip()) for l in so_c.decode().splitlines() if l.strip() and not l.startswith("#"))
                    outl.append((pos_, n, rc_c, srows_))
                pos_ += n
            return outl

        def job_psnr():
            outl, pos_ = [], 0
            stat_ = os.path.join(res_dir, "psnr.log")
            for kind, x, y, why in segs:
                n = y - x
                if kind == "encode":
                    if pos_ >= out.n:
                        outl.append((pos_, n, None, []))
                    else:
                        flt = ("[0:v:0]trim=end_frame=%d,format=yuv420p,setpts=PTS-STARTPTS[a];[1:v:0]trim=end_frame=%d,format=yuv420p,setpts=PTS-STARTPTS[b];[a][b]psnr=stats_file=%s" % (n, n, os.path.basename(stat_)))
                        rc_p, _, err_p, _ = run([ffm, "-hide_banner", "-v", "error", "-nostdin", "-ss", "%.6f" % (src.pres[x] - 0.25 * src.dt), "-i", srcpath,
                                                 "-ss", "%.6f" % (out.pres[pos_] - 0.25 * src.dt), "-i", outpath, "-filter_complex", flt, "-f", "null", "-"], check=False, cwd=res_dir)
                        vals_ = []
                        try:
                            for ln in open(stat_, encoding="utf-8"):
                                m = re.search(r"psnr_avg:(\S+)", ln)
                                if m:
                                    vals_.append(100.0 if m.group(1) == "inf" else float(m.group(1)))
                            os.remove(stat_)
                        except OSError:
                            pass
                        outl.append((pos_, n, rc_p, vals_))
                pos_ += n
            return outl

        def job_srcpcm():
            outl = []
            for j, (sa, sb) in enumerate(spans):
                files = [os.path.join(res_dir, "src-s%d-a%d.pcm" % (j, k)) for k in range(na)]
                cmd = [ffm, "-hide_banner", "-v", "error", "-nostdin", "-ss", "%.6f" % sa, "-t", "%.6f" % (sb - sa), "-i", srcpath]
                for k, f in enumerate(files):
                    cmd += ["-map", "0:a:%d" % k, "-ac", "1", "-ar", str(PCM_RATE), "-f", "s16le", f]
                if na:
                    run(cmd, check=False)
                outl.append([read_pcm(f) for f in files])
            return outl

        t0 = time.time()
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
            f_res = pool.submit(timed, "decode_result_all", job_result)
            f_cpy = pool.submit(timed, "decode_copy_source", job_copy)
            f_psn = pool.submit(timed, "decode_psnr_pairs", job_psnr)
            f_aud = pool.submit(timed, "decode_audio_source", job_srcpcm)
            (rc, so, err), copy_jobs, psnr_jobs, src_pcm = f_res.result(), f_cpy.result(), f_psn.result(), f_aud.result()
        clock("decode_phase_wall", t0)
        rows = []
        for ln in so.decode().splitlines():
            if ln.startswith("#") or not ln.strip():
                continue
            p = [x.strip() for x in ln.split(",")]
            rows.append((float(p[2]), p[5]))
        rows.sort()
        add("I1 full decode of every stream without errors", rc == 0 and not err.strip() and len(pcm_res) == na,
            "rc=%d, stderr bytes=%d, decoded streams: 1 video + %d audio of the %d required" % (rc, len(err.strip()), len(pcm_res), na))
        add("I1 decoded frames == packets == expected (measured)", len(rows) > 0 and len(rows) == out.n == expected, "decoded %d, packets %d, expected %d" % (len(rows), out.n, expected))
        grid = out.n > 1 and all(abs((out.pres[i + 1] - out.pres[i]) - src.dt) < 2e-6 for i in range(out.n - 1)) and out.pres[0] >= -1e-6
        add("I2 presentation grid", grid, "regular, no gap, no duplicate; first %.6f s, frame duration %.6f s" % (out.pres[0] if out.n else -1, src.dt))
        out_md5 = dict(enumerate(r[1] for r in rows))

        # ---- I3: every copied frame compared (decoded md5), source decoded only for the copied spans ------------------------------------------------------------
        frame_ok = [None] * expected
        interior_n, interior_bad = 0, 0
        for pos_, n, rc_c, srows in copy_jobs:
            for i in range(n):
                same = rc_c == 0 and i < len(srows) and out_md5.get(pos_ + i) == srows[i][1]
                frame_ok[pos_ + i] = bool(same)
                interior_bad += 0 if same else 1
            interior_n += n
        planned_copy = sum(y - x for k, x, y, _ in segs if k == "copy")
        add("I3 copied interior", interior_bad == 0 and interior_n == planned_copy, "%d frames compared (every copied frame), %d differ, %d planned" % (interior_n, interior_bad, planned_copy))

        # ---- I4: PSNR of every re-encoded frame, both sides seeked to the span (never decoded from frame 0) ---------------------------------------------------
        worst_mean, worst_min, cmp_n, plan_n, bad_cnt = None, None, 0, 0, False
        for pos_, n, rc_p, vals in psnr_jobs:
            plan_n += n
            if rc_p is None:                      # the result is shorter than the plan: nothing to compare here
                bad_cnt = True
                continue
            cmp_n += len(vals)
            if rc_p != 0 or len(vals) != n:
                bad_cnt = True
            for i in range(n):
                frame_ok[pos_ + i] = bool(i < len(vals) and vals[i] >= MIN_FRAME_DB)
            if vals:
                m_, mn_ = sum(vals) / len(vals), min(vals)
                worst_mean = m_ if worst_mean is None else min(worst_mean, m_)
                worst_min = mn_ if worst_min is None else min(worst_min, mn_)
        ok = (plan_n == 0) or (not bad_cnt and cmp_n == plan_n and worst_mean is not None and worst_mean >= MEAN_DB and worst_min >= MIN_FRAME_DB)
        add("I4 re-encoded frames", ok, "mean >= %.0f dB per segment AND every frame >= %.0f dB; planned %d, compared %d, worst segment mean %s, worst single frame %s" % (
            MEAN_DB, MIN_FRAME_DB, plan_n, cmp_n, "n/a" if worst_mean is None else "%.1f" % worst_mean, "n/a" if worst_min is None else "%.1f" % worst_min))

        # ---- I5: the content around every join, from the per-frame verdicts above (copy: identical; encode: >= 38 dB) ---------------------------------------------
        jbad = [j for j in joins for k in range(max(0, j - 2), min(expected, j + 2)) if frame_ok[k] is not True]
        add("I5 content at every join", not jbad and all(v is not None for v in frame_ok), "%d joins, frames j-2..j+1 each verified against the source; bad frames near joins: %d" % (len(joins), len(set(jbad))))

        # ---- P1 / P2 ------------------------------------------------------------------------------------------------------------------------------------------
        t0 = time.time()
        o_sps, o_pps = parameter_sets(ff, outpath, res_dir)
        s_crit = distinct([{k: s.get(k) for k in CRITICAL_SPS} for s in s_sps], CRITICAL_SPS)
        add("P1 SPS", sps_set_ok(s_sps, o_sps), "every SPS of the result carries the source's decoder-critical fields; source SPS %d (distinct critical sets %d), result SPS %d" % (len(s_sps), len(s_crit), len(o_sps)))
        add("P1 PPS", pps_set_ok(s_pps, o_pps), "every PPS of the result carries the source's PPS fields; source PPS %d, result PPS %d" % (len(s_pps), len(o_pps)))
        v, ov = src.v, out.v
        same = all(v.get(k) == ov.get(k) for k in ("profile", "pix_fmt", "width", "height", "color_range", "color_space", "color_transfer", "color_primaries", "field_order"))
        add("P2 stream parameters", same, "profile, pix_fmt, size, colour, field order equal to the source" if same else "; ".join("%s %s->%s" % (k, v.get(k), ov.get(k)) for k in ("profile", "pix_fmt", "color_range", "color_space") if v.get(k) != ov.get(k)))
        ref, cur = sp.sps_fields(ff, srcpath), sp.sps_fields(ff, outpath)
        diffs = {k: [ref.get(k), cur.get(k)] for k in sp.CRITICAL if ref.get(k) != cur.get(k)}
        add("P2 trace-based SPS fields", fields_ok(ref, cur), "measured on both sides (%d / %d fields) and equal; differences %s" % (len(ref), len(cur), diffs))
        clock("parameters", t0)

        # ---- audio ---------------------------------------------------------------------------------------------------------------------------------------------
        t0 = time.time()
        oa = out.audio
        s_streams = [s for s in probe_streams(ff, srcpath) if s.get("codec_type") == "audio"]
        o_streams = [s for s in probe_streams(ff, outpath) if s.get("codec_type") == "audio"]
        o_all = probe_streams(ff, outpath)
        stream_counts_ok = sum(1 for s in o_all if s.get("codec_type") == "video") == 1 and len(o_streams) == na
        add("A1 audio tracks kept", len(oa) == na and stream_counts_ok and all(o["sample_rate"] == s["sample_rate"] and o["channels"] == s["channels"] and o["codec"] == s["codec"] for o, s in zip(oa, src.audio)),
            "source %d tracks, result %d audio and %d video streams" % (na, len(o_streams), sum(1 for s in o_all if s.get("codec_type") == "video")))
        planned_len = sum(sb - sa for sa, sb in spans)
        for k in range(na):
            if len(oa) != na or k >= len(o_streams) or k >= len(s_streams):
                for cid in ("A2 track %d", "A3 track %d", "A4 track %d"):
                    add(cid % k, False, "track missing in the result")
                continue
            # identity (A4): number, codec, layout, rate and tags equal to the source track with the same number
            def ident(s):
                t = s.get("tags") or {}
                return {"codec": s.get("codec_name"), "rate": s.get("sample_rate"), "channels": s.get("channels"), "layout": s.get("channel_layout"),
                        "lang": t.get("language"), "handler": t.get("handler_name"), "title": t.get("title")}
            ia, ib = ident(s_streams[k]), ident(o_streams[k])
            add("A4 track %d" % k, ia == ib, "track number and identity (codec, layout, rate, tags) %s" % ("equal" if ia == ib else "differ: %s vs %s" % (ia, ib)))
            res_pcm = read_pcm(pcm_res[k]) if k < len(pcm_res) else array.array("h")
            start_k = float(o_streams[k].get("start_time") or 0.0)
            classes, o_pos = [], 0.0
            silent_src_all = all(len(src_pcm[j][k]) > 0 and max(abs(v) for v in src_pcm[j][k]) == 0 for j in range(len(spans)))
            for j, (sa, sb) in enumerate(spans):
                d = sb - sa
                for off, ln in windows_for_span(d):
                    xi, n = int(round(off * PCM_RATE)), int(round(ln * PCM_RATE))
                    x = src_pcm[j][k][xi: xi + n]
                    yi = int(round((o_pos + off - start_k) * PCM_RATE))
                    y = res_pcm[yi: yi + n] if yi >= 0 else array.array("h")
                    front = CODEC_SPILL if edge_active(src_pcm, j, k, xi - CODEC_SPILL, xi) else 0
                    back = CODEC_SPILL if edge_active(src_pcm, j, k, xi + n, xi + n + CODEC_SPILL) else 0
                    classes.append(classify_window(x, y, front, back)[0])
                o_pos += d
            res_all_silent = len(res_pcm) > 0 and max(abs(v) for v in res_pcm) <= SILENT_PEAK
            ok, why, counts = track_verdict(classes, silent_src_all, res_all_silent)
            add("A2 track %d" % k, ok, "%s; windows %s" % (why, json.dumps(counts, sort_keys=True)))
            # structure (A3): start within 2 ms of the video start, length within one frame + one AAC frame, packet count plausible
            a_start = float(oa[k].get("start_time") or 0)
            v_start = float(ov.get("start_time") or 0)
            rc_l, o_l, _, _ = run([ffbin(ff, "ffprobe"), "-v", "error", "-select_streams", "a:%d" % k, "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0", outpath], check=False)
            last, npk = 0.0, 0
            for ln in o_l.decode().splitlines():
                p = ln.split(",")
                try:
                    last = max(last, float(p[0]) + float(p[1]))
                    npk += 1
                except (ValueError, IndexError):
                    pass
            sr = float(ia["rate"] or 48000)
            exp_pk = planned_len * sr / 1024.0
            ok3 = rc_l == 0 and abs(a_start - v_start) <= AUDIO_TOL_MS / 1000 + 1e-6 and abs(last - planned_len) <= src.dt + 0.025 and abs(npk - exp_pk) <= 3
            add("A3 track %d" % k, ok3, "start %.4f s vs video %.4f s, length %.3f s vs planned %.3f s, %d packets (about %.1f expected)" % (a_start, v_start, last, planned_len, npk, exp_pk))
        clock("audio", t0)

        # ---- X1: nothing moved while we looked ----------------------------------------------------------------------------------------------------------------
        t0 = time.time()
        src_id2, out_id2 = identity(srcpath), identity(outpath)
        stable = src_id2["sha256"] == src_id["sha256"] and out_id2["sha256"] == out_id["sha256"] and src_id2["bytes"] == src_id["bytes"] and out_id2["bytes"] == out_id["bytes"]
        add("X1 source and result unchanged during the verification", stable and not plan_mismatch,
            "source and result re-hashed after the checks: %s; plan %s the announced plan" % ("identical" if stable else "CHANGED", "differs from" if plan_mismatch else "equals"))
        clock("identity_after", t0)
        return finish(res, VERSION, op_id, src_id, out_id, plan, outpath, srcpath, evidence_path, timing, t_all, na, {"expected_frames": expected, "frames_copied": copied, "frames_encoded": encoded, "joins": len(joins)})
    except Exception as e:                        # a validator that crashes must REJECT, never raise into the caller
        add("X0 validator error", False, "%s: %s" % (type(e).__name__, str(e)[:160]))
        lc = locals()
        return finish(res, VERSION, op_id, lc.get("src_id") or {}, lc.get("out_id") or {}, lc.get("plan") or {}, outpath, srcpath, evidence_path, timing, t_all, lc.get("na") or 0, {})
    finally:
        shutil.rmtree(res_dir, ignore_errors=True)


def finish(res, version, op_id, src_id, out_id, plan, outpath, srcpath, evidence_path, timing, t_all, na, facts):
    req = required_checks(na)
    # a duplicated id keeps the WORST status; the required list is judged by check_evidence, not here
    by_id = {}
    for r in res:
        if r["id"] not in by_id or r["status"] == "FAIL":
            by_id[r["id"]] = r
    missing = [c for c in req if c not in by_id]
    overall = "PASS" if res and not missing and all(r["status"] == "PASS" for r in res) else "FAIL"
    timing["total_s"] = round(time.time() - t_all, 2)
    doc = {"schema": 2, "overall": overall, "validator": {"version": version, "script_sha256": sha256_file(os.path.abspath(__file__)), "helpers_sha256": helpers_digest()}, "op_id": op_id,
           "source": src_id, "result": out_id, "plan": plan, "plan_sha256": hashlib.sha256(canon(plan).encode()).hexdigest(), "required_checks": req,
           "missing_checks": missing, "checks": res, "facts": facts, "timing_s": timing, "created_ns": time.time_ns()}
    if evidence_path:
        atomic_write_json(evidence_path, doc)
        write_seal(evidence_path, doc)
    return doc


def write_seal(evidence_path, doc):
    """A flat key=value summary next to the evidence (read by the Rust publisher, which parses no JSON). It is written AFTER the evidence and names the evidence's
    SHA-256, so a seal of other evidence, or evidence edited after sealing, does not match."""
    ranges = ",".join("%d-%d" % (a, b) for a, b in doc.get("plan", {}).get("ranges_ms", []))
    passed = sum(1 for c in doc["checks"] if c["status"] == "PASS")
    lines = ["schema=2", "validator=" + doc["validator"]["version"], "script_sha256=" + doc["validator"]["script_sha256"], "helpers_sha256=" + doc["validator"]["helpers_sha256"], "op_id=" + str(doc.get("op_id")),
             "overall=" + doc["overall"], "source_sha256=" + str(doc["source"].get("sha256")), "source_bytes=" + str(doc["source"].get("bytes")),
             "result_sha256=" + str(doc["result"].get("sha256")), "result_bytes=" + str(doc["result"].get("bytes")), "plan_sha256=" + str(doc.get("plan_sha256")),
             "frames_expected=" + str(doc.get("plan", {}).get("frames_expected")), "audio_tracks=" + str(doc.get("plan", {}).get("audio_tracks")), "ranges_ms=" + ranges,
             "required=%d" % len(doc["required_checks"]), "checks=%d" % len(doc["checks"]), "passed=%d" % passed, "missing=%d" % len(doc["missing_checks"]),
             "evidence_sha256=" + sha256_file(evidence_path)]
    d = os.path.dirname(os.path.abspath(evidence_path))
    fd, tmp = tempfile.mkstemp(prefix=".seal-", suffix=".tmp", dir=d)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines) + "\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, evidence_path + ".seal")
    except BaseException:
        try:
            os.remove(tmp)
        except OSError:
            pass
        raise


def check_evidence(evidence_path, srcpath, outpath, ranges, op_id, ff=None, work=None):
    """E1: the evidence must describe THIS operation, THIS source, THIS plan, THIS closed result, by THIS validator, with EVERY required check present and passed.
    Nothing is trusted from the file but its claims; the source and the result are re-hashed now (size and mtime alone are never accepted)."""
    try:
        d = json.load(open(evidence_path, encoding="utf-8"))
    except (OSError, ValueError):
        return False, "no readable evidence"
    if not op_id or len(op_id) < 8:
        return False, "no operation id given"
    if d.get("schema") != 2 or d.get("validator", {}).get("version") != VERSION:
        return False, "evidence of another validator version"
    if d["validator"].get("script_sha256") != sha256_file(os.path.abspath(__file__)) or d["validator"].get("helpers_sha256") != helpers_digest():
        return False, "the validator script or its helper modules changed since the evidence was written"
    if d.get("op_id") != op_id:
        return False, "operation id differs (stale evidence)"
    if d.get("overall") != "PASS":
        return False, "the evidence is not a PASS"
    na = d.get("plan", {}).get("audio_tracks", -1)
    req = required_checks(na) if isinstance(na, int) and na >= 0 else None
    if not req or d.get("required_checks") != req:
        return False, "the list of required checks is not the full list"
    ids = [c["id"] for c in d.get("checks", [])]
    for r in req:
        hits = [c for c in d["checks"] if c["id"] == r]
        if not hits or any(h["status"] != "PASS" for h in hits):
            return False, "required check missing or not passed: %s" % r
    if d.get("missing_checks"):
        return False, "checks were skipped"
    try:
        s_now, o_now = identity(srcpath), identity(outpath)
    except OSError:
        return False, "source or result unreadable"
    if s_now["sha256"] != d["source"]["sha256"] or s_now["bytes"] != d["source"]["bytes"]:
        return False, "the source differs from the verified source"
    if o_now["sha256"] != d["result"]["sha256"] or o_now["bytes"] != d["result"]["bytes"]:
        return False, "the result changed after it was verified"
    if ff is not None:
        try:
            src = Src2(ff, srcpath, load_cached_info(ff, srcpath, s_now["sha256"], work))
            plan = plan_of(src, ranges, len(src.audio))
        except Exception as e:
            return False, "the plan cannot be recomputed: %s" % str(e)[:80]
        if canon(plan) != canon(d["plan"]) or hashlib.sha256(canon(plan).encode()).hexdigest() != d.get("plan_sha256"):
            return False, "the plan differs from the verified plan"
    return True, "fresh and complete (%d required checks passed)" % len(req)


def load_cached_info(ff, path, sha, work):
    cf = os.path.join(work or tempfile.gettempdir(), "cache", "src-%s-%s.json" % (sha[:24], ANALYSIS))
    d = json.load(open(cf, encoding="utf-8"))
    if d.get("sha256") != sha:
        raise ValueError("cache of another source")
    return d["info"]


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("verify", "check-evidence"):
        p = sub.add_parser(name)
        for a in ("ffmpeg-dir", "src", "out", "ranges", "work", "report", "op-id"):
            p.add_argument("--" + a)
        p.add_argument("--no-cache", action="store_true")
    a = ap.parse_args()
    for k in ("src", "out", "work", "report", "ffmpeg_dir"):
        if getattr(a, k, None):
            setattr(a, k, os.path.abspath(getattr(a, k)).replace("\\", "/"))
    ranges = sp.parse_ranges(a.ranges) if a.ranges else []
    if a.cmd == "verify":
        if not a.op_id or len(a.op_id) < 8:
            print(json.dumps({"overall": "FAIL", "error": "--op-id is mandatory (the evidence is bound to the operation)"}))
            return 2
        doc = verify(a.ffmpeg_dir, a.src, a.out, ranges, a.op_id, a.work, a.report, use_cache=not a.no_cache)
        print(json.dumps({"overall": doc["overall"], "failed": [r for r in doc["checks"] if r["status"] == "FAIL"], "missing": doc["missing_checks"], "timing_s": doc["timing_s"], "facts": doc["facts"]}, indent=1))
        return 0 if doc["overall"] == "PASS" else 1
    ok, why = check_evidence(a.report, a.src, a.out, ranges, a.op_id, a.ffmpeg_dir, a.work)
    print(json.dumps({"fresh": ok, "why": why}))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
