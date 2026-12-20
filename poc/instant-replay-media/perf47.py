# Task 047 §5.4 — resource cost of Instant Replay on OWN synthetic sources (no real capture). Conditions:
#   A source without capture (the same generator and filters, output to null)     B active capture (NVENC -> one MP4, like a recording)
#   C Instant Replay (NVENC -> 1 s segments, ring of 20 segments)                  D Instant Replay while saving a 15 s clip (stream copy of the last 15 s)
# usage: perf47.py validate | run <A|B|C|D> <rep>        (every ffmpeg launch is counted by t47lib, limit 180)
import os, sys, time, json, subprocess, threading, glob
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'lib'))
import t47lib as L

PERF = os.path.join(L.RES, 'perf')
SAMPLER = os.path.join(L.T47, 'sampler.ps1')
RUN_SECONDS = 60
SAVE_AT = 38.0            # seconds after the start of the stream at which the Save command is issued (condition D)
SAVE_SECONDS = 15
RING = 20
PWSH = 'pwsh'


def source_args():
    a = ['-re', '-f', 'lavfi', '-i', 'testsrc2=s=%dx%d:r=%d:d=%d' % (L.W, L.H, L.FPS, RUN_SECONDS)]
    for t in range(3):
        a += ['-f', 'lavfi', '-i', L.aev(t, RUN_SECONDS)]
    a += ['-filter_complex', '[0:v]%s[v]' % L.video_filter(), '-map', '[v]', '-map', '1:a', '-map', '2:a', '-map', '3:a']
    return a


def encode_args(cond, outdir):
    if cond == 'A':
        return ['-c:v', 'rawvideo', '-c:a', 'pcm_s16le', '-f', 'null', '-']
    a = L.NV_ARGS + ['-g', '60', '-forced-idr', '1', '-force_key_frames', 'expr:gte(t,n_forced*1)', '-c:a', 'aac', '-b:a', '96k', '-ar', '48000', '-ac', '1']
    if cond == 'B':
        return a + ['-f', 'mp4', '-movflags', '+frag_keyframe+empty_moov+default_base_moof', os.path.join(outdir, 'capture.mp4')]
    # the continuous fMP4 muxer (variant F of the accuracy series): init.mp4 + 1 s fragments seg_NNNNN.m4s (init.mp4 is written to the working directory = outdir)
    return a + ['-f', 'hls', '-hls_time', '1', '-hls_segment_type', 'fmp4', '-hls_flags', 'independent_segments', '-hls_playlist_type', 'vod',
                '-hls_fmp4_init_filename', 'init.mp4', '-hls_segment_filename', os.path.join(outdir, 'seg_%05d.m4s'), os.path.join(outdir, 'index.m3u8')]


