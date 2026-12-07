#!/usr/bin/env python3
"""Task 022 - SMART-RECOVERY-R and SMART-PUBLISH-R: the work -> candidate -> validation -> publication contract of `mf-smartrender`, on SYNTHETIC material only.

CRITERIA (registered before the official run)
  Every scenario starts with an EMPTY `*-smart-experimental` folder and ends with these facts checked (not assumed):
    * a published clip exists ONLY in the scenarios that are expected to publish, and then it is exactly the validated candidate (its SHA-256 equals the one reported);
    * no `.work-*` folder or candidate remains after a normal end (success, refusal, cancel); after a KILL exactly one `.work-*` folder of the killed run remains and
      NO process of that run is left (no ffmpeg / validator child: checked with the process list), and `--recover-only` removes that folder and nothing else;
    * a pre-existing file in the folder is never changed.
  SMART-RECOVERY-R   K1..K5  kill (TerminateProcess of the module only, children must die with the job) while: encoding / copying / muxing / validating / just before publication.
  SMART-PUBLISH-R    P1 normal run publishes a validated clip (exit 0, one file, hash equals the report);
                     P2 cancel during the work (exit 3, nothing published, nothing left);
                     P3 a validator that rejects (exit 4, nothing published, nothing left);
                     P4 a validator that FORGES a passing seal for other facts (exit 4, nothing published);
                     P5 the candidate is changed after it was validated (exit 4, nothing published);
                     P6 the source is changed while the operation runs (exit 4, nothing published);
                     P7 no validator configured (exit 4, nothing published);
                     P8 a file that already has the name of the clip is never replaced (unit-tested in Rust: `publishing_never_replaces...`; here: a stale file stays intact).
  A scenario that could not be set up is FAIL/BLOCKED, never PASS. Statuses: PASS / FAIL / BLOCKED / NOT RUN.

  python3 -I -X utf8 scripts/task022-smart-recovery.py --exe mf-smartrender.exe --ffmpeg-dir D --src SYNTH.mp4 --validator scripts/task022-verify.py --python PY --work W --out R.json
"""
import argparse, hashlib, json, os, shutil, subprocess, sys, time

RANGES = "3500-9000,12000-17000"


def sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for c in iter(lambda: f.read(1 << 22), b""):
            h.update(c)
    return h.hexdigest()


def procs():
    """-> list of (pid, name, commandline) of all processes."""
    out = subprocess.run(["powershell", "-NoProfile", "-Command",
                          "Get-CimInstance Win32_Process | ForEach-Object { '{0}|{1}|{2}' -f $_.ProcessId, $_.Name, $_.CommandLine }"],
                         capture_output=True, text=True, timeout=60).stdout
    rows = []
    for ln in out.splitlines():
        p = ln.split("|", 2)
        if len(p) == 3 and p[0].isdigit():
            rows.append((int(p[0]), p[1], p[2]))
    return rows


def leaked(marker):
    return [(pid, name) for pid, name, cl in procs() if marker.lower() in (cl or "").lower() and (name.lower() in ("ffmpeg.exe", "ffprobe.exe") or name.lower().startswith("python"))]


def listing(d):
    return sorted(os.listdir(d)) if os.path.isdir(d) else []


class Ctx:
    pass


def start(c, extra, exp, src=None, env_extra=None):
    cmd = [c.exe, "--ffmpeg-dir", c.ffmpeg, "--src", src or c.src, "--ranges", RANGES, "--experimental-dir", exp] + extra
    return subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def validator_args(c, script=None):
    return ["--validator-python", c.python, "--validator-script", script or c.validator]


def wait_marker(exp, stage, timeout=240):
    t0 = time.time()
    while time.time() - t0 < timeout:
        for d in listing(exp):
            if d.startswith(".work-") and os.path.exists(os.path.join(exp, d, "HOLD-" + stage)):
                return os.path.join(exp, d)
        time.sleep(0.2)
    return None


def fresh(c, name):
    d = os.path.join(c.work, name + "-smart-experimental")
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    return d


def clips(exp):
    return [f for f in listing(exp) if f.endswith(".mp4")]


