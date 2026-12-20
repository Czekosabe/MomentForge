# Task 047 experiment library (OUTSIDE the product tree). Synthetic data only: no capture of any real window, desktop, game, microphone or system sound.
# - run(): EVERY ffmpeg/ffprobe invocation is counted in results/calls.log; the frozen limit is 180 (PLAN.md); beyond it the call is refused (SystemExit).
# - session(): one synthetic "recording session": 1080p60 testsrc2 + 16 picture-id boxes (frame number in binary) + three audio tracks that are silent
#   except for a 20 ms tone burst in their own window of every 100 ms slot (game: 0-20 ms, messenger: 33-53 ms, microphone: 66-86 ms of the slot);
#   the frequency of the burst identifies the slot (500 + 100 * (slot mod 40) Hz), so absolute content time is known from the audio itself.
import os, sys, subprocess, time, json, struct, audioop

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))   # repository root (this file: poc/instant-replay-media/lib)
T47 = os.environ.get('MF_T47_DIR', os.path.join(ROOT, 'perf-results', 'task047'))   # working directory of a run (git-ignored); the scripts and PLAN.md are copied here
RES = os.path.join(T47, 'results')
FFDIR = os.path.join(ROOT, 'tools', 'ffmpeg-lgpl', 'n8.1', 'ffmpeg-n8.1-latest-win64-lgpl-shared-8.1', 'bin')
FFMPEG = os.path.join(FFDIR, 'ffmpeg.exe')
FFPROBE = os.path.join(FFDIR, 'ffprobe.exe')
CALLS = os.path.join(RES, 'calls.log')
LIMIT = 180
FPS = 60
W, H = 1920, 1080
TRACKS = ('game', 'messenger', 'microphone')
SLOT_WINDOWS = ((0.000, 0.020), (0.033, 0.053), (0.066, 0.086))   # seconds inside a 100 ms slot
NV_ARGS = ['-c:v', 'h264_nvenc', '-preset', 'p4', '-rc', 'cbr', '-bf', '0', '-b:v', '20000k', '-maxrate', '22000k', '-bufsize', '20000k',
           '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-color_range', 'tv']


def calls_used():
    return sum(1 for _ in open(CALLS, 'r', encoding='utf-8')) if os.path.exists(CALLS) else 0


def run(tag, exe, args, timeout=900, capture=True):
    """One counted invocation. Returns CompletedProcess (stdout/stderr bytes). The call is logged BEFORE it returns, also when it fails."""
    os.makedirs(RES, exist_ok=True)
    if calls_used() >= LIMIT:
        raise SystemExit('FFmpeg/ffprobe invocation limit %d reached (PLAN.md): the remaining experiments are NOT RUN' % LIMIT)
    t = time.time()
    p = subprocess.run([exe] + [str(a) for a in args], capture_output=capture, timeout=timeout)
    with open(CALLS, 'a', encoding='utf-8') as f:
        f.write(json.dumps({'n': calls_used() + 1, 'tag': tag, 'rc': p.returncode, 'secs': round(time.time() - t, 2),
                            'exe': os.path.basename(exe), 'args': [str(a) for a in args][:60]}) + '\n')
    return p


def ff(tag, args, timeout=900):
    p = run(tag, FFMPEG, ['-hide_banner', '-nostdin', '-y'] + list(args), timeout)
    return p


# ---- the synthetic session -------------------------------------------------------------------------------------------------------------------------
def video_filter():
    """testsrc2 with a 1920x120 strip at the top: 16 boxes of 120x120 px, box i white iff bit i of the frame number n is 1 (black otherwise)."""
    f = ['drawbox=x=0:y=0:w=%d:h=120:color=black:t=fill' % W]
    for i in range(16):
        f.append("drawbox=x=%d:y=0:w=120:h=120:color=white:t=fill:enable='gte(mod(floor(n/%d),2),1)'" % (i * 120, 2 ** i))
    return ','.join(f) + ',format=yuv420p'