def sampler(pid, out, secs):
    return subprocess.Popen([PWSH, '-NoProfile', '-NonInteractive', '-File', SAMPLER, '-TargetPid', str(pid), '-Out', out, '-Seconds', str(secs)],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def ring_thread(outdir, stop, log):
    """Deletes segments older than RING (the controlled rotation of the buffer); bounded retries on a sharing violation."""
    while not stop.is_set():
        segs = sorted(glob.glob(os.path.join(outdir, 'seg_*.m4s')))
        for p in segs[:-RING]:
            for _ in range(5):
                try:
                    os.remove(p)
                    log.append(('deleted', os.path.basename(p), time.time()))
                    break
                except OSError:
                    time.sleep(0.1)
        time.sleep(0.25)


def newest_sealed(outdir):
    segs = sorted(glob.glob(os.path.join(outdir, 'seg_*.m4s')))
    if len(segs) < 2:
        return -1
    return int(os.path.basename(segs[-1])[4:9]) - 1      # the highest file is the one being written; every lower number is sealed (the ring deletes the oldest ones)


def run_condition(cond, rep):
    outdir = os.path.join(PERF, '%s%d' % (cond, rep))
    os.makedirs(outdir, exist_ok=True)
    for f in glob.glob(os.path.join(outdir, '*')):
        os.remove(f)
    if L.calls_used() >= L.LIMIT:
        raise SystemExit('call limit reached')
    args = ['-hide_banner', '-nostdin', '-y', '-loglevel', 'warning'] + source_args() + encode_args(cond, outdir)
    errf = open(os.path.join(outdir, 'ffmpeg.stderr.txt'), 'wb')
    t_start = time.time()
    proc = subprocess.Popen([L.FFMPEG] + [str(a) for a in args], stdout=subprocess.DEVNULL, stderr=errf, cwd=outdir)
    with open(L.CALLS, 'a', encoding='utf-8') as f:
        f.write(json.dumps({'n': L.calls_used() + 1, 'tag': 'perf-%s%d' % (cond, rep), 'rc': 'started', 'exe': 'ffmpeg.exe', 'args': [str(a) for a in args][:12]}) + '\n')
    samp = sampler(proc.pid, os.path.join(outdir, 'samples.csv'), RUN_SECONDS + 4)
    stop = threading.Event()
    log = []
    th = None
    if cond in ('C', 'D'):
        th = threading.Thread(target=ring_thread, args=(outdir, stop, log), daemon=True)
        th.start()
    save = {}
    seg1_seen = None
    while proc.poll() is None:
        now = time.time()
        if cond == 'D' and seg1_seen is None and os.path.exists(os.path.join(outdir, 'seg_00001.m4s')):
            seg1_seen = now        # segment 1 opens when the stream reaches 1.0 s
        if cond == 'D' and seg1_seen is not None and 'cmd_wall' not in save and now - seg1_seen + 1.0 >= SAVE_AT:
            save['cmd_wall'] = now
            save['T_stream_s'] = now - seg1_seen + 1.0          # stream time at which the command is accepted
            threading.Thread(target=do_save, args=(outdir, save), daemon=True).start()
        time.sleep(0.02)
    stop.set()
    t_end = time.time()
    errf.close()
    try:
        samp.wait(timeout=30)
    except subprocess.TimeoutExpired:
        samp.kill()
    rec = {'cond': cond, 'rep': rep, 'ffmpeg_rc': proc.returncode, 'wall_s': round(t_end - t_start, 2), 'save': save}
    if cond in ('C', 'D'):
        segs = sorted(glob.glob(os.path.join(outdir, 'seg_*.m4s')))
        rec['segments_left'] = len(segs)
        rec['segments_deleted'] = len([x for x in log if x[0] == 'deleted'])
        # continuity: the seal times of the segments still on disk (the ring keeps the last 20): the step between consecutive files must stay ~1 s
        mt = [os.path.getmtime(p) for p in segs]
        steps = [round(b - a, 3) for a, b in zip(mt, mt[1:])]
        rec['seal_step_max_s'] = max(steps) if steps else None
        rec['seal_step_min_s'] = min(steps) if steps else None
        rec['seal_steps'] = steps
    with open(os.path.join(PERF, 'perf.jsonl'), 'a', encoding='utf-8') as f:
        f.write(json.dumps(rec) + '\n')
    print(json.dumps({k: v for k, v in rec.items() if k != 'seal_steps'}), 'calls', L.calls_used(), flush=True)


def do_save(outdir, save):
    """The prototype of the Save Clip path: wait until the segment that contains T has been sealed, then stream-copy the last SAVE_SECONDS (whole GOPs, variant A1)."""
    T = save['T_stream_s']
    E = int(T)                                   # the last whole second before T (A1 snaps inward)
    first = E - SAVE_SECONDS
    t0 = time.time()
    while newest_sealed(outdir) < E - 1:
        time.sleep(0.02)
        if time.time() - t0 > 10:
            save['error'] = 'timeout waiting for the segment'
            return
    save['wait_for_seal_s'] = round(time.time() - t0, 3)
    out = os.path.join(outdir, 'clip.mp4')
    t1 = time.time()
    try:
        with open(out, 'wb') as o:               # Save Clip = byte concatenation of init.mp4 and the last whole fragments (no ffmpeg call, no encoder restart)
            o.write(open(os.path.join(outdir, 'init.mp4'), 'rb').read())
            for k in range(first, E):
                o.write(open(os.path.join(outdir, 'seg_%05d.m4s' % k), 'rb').read())
        save['rc'] = 0
    except OSError as e:
        save['rc'] = 1
        save['error'] = str(e)
    save['copy_s'] = round(time.time() - t1, 3)
    save['available_after_command_s'] = round(time.time() - save['cmd_wall'], 3)
    save['clip_bytes'] = os.path.getsize(out) if os.path.exists(out) else 0
    save['segments'] = [first, E]


if __name__ == '__main__':
    os.makedirs(PERF, exist_ok=True)
    if sys.argv[1] == 'validate':
        out = os.path.join(PERF, 'validate.csv')
        subprocess.run([PWSH, '-NoProfile', '-NonInteractive', '-File', SAMPLER, '-Validate', '-Out', out], timeout=120)
        print(open(out, encoding='utf-8').read()[-1500:])
    elif sys.argv[1] == 'run':
        run_condition(sys.argv[2], int(sys.argv[3]))