def kill_case(c, key, stage):
    exp = fresh(c, key)
    sentinel = os.path.join(exp, "preexisting.mp4")
    open(sentinel, "wb").write(b"a clip that was there before")
    p = start(c, validator_args(c) + ["--hold-at", stage], exp)
    wd = wait_marker(exp, stage)
    if not wd:
        p.kill()
        return {"status": "BLOCKED", "detail": "the module never reached stage '%s'" % stage}
    marker = os.path.basename(wd)
    pid = p.pid
    subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
    p.wait(timeout=30)
    time.sleep(3.0)                                   # the job closes with the module: children end within moments
    left = leaked(os.path.dirname(os.path.dirname(wd)) if False else exp)
    leftovers = [d for d in listing(exp) if d.startswith(".work-")]
    checks = {"no_clip_published": clips(exp) == ["preexisting.mp4"], "exactly_one_work_folder": leftovers == [marker], "no_child_process_left": not left,
              "preexisting_untouched": open(sentinel, "rb").read() == b"a clip that was there before"}
    r = subprocess.run([c.exe, "--ffmpeg-dir", c.ffmpeg, "--experimental-dir", exp, "--recover-only"], capture_output=True, text=True, timeout=120)
    rec = {}
    try:
        rec = json.loads(r.stdout)
    except ValueError:
        pass
    after = listing(exp)
    checks["recovery_removed_one"] = rec.get("removed") == 1 and not [d for d in after if d.startswith(".work-")]
    checks["recovery_kept_the_clip"] = after == ["preexisting.mp4"]
    ok = all(checks.values())
    return {"status": "PASS" if ok else "FAIL", "stage": stage, "checks": checks, "leaked": left}


def kill_while_validator_runs(c, key):
    """K6: the validator (and the ffmpeg processes it starts) is RUNNING when the module is killed; the job must take all of them down."""
    exp = fresh(c, key)
    open(os.path.join(exp, "preexisting.mp4"), "wb").write(b"a clip that was there before")
    p = start(c, validator_args(c), exp)
    t0, seen = time.time(), []
    while time.time() - t0 < 240 and not seen:
        seen = [(pid, name) for pid, name, cl in procs() if name.lower().startswith("python") and "task022-verify.py" in (cl or "") and exp.lower() in (cl or "").lower()]
        if p.poll() is not None:
            break
        time.sleep(0.3)
    if not seen:
        p.kill()
        return {"status": "BLOCKED", "detail": "the validator process was never observed running"}
    time.sleep(2.0)                                   # let it start its own ffmpeg children
    grand = [(pid, name) for pid, name, cl in procs() if name.lower() == "ffmpeg.exe" and exp.lower() in (cl or "").lower()]
    subprocess.run(["taskkill", "/F", "/PID", str(p.pid)], capture_output=True)
    p.wait(timeout=30)
    time.sleep(3.0)
    left = leaked(exp)
    r = subprocess.run([c.exe, "--ffmpeg-dir", c.ffmpeg, "--experimental-dir", exp, "--recover-only"], capture_output=True, text=True, timeout=120)
    rec = json.loads(r.stdout) if r.stdout.strip().startswith("{") else {}
    checks = {"validator_was_running": bool(seen), "no_clip_published": clips(exp) == ["preexisting.mp4"], "no_process_of_the_run_left": not left,
              "recovery_removed_one": rec.get("removed") == 1, "folder_clean_after_recovery": listing(exp) == ["preexisting.mp4"]}
    return {"status": "PASS" if all(checks.values()) else "FAIL", "checks": checks, "validator_pids": seen, "ffmpeg_grandchildren_seen": len(grand), "leaked": left}


def normal_end_checks(exp, expect_clip):
    names = listing(exp)
    return {"clips": [n for n in names if n.endswith(".mp4") and n != "preexisting.mp4"], "work_left": [n for n in names if n.startswith(".work-")]}


