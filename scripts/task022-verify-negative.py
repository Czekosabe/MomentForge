#!/usr/bin/env python3
"""Task 022 (VERIFY-NEG-R): positive and negative controls of the validator v2.1 (scripts/task022-verify.py), run on the SAME final validator.

RULES (registered before the official run)
  * The GOOD result must pass the positive control first (full verify = PASS and check-evidence = fresh). When it does not, the suite stops with BLOCKED: a negative control
    is meaningless against a reference that is not accepted.
  * Every negative case builds one deliberately broken result (or evidence) and names the check that must reject it. A case is EFFECTIVE only when that check (and not a
    random exception) is among the failing checks; a case that is accepted, or rejected only by an unrelated check, is NOT effective. A case that could not be built is FAIL.
  * Statuses: PASS (effective) / FAIL / BLOCKED / NOT RUN.
Classes covered: frame removed / duplicated / swapped, wrong time stamps (duplicate PTS, swapped PTS, video shifted), damaged payload with intact time stamps, truncation,
later SPS differs, PPS differs (logic), nothing measured (logic), audio track lost / swapped / shifted 5 ms and 22 ms / only one extra track shifted / signal lost in a short
window / noise in a digitally silent track / silent track truncated, old or foreign evidence (operation, source, plan, result, validator, missing checks, skipped checks),
source or result changed during the verification.

  python3 -I -X utf8 scripts/task022-verify-negative.py --ffmpeg-dir D --src SRC --good RESULT --ranges a-b,c-d --work W --report OUT.json [--only a,b]
"""
import argparse, copy, importlib.util, json, os, shutil, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("v21", os.path.join(HERE, "task022-verify.py"))
V = importlib.util.module_from_spec(spec)
spec.loader.exec_module(V)
sp, run, ffbin = V.sp, V.run, V.ffbin