def audio_expr(track, seconds, drop_after=None):
    """aevalsrc expression of one track: a 20 ms burst of frequency 500+100*(slot mod 40) Hz inside the track's window of every 100 ms slot."""
    a, b = SLOT_WINDOWS[track]
    gate = 'between(mod(t,0.1),%s,%s)' % (a, b)
    if drop_after is not None:
        gate = 'lt(t,%s)*%s' % (drop_after, gate)
    return '0.6*sin(2*PI*t*(500+100*mod(floor(t*10),40)))*%s' % gate


def aev(track, seconds, drop_after=None):
    """-i argument of one audio track; the expression is quoted because it contains commas."""
    return "aevalsrc='%s':s=48000:d=%d" % (audio_expr(track, seconds, drop_after), seconds)


def session(tag, seconds, gop, outdir, drop_track=None, muxer='segment'):
    """Renders one session into 1-second independent fMP4 segments seg_00000.mp4... (each has its own moov, starts with an IDR) with ONE counted call."""
    os.makedirs(outdir, exist_ok=True)
    args = ['-f', 'lavfi', '-i', 'testsrc2=s=%dx%d:r=%d:d=%d' % (W, H, FPS, seconds)]
    for t in range(3):
        drop = drop_track[1] if drop_track and drop_track[0] == t else None
        args += ['-f', 'lavfi', '-i', aev(t, seconds, drop)]
    args += ['-filter_complex', '[0:v]%s[v]' % video_filter(), '-map', '[v]', '-map', '1:a', '-map', '2:a', '-map', '3:a'] + NV_ARGS
    args += ['-g', str(gop), '-forced-idr', '1', '-force_key_frames', 'expr:gte(t,n_forced*%s)' % (gop / FPS), '-c:a', 'aac', '-b:a', '96k', '-ar', '48000', '-ac', '1']
    for t, name in enumerate(TRACKS):
        args += ['-metadata:s:a:%d' % t, 'title=%s' % name, '-metadata:s:a:%d' % t, 'handler_name=mf-track-%s' % name]
    if muxer == 'hls':
        # ONE continuous fMP4 muxer: init.mp4 + media fragments seg_NNNNN.m4s on a common timeline (audio and video are cut at the same fragment boundary)
        args += ['-f', 'hls', '-hls_time', str(gop / FPS), '-hls_segment_type', 'fmp4', '-hls_flags', 'independent_segments', '-hls_playlist_type', 'vod',
                 '-hls_fmp4_init_filename', 'init.mp4', '-hls_segment_filename', os.path.join(outdir, 'seg_%05d.m4s'), os.path.join(outdir, 'index.m3u8')]
        return ff(tag, args, timeout=1500)
    args += ['-f', 'segment', '-segment_time', str(gop / FPS), '-segment_format', 'mp4', '-segment_format_options',
             'movflags=+frag_keyframe+empty_moov+default_base_moof', '-reset_timestamps', '0', os.path.join(outdir, 'seg_%05d.mp4')]
    return ff(tag, args, timeout=1500)


def seg_path(outdir, k):
    return os.path.join(outdir, 'seg_%05d.mp4' % k)


def concat_list(path, files):
    with open(path, 'w', encoding='utf-8') as f:
        for p in files:
            f.write("file '%s'\n" % p.replace('\\', '/'))


# ---- verification --------------------------------------------------------------------------------------------------------------------------------
def probe_streams(path, tag):
    p = run(tag, FFPROBE, ['-v', 'error', '-show_entries', 'stream=index,codec_type,codec_name,start_time,duration,nb_frames:stream_tags=title,handler_name:format=duration,start_time',
                           '-of', 'json', path])
    try:
        return json.loads(p.stdout.decode('utf-8', 'replace'))
    except Exception:
        return {}