def main():
    ap = argparse.ArgumentParser()
    for n in ("exe", "ffmpeg-dir", "src", "validator", "python", "work", "out"):
        ap.add_argument("--" + n, required=True)
    a = ap.parse_args()
    if os.path.exists(a.out):
        raise SystemExit("refusing to overwrite " + a.out)
    c = Ctx()
    c.exe, c.ffmpeg, c.src, c.validator, c.python, c.work = (os.path.abspath(x) if x != a.ffmpeg_dir else os.path.abspath(x) for x in (a.exe, a.ffmpeg_dir, a.src, a.validator, a.python, a.work))
    os.makedirs(c.work, exist_ok=True)
    res = {}

    for key, stage in (("K1-encode", "encode"), ("K2-copy", "copy"), ("K3-mux", "mux"), ("K4-validate", "validate"), ("K5-prepublish", "prepublish")):
        res[key] = kill_case(c, key, stage)
        print(key, res[key]["status"], res[key].get("checks"))

    res["K6-validator-running"] = kill_while_validator_runs(c, "K6")
    print("K6-validator-running", res["K6-validator-running"]["status"], res["K6-validator-running"].get("checks"))

    # P1 normal
    exp = fresh(c, "P1")
    open(os.path.join(exp, "preexisting.mp4"), "wb").write(b"old")
    r = subprocess.run([c.exe, "--ffmpeg-dir", c.ffmpeg, "--src", c.src, "--ranges", RANGES, "--experimental-dir", exp] + validator_args(c), capture_output=True, text=True, timeout=900)
    n = normal_end_checks(exp, True)
    rep = {}
    try:
        rep = json.loads(r.stdout)
    except ValueError:
        pass
    ok = r.returncode == 0 and len(n["clips"]) == 1 and not n["work_left"] and rep.get("validated", {}).get("checks_passed") == 23 \
        and n["clips"] and sha(os.path.join(exp, n["clips"][0])) == rep.get("validated", {}).get("result_sha256") and open(os.path.join(exp, "preexisting.mp4"), "rb").read() == b"old"
    res["P1-normal"] = {"status": "PASS" if ok else "FAIL", "exit": r.returncode, **n, "stderr": r.stderr[-200:]}

    def expect_refusal(key, extra, code, src=None, hold=None, action=None):
        exp = fresh(c, key)
        p = start(c, extra, exp, src=src)
        if hold:
            wd = wait_marker(exp, hold)
            if not wd:
                p.kill()
                res[key] = {"status": "BLOCKED", "detail": "stage '%s' not reached" % hold}
                return
            action(wd)
            open(os.path.join(wd, "RELEASE-" + hold), "w").write("go")
        try:
            out, err = p.communicate(timeout=900)
        except subprocess.TimeoutExpired:
            p.kill()
            res[key] = {"status": "FAIL", "detail": "timeout"}
            return
        n = normal_end_checks(exp, False)
        ok = p.returncode == code and not n["clips"] and not n["work_left"]
        res[key] = {"status": "PASS" if ok else "FAIL", "exit": p.returncode, "expected_exit": code, **n, "stderr": err.strip()[-260:]}

    expect_refusal("P2-cancel", validator_args(c) + ["--cancel-after-s", "2"], 3)
    # stub validators in the work folder
    stubs = os.path.join(c.work, "stubs")
    os.makedirs(stubs, exist_ok=True)
    for helper in ("task020-smart-poc.py", "task020-gop-scan.py"):          # the stubs sit beside copies of the helper modules, so the module reaches the SEAL check
        shutil.copyfile(os.path.join(os.path.dirname(os.path.abspath(c.validator)), helper), os.path.join(stubs, helper))
    rej = os.path.join(stubs, "reject.py")
    open(rej, "w").write("import sys\nprint('{\"overall\":\"FAIL\"}')\nsys.exit(1)\n")
    forge = os.path.join(stubs, "forge.py")
    open(forge, "w").write(
        "import sys,os\na=sys.argv\nop=a[a.index('--op-id')+1];rp=a[a.index('--report')+1]\nopen(rp,'w').write('{}')\n"
        "L=['schema=2','validator=task022-verify v2.1','script_sha256=00','op_id='+op,'overall=PASS','source_sha256=00','source_bytes=1','result_sha256=00','result_bytes=1',"
        "'ranges_ms=1-2','frames_expected=1','audio_tracks=1','required=17','checks=17','passed=17','missing=0','evidence_sha256=00']\n"
        "open(rp+'.seal','w').write('\\n'.join(L)+'\\n')\nprint('{\"overall\":\"PASS\"}')\n")
    expect_refusal("P3-validator-rejects", validator_args(c, rej), 4)
    expect_refusal("P4-forged-seal", validator_args(c, forge), 4)

    def change_candidate(wd):
        with open(os.path.join(wd, "candidate.work"), "ab") as f:
            f.write(b"\x00")
    expect_refusal("P5-candidate-changed-after-validation", validator_args(c) + ["--hold-at", "prepublish"], 4, hold="prepublish", action=change_candidate)
    srccopy = os.path.join(c.work, "source-copy.mp4")
    shutil.copyfile(c.src, srccopy)

    def change_source(wd):
        with open(srccopy, "ab") as f:
            f.write(b"\x00")
    expect_refusal("P6-source-changed-during-the-operation", validator_args(c) + ["--hold-at", "validate"], 4, src=srccopy, hold="validate", action=change_source)
    expect_refusal("P7-no-validator", [], 4)
    # P8: stale file with a name of the same family stays intact (never touched by a run or by recovery)
    exp = fresh(c, "P8")
    stale = os.path.join(exp, "clip-smart-stale.mp4")
    open(stale, "wb").write(b"stale")
    subprocess.run([c.exe, "--ffmpeg-dir", c.ffmpeg, "--experimental-dir", exp, "--recover-only"], capture_output=True, text=True, timeout=120)
    res["P8-existing-file-intact"] = {"status": "PASS" if open(stale, "rb").read() == b"stale" else "FAIL"}

    allok = all(v["status"] == "PASS" for v in res.values())
    doc = {"task": "task022", "scenarios": "SMART-RECOVERY-R + SMART-PUBLISH-R", "exe_sha256": sha(c.exe), "ranges": RANGES, "results": res, "overall": "PASS" if allok else "FAIL"}
    with open(a.out, "x", encoding="utf8") as f:
        json.dump(doc, f, indent=1)
    for k, v in res.items():
        print(k, v["status"])
    print("OVERALL", doc["overall"])
    return 0 if allok else 1


if __name__ == "__main__":
    sys.exit(main())