def main():
    ap = argparse.ArgumentParser()
    for n in ("ffmpeg-dir", "src", "good", "ranges", "work", "report"):
        ap.add_argument("--" + n, required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    ff = os.path.abspath(a.ffmpeg_dir).replace("\\", "/")
    srcp, good, work = (os.path.abspath(x).replace("\\", "/") for x in (a.src, a.good, a.work))
    ranges = sp.parse_ranges(a.ranges)
    only = [x for x in a.only.split(",") if x]
    if os.path.exists(a.report):
        raise SystemExit("refusing to overwrite " + a.report)
    os.makedirs(work, exist_ok=True)
    ffm = ffbin(ff, "ffmpeg")
    base = [ffm, "-hide_banner", "-v", "error", "-y"]
    cases, t_start = [], time.time()
    vwork = os.path.join(work, "vwork")

    def finish(blocked=None):
        doc = {"validator": V.VERSION, "script_sha256": V.sha256_file(os.path.join(HERE, "task022-verify.py")), "blocked": blocked,
               "all_controls_effective": blocked is None and bool(cases) and all(c["status"] == "PASS" for c in cases), "seconds": round(time.time() - t_start, 1), "cases": cases}
        V.atomic_write_json(a.report, doc)
        print(json.dumps({"all_controls_effective": doc["all_controls_effective"], "blocked": blocked, "cases": [(c["id"], c["status"]) for c in cases]}, indent=1))
        return 0 if doc["all_controls_effective"] else 1

    # ---- positive control ------------------------------------------------------------------------------------------------------------------------------------
    ev_good = os.path.join(work, "ev-good.json")
    op = "neg-op-%d" % int(time.time())
    d0 = V.verify(ff, srcp, good, ranges, op, vwork, ev_good)
    ok_ev, why_ev = V.check_evidence(ev_good, srcp, good, ranges, op, ff, vwork)
    cases.append({"id": "POSITIVE-good-result", "expected_check": "all", "status": "PASS" if d0["overall"] == "PASS" and ok_ev else "FAIL",
                  "detail": "overall %s, evidence: %s; failing: %s" % (d0["overall"], why_ev, [r["id"] for r in d0["checks"] if r["status"] == "FAIL"])})
    if cases[0]["status"] != "PASS":
        return finish("the positive control failed: the reference result is not accepted; no negative control is meaningful")
    na = len(sp.Src(ff, srcp).audio) if False else d0["plan"]["audio_tracks"]
    src = V.Src2(ff, srcp, V.load_cached_info(ff, srcp, d0["source"]["sha256"], vwork))

    def want(name):
        return not only or name in only

    def broken(name, builder, expect):
        if not want(name):
            return
        path = os.path.join(work, name + ".mp4")
        try:
            builder(path)
        except Exception as e:
            cases.append({"id": name, "expected_check": expect, "status": "FAIL", "detail": "could not build the broken file: %s" % str(e)[:160]})
            return
        try:
            doc = V.verify(ff, srcp, path, ranges, "neg-op-" + name, vwork)
        except Exception as e:
            cases.append({"id": name, "expected_check": expect, "status": "FAIL", "detail": "the validator raised %s: %s (a control must be rejected by a CHECK, not by an exception)" % (type(e).__name__, str(e)[:120])})
            return
        failed = [r["id"] for r in doc["checks"] if r["status"] == "FAIL"]
        alts = expect.split("|")
        eff = any(f.startswith(x) for f in failed for x in alts) if expect != "ANY" else bool(failed)
        cases.append({"id": name, "expected_check": expect, "observed_failing_checks": failed, "status": "PASS" if eff else "FAIL",
                      "detail": "rejected by the targeted check" if eff else ("NOT DETECTED" if not failed else "rejected only by unrelated checks")})
        try:
            os.remove(path)
        except OSError:
            pass

    def copy_all(o, extra):
        run(base + ["-i", good, "-map", "0", "-c", "copy"] + extra + [o])

    # --- video: removed / duplicated / swapped frame ---------------------------------------------------------------------------------------------------------
    nv = ["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "10", "-b:v", "0", "-profile:v", "high", "-bf", "2", "-g", "1000", "-pix_fmt", "yuv420p"]
    broken("NEG-frame-removed", lambda o: copy_all(o, ["-bsf:v", "noise=drop='eq(n,45)'"]), "I1 decoded")
    broken("NEG-frame-duplicated", lambda o: run(base + ["-i", good, "-vf", "loop=loop=1:size=1:start=44", "-map", "0:v", "-map", "0:a"] + nv + ["-c:a", "copy", o]), "I1 decoded|I3|I4")
    broken("NEG-frame-swapped", lambda o: run(base + ["-i", good, "-filter_complex",
        "[0:v]trim=end_frame=50,setpts=PTS-STARTPTS[a];[0:v]trim=start_frame=51:end_frame=52,setpts=PTS-STARTPTS[b];[0:v]trim=start_frame=50:end_frame=51,setpts=PTS-STARTPTS[c];"
        "[0:v]trim=start_frame=52,setpts=PTS-STARTPTS[d];[a][b][c][d]concat=n=4:v=1:a=0[v]", "-map", "[v]", "-map", "0:a"] + nv + ["-c:a", "copy", o]), "I3|I4|I5")
    broken("NEG-pts-duplicate", lambda o: copy_all(o, ["-bsf:v", "setts=pts='if(eq(N,100),PTS-DURATION,PTS)'"]), "I2")
    broken("NEG-pts-swapped-content-order", lambda o: copy_all(o, ["-bsf:v", "setts=pts='if(eq(N,100),PTS+DURATION,if(eq(N,101),PTS-DURATION,PTS))'"]), "I3|I4|I5|I2")
    broken("NEG-video-shift-100ms", lambda o: copy_all(o, ["-bsf:v", "setts=ts=TS+0.1/TB"]), "A3")

    def damage(o):
        data = bytearray(open(good, "rb").read())
        mid = len(data) // 2
        for i in range(mid, mid + 4096):
            data[i] = (data[i] * 31 + 7) & 0xFF
        open(o, "wb").write(bytes(data))
    broken("NEG-damaged-payload-intact-pts", damage, "ANY")

    def trunc(o):
        data = open(good, "rb").read()
        open(o, "wb").write(data[: int(len(data) * 0.7)])
    broken("NEG-truncated", trunc, "ANY")

    # --- parameter sets ----------------------------------------------------------------------------------------------------------------------------------------
    def second_sps(o):
        import re
        _, ann, _, _ = run(base + ["-i", good, "-map", "0:v:0", "-c", "copy", "-bsf:v", "h264_mp4toannexb", "-f", "h264", "pipe:1"])
        starts = [m.start() for m in re.finditer(b"\x00\x00\x01", ann)] + [len(ann)]
        nals = list(zip(starts, starts[1:]))
        sps_i = [i for i, (x, y) in enumerate(nals) if ann[x + 3] & 0x1F == 7]
        x, y = nals[sps_i[-1]]
        mod = bytearray(ann[x:y])
        mod[4] = 77 if mod[4] != 77 else 100
        raw = os.path.join(work, "second-sps.h264")
        open(raw, "wb").write(bytes(ann[:x]) + bytes(mod) + bytes(ann[y:]))
        run(base + ["-r", "%s" % src.fps, "-i", raw, "-i", good, "-map", "0:v", "-map", "1:a", "-c", "copy", o])
    broken("NEG-later-sps-differs", second_sps, "P1 SPS")

    # --- audio -------------------------------------------------------------------------------------------------------------------------------------------------
    broken("NEG-audio-track-lost", lambda o: run(base + ["-i", good, "-map", "0:v", "-map", "0:a:0", "-map", "0:a:1", "-c", "copy", o]), "A1|I1 full")
    broken("NEG-audio-tracks-swapped", lambda o: run(base + ["-i", good, "-map", "0:v", "-map", "0:a:2", "-map", "0:a:1", "-map", "0:a:0", "-c", "copy", o]), "A2 track|A4 track")
    for ms in (5, 22, 23):
        broken("NEG-audio-shift-%dms-track0" % ms, lambda o, ms=ms: run(base + ["-i", good, "-filter_complex", "[0:a:0]adelay=%d:all=1[a0]" % ms, "-map", "0:v", "-map", "[a0]", "-map", "0:a:1", "-map", "0:a:2",
                                                                                 "-map_metadata:s:a", "0:s:a", "-c:v", "copy", "-c:a:0", "aac", "-b:a:0", "160k", "-c:a:1", "copy", "-c:a:2", "copy", o]), "A2 track 0")
    broken("NEG-audio-only-track2-shifted-5ms", lambda o: run(base + ["-i", good, "-filter_complex", "[0:a:2]adelay=5:all=1[a2]", "-map", "0:v", "-map", "0:a:0", "-map", "0:a:1", "-map", "[a2]",
                                                                      "-c:v", "copy", "-c:a:0", "copy", "-c:a:1", "copy", "-c:a:2", "aac", "-b:a:2", "160k", o]), "A2 track 2")
    broken("NEG-audio-signal-lost-in-a-short-fragment", lambda o: run(base + ["-i", good, "-filter_complex", "[0:a:0]volume='if(between(t,6,9),0,1)':eval=frame[a0]", "-map", "0:v", "-map", "[a0]", "-map", "0:a:1", "-map", "0:a:2",
                                                                              "-map_metadata:s:a", "0:s:a", "-c:v", "copy", "-c:a:0", "aac", "-b:a:0", "160k", "-c:a:1", "copy", "-c:a:2", "copy", o]), "A2 track 0")
    broken("NEG-audio-noise-in-the-silent-track", lambda o: run(base + ["-i", good, "-f", "lavfi", "-i", "anoisesrc=d=60:c=pink:r=48000:seed=5:a=0.05", "-filter_complex", "[1:a]aformat=channel_layouts=stereo[n]",
                                                                         "-map", "0:v", "-map", "0:a:0", "-map", "[n]", "-map", "0:a:2", "-c:v", "copy", "-c:a:0", "copy", "-c:a:1", "aac", "-b:a:1", "128k", "-c:a:2", "copy",
                                                                         "-t", "%.3f" % sum(b - a_ for a_, b in ranges), o]), "A2 track 1")
    broken("NEG-audio-noise-burst-inside-the-silent-track", lambda o: run(base + ["-i", good, "-f", "lavfi", "-i", "anoisesrc=d=60:c=pink:r=48000:seed=5:a=0.2", "-filter_complex",
                                                                                     "[1:a]volume='if(between(t,6,6.5),1,0)':eval=frame,aformat=channel_layouts=stereo[n]",
                                                                                     "-map", "0:v", "-map", "0:a:0", "-map", "[n]", "-map", "0:a:2", "-map_metadata:s:a", "0:s:a", "-c:v", "copy", "-c:a:0", "copy",
                                                                                     "-c:a:1", "aac", "-b:a:1", "128k", "-c:a:2", "copy", "-t", "%.3f" % sum(b - a_ for a_, b in ranges), o]), "A2 track 1")
    broken("NEG-audio-silent-track-truncated", lambda o: run(base + ["-i", good, "-filter_complex", "[0:a:1]atrim=duration=%.3f[s]" % (sum(b - a_ for a_, b in ranges) * 0.5), "-map", "0:v", "-map", "0:a:0", "-map", "[s]", "-map", "0:a:2",
                                                                      "-c:v", "copy", "-c:a:0", "copy", "-c:a:1", "aac", "-b:a:1", "128k", "-c:a:2", "copy", o]), "A3 track 1")

    # --- evidence (E1) and the immutability check (X1) ---------------------------------------------------------------------------------------------------------
    def ev_case(name, mutate, ev_kwargs=None, src_override=None, out_override=None, ranges_override=None, op_override=None):
        if not want(name):
            return
        p = os.path.join(work, name + ".json")
        d = copy.deepcopy(json.load(open(ev_good, encoding="utf-8")))
        mutate(d)
        json.dump(d, open(p, "w", encoding="utf-8"))
        ok, why = V.check_evidence(p, src_override or srcp, out_override or good, ranges_override or ranges, op_override if op_override is not None else op, ff, vwork)
        cases.append({"id": name, "expected_check": "E1", "status": "PASS" if not ok else "FAIL", "detail": ("refused: " + why) if not ok else "ACCEPTED (not effective)"})
    ev_case("E1-other-operation", lambda d: None, op_override="neg-op-other")
    ev_case("E1-no-operation-id", lambda d: None, op_override="")
    ev_case("E1-evidence-not-a-pass", lambda d: d.update(overall="FAIL"))
    ev_case("E1-skipped-check-missing", lambda d: d.update(checks=[c for c in d["checks"] if not c["id"].startswith("I4")]))
    ev_case("E1-required-list-shortened", lambda d: d.update(required_checks=d["required_checks"][:-3]))
    ev_case("E1-missing-checks-declared", lambda d: d.update(missing_checks=["A2 track 1"]))
    ev_case("E1-other-validator-version", lambda d: d["validator"].update(version="task021-verify v2"))
    ev_case("E1-validator-script-changed", lambda d: d["validator"].update(script_sha256="0" * 64))
    ev_case("E1-validator-helpers-changed", lambda d: d["validator"].update(helpers_sha256="0" * 64))
    ev_case("E1-plan-differs", lambda d: d["plan"].update(frames_expected=d["plan"]["frames_expected"] + 1))
    other_ranges = [(a_ + 0.5, b_) for a_, b_ in ranges]
    ev_case("E1-different-ranges-than-verified", lambda d: None, ranges_override=other_ranges)
    # a source of another content (one byte appended in a copy) and a result that changed after the verification
    s2 = os.path.join(work, "source-changed.mp4")
    r2 = os.path.join(work, "result-changed.mp4")
    if want("E1-source-differs"):
        shutil.copyfile(srcp, s2)
        with open(s2, "ab") as f:
            f.write(b"\x00")
        ev_case("E1-source-differs", lambda d: None, src_override=s2)
        os.remove(s2)
    if want("E1-result-changed-after-verification"):
        shutil.copyfile(good, r2)
        data = bytearray(open(r2, "rb").read())
        data[len(data) // 3] ^= 0x01
        open(r2, "wb").write(bytes(data))
        ev_case("E1-result-changed-after-verification", lambda d: None, out_override=r2)
        os.remove(r2)
    # a copy of the good file with a NEWER mtime but identical bytes must still be accepted by content (hash), and a stale mtime alone must not matter
    if want("E1-accepts-identical-bytes-at-a-new-time"):
        shutil.copyfile(good, r2)
        ok, why = V.check_evidence(ev_good, srcp, r2, ranges, op, ff, vwork)
        cases.append({"id": "E1-accepts-identical-bytes-at-a-new-time", "expected_check": "E1 (positive)", "status": "PASS" if ok else "FAIL", "detail": why})
        os.remove(r2)
    # X1: the source changes between the start and the end of the verification (monkeypatched identity: the second reading differs)
    if want("X1-source-changes-during-verification"):
        real, calls = V.identity, {"n": 0}

        def flaky(path):
            r = real(path)
            if path == srcp:
                calls["n"] += 1
                if calls["n"] >= 2:
                    r = dict(r, sha256="f" * 64)
            return r
        V.identity = flaky
        try:
            dd = V.verify(ff, srcp, good, ranges, "neg-op-x1", vwork)
        finally:
            V.identity = real
        x1 = [c for c in dd["checks"] if c["id"].startswith("X1")]
        cases.append({"id": "X1-source-changes-during-verification", "expected_check": "X1", "status": "PASS" if x1 and x1[0]["status"] == "FAIL" and dd["overall"] == "FAIL" else "FAIL", "detail": x1[0]["detail"] if x1 else "no X1 check"})
    # ---- logic-level controls (a check that measured nothing must fail; the L-154 parser item) ------------------------------------------------------------------
    if want("LOGIC-nothing-measured-is-a-fail"):
        ok = (not V.sps_set_ok([], [])) and (not V.pps_set_ok([], [])) and (not V.fields_ok({}, {})) and (not V.fields_ok({"profile_idc": 100}, {})) and V.fields_ok({"profile_idc": 100}, {"profile_idc": 100}) \
            and (not V.au_ok({})) and (not V.au_ok({"au_packet_mismatch": 3})) and V.au_ok({"au_packet_mismatch": 0}) and (not V.track_verdict([], False, False)[0]) \
            and (not V.track_verdict(["NO_DATA", "NO_DATA"], False, False)[0]) and (not V.track_verdict(["QUIET_UNRESOLVED"], False, False)[0]) and (not V.track_verdict(["AMBIGUOUS", "INCONCLUSIVE"], False, False)[0])
        cases.append({"id": "LOGIC-nothing-measured-is-a-fail", "expected_check": "P1/P2/S1/A2", "status": "PASS" if ok else "FAIL", "detail": "empty readings, a missing au_packet_mismatch, no windows, unresolved windows are all rejected"})
    if want("LOGIC-silent-window-codec-spill-rule"):
        # a digitally silent source window: noise in the first 300 samples is tolerated ONLY when the source has signal just before the window (front margin);
        # noise anywhere else - or at the edge without a neighbouring signal - is a broken silence
        n8 = 4000
        xs = [0] * n8
        spike_front = [500] * 300 + [0] * (n8 - 300)
        spike_back = [0] * (n8 - 300) + [500] * 300
        spike_mid = [0] * 2000 + [500] * 50 + [0] * (n8 - 2050)
        cw = V.classify_window
        ok = (cw(xs, spike_front, V.CODEC_SPILL, 0)[0] == "SILENT_KEPT" and cw(xs, spike_front, 0, 0)[0] == "SILENT_BROKEN"
              and cw(xs, spike_back, 0, V.CODEC_SPILL)[0] == "SILENT_KEPT" and cw(xs, spike_back, V.CODEC_SPILL, 0)[0] == "SILENT_BROKEN"
              and cw(xs, spike_mid, V.CODEC_SPILL, V.CODEC_SPILL)[0] == "SILENT_BROKEN" and cw(xs, [0] * n8, 0, 0)[0] == "SILENT_KEPT")
        cases.append({"id": "LOGIC-silent-window-codec-spill-rule", "expected_check": "A2", "status": "PASS" if ok else "FAIL", "detail": "spill allowed next to a signal only"})
    if want("LOGIC-audio-window-rules"):
        # what the track verdict accepts and rejects (the L-151 rules), on window classes
        v = V.track_verdict
        ok = (v(["MEASURED_OK"] * 2, False, False)[0]                                       # short range: min(3, 2 informative) = 2 measured
              and v(["MEASURED_OK"] * 3 + ["INCONCLUSIVE"] * 2, False, False)[0]            # >= 3 measured of 5
              and not v(["MEASURED_OK"] * 2 + ["INCONCLUSIVE"] * 3, False, False)[0]       # 2 < min(3, 5)
              and v(["SILENT_KEPT"] * 4, True, True)[0]                                      # digitally silent track, silence kept
              and not v(["SILENT_KEPT"] * 4, True, False)[0]                                 # ... but the result track has sound somewhere
              and not v(["SILENT_KEPT"] * 4, False, True)[0]                                 # silent windows only, source not proven silent everywhere
              and not v(["SILENT_BROKEN", "SILENT_KEPT"], True, True)[0]
              and not v(["MEASURED_OK"] * 5 + ["SIGNAL_LOST"], False, False)[0]
              and not v(["MEASURED_OK"] * 5 + ["MEASURED_BAD"], False, False)[0])
        cases.append({"id": "LOGIC-audio-window-rules", "expected_check": "A2", "status": "PASS" if ok else "FAIL", "detail": "rules of the L-151 criteria hold on window classes"})
    if want("LOGIC-pps-more-rbsp-data"):
        # PPS with and without the High-profile extension (transform_8x8_mode_flag): the parser must read the flag only when more RBSP data exists (L-154 item 5)
        def pps(bits):
            s = "".join(bits)
            s += "1"
            s += "0" * ((8 - len(s) % 8) % 8)
            return bytes([0x68]) + int(s, 2).to_bytes(len(s) // 8, "big")
        # pps_id ue=0 ('1'), sps_id ue=0 ('1'), entropy=1, bottom=0, slice_groups ue=0 ('1'), ref0 ue=0, ref1 ue=0, weighted_pred 0, bipred 00, qp se=0 '1' x3, deblock 1, constrained 0, redundant 0
        core = ["1", "1", "1", "0", "1", "1", "1", "0", "00", "1", "1", "1", "1", "0", "0"]
        plain = V.parse_pps(pps(core))
        ext = V.parse_pps(pps(core + ["1", "0", "0"]))          # transform_8x8 = 1, pic_scaling_matrix_present = 0, second_chroma_qp_index_offset se=0 ('1' written as trailing)
        ext0 = V.parse_pps(pps(core + ["0", "0", "1"]))         # transform_8x8 = 0
        ok = plain["transform_8x8"] == 0 and ext["transform_8x8"] == 1 and ext0["transform_8x8"] == 0 and plain["entropy_coding_mode"] == 1
        cases.append({"id": "LOGIC-pps-more-rbsp-data", "expected_check": "P1 PPS", "status": "PASS" if ok else "FAIL", "detail": "plain %s, extension on %s, extension off %s" % (plain["transform_8x8"], ext["transform_8x8"], ext0["transform_8x8"])})
        pa = V.parse_pps(pps(core)); pb = dict(pa, entropy_coding_mode=0)
        cases.append({"id": "LOGIC-pps-differs", "expected_check": "P1 PPS", "status": "PASS" if (V.pps_set_ok([pa], [pa]) and not V.pps_set_ok([pa], [pb]) and not V.pps_set_ok([pa], [pa, pb])) else "FAIL", "detail": "a result PPS with another entropy mode (CAVLC/CABAC) is rejected"})
    return finish()


if __name__ == "__main__":
    sys.exit(main())