def verify(path, tag, ignore_editlist=False, audio=True, n_audio=3):
    """Cached: the decoded result of a tag is stored in results/cache (ids, pts, pcm) so that a changed analysis needs no new ffmpeg call."""
    import pickle
    cp = os.path.join(RES, 'cache', 'v_' + tag + '.pkl')
    if os.path.exists(cp):
        return pickle.load(open(cp, 'rb'))
    res = _verify(path, tag, ignore_editlist, audio, n_audio)
    os.makedirs(os.path.dirname(cp), exist_ok=True)
    keep_pcm = sum(len(v) for v in res[2].values()) <= 20 * 1024 * 1024
    pickle.dump((res[0], res[1], res[2] if keep_pcm else {}, res[3]), open(cp, 'wb'))
    return res


def _verify(path, tag, ignore_editlist=False, audio=True, n_audio=3):
    """ONE counted ffmpeg call: decodes every picture (16 id bytes per frame, no drop/dup) and every audio track to s16le mono files.
    Returns (ids, pts_list, {track: pcm bytes}, returncode). With ignore_editlist=True the physically present pictures/samples are counted too."""
    base = os.path.join(RES, 'v_' + tag)
    args = []
    if ignore_editlist:
        args += ['-ignore_editlist', '1']
    args += ['-i', path, '-map', '0:v:0', '-vf', 'crop=%d:120:0:0,scale=16:1:flags=neighbor,format=gray,showinfo' % W, '-fps_mode', 'passthrough', '-f', 'rawvideo', base + '_v.raw']
    if audio:
        for t in range(n_audio):
            args += ['-map', '0:a:%d' % t, '-af', 'aresample=async=1:first_pts=0', '-f', 's16le', '-ar', '48000', '-ac', '1', base + '_a%d.raw' % t]
    p = run('verify-' + tag, FFMPEG, ['-hide_banner', '-nostdin', '-y', '-loglevel', 'info'] + args)
    raw = open(base + '_v.raw', 'rb').read() if os.path.exists(base + '_v.raw') else b''
    n = len(raw) // 16
    ids = []
    for i in range(n):
        row = raw[i * 16:(i + 1) * 16]
        ids.append(sum((1 << b) for b in range(16) if row[b] > 127))
    pts = []
    for line in p.stderr.decode('utf-8', 'replace').splitlines():
        if ' pts_time:' in line and 'Parsed_showinfo' in line:
            try:
                pts.append(float(line.split(' pts_time:')[1].split()[0]))
            except Exception:
                pass
    pcm = {}
    if audio:
        for t in range(n_audio):
            fp = base + '_a%d.raw' % t
            pcm[t] = open(fp, 'rb').read() if os.path.exists(fp) else b''
    for fp in [base + '_v.raw'] + [base + '_a%d.raw' % t for t in range(n_audio)]:
        try:
            os.remove(fp)
        except OSError:
            pass
    return ids, pts, pcm, p.returncode


def bursts(pcm, rate=48000, min_rms=800):
    """Detects the tone bursts of one track: [(start_seconds, freq_hz, length_ms)] from 1 ms RMS windows; AAC noise stays well below min_rms."""
    step = rate // 1000
    out = []
    i = 0
    n = len(pcm) // 2 // step
    active_from = None
    for k in range(n):
        chunk = pcm[k * step * 2:(k + 1) * step * 2]
        on = audioop.rms(chunk, 2) >= min_rms
        if on and active_from is None:
            active_from = k
        if (not on or k == n - 1) and active_from is not None:
            end = k if not on else k + 1
            length = end - active_from
            trim = 4 if length >= 14 else 0          # the burst edges carry codec ramps: the frequency is measured on the middle part
            seg = pcm[(active_from + trim) * step * 2:(end - trim) * step * 2]
            if length >= 5:
                cnt = 0
                prev = None
                for j in range(0, len(seg) // 2):
                    v = struct.unpack_from('<h', seg, j * 2)[0]
                    s = v >= 0
                    if prev is not None and s != prev:
                        cnt += 1
                    prev = s
                out.append((active_from / 1000.0, cnt / 2.0 / ((length - 2 * trim) / 1000.0), length))
            active_from = None
    return out


def slot_of(freq):
    k = round((freq - 500) / 100.0)
    return int(k) if 0 <= k < 40 else None
