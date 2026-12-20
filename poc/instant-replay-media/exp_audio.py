# Task 047 §5.3 — three independent synthetic audio tracks (game / messenger / microphone): separation, crosstalk, common timeline, length per track,
# disabling one track, losing one source, stable identification, no automatic mixing. Synthetic signals only (no real source).
# usage: exp_audio.py render | clip | probe | disable | all   (every ffmpeg/ffprobe call is counted by t47lib, limit 180)
import os, sys, json, hashlib, audioop
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'lib'))
import t47lib as L

SESS = os.path.join(L.RES, 'sess_audio')
OUT = os.path.join(L.RES, 'audio.json')
DROP = (1, 100)            # the messenger track becomes silent after 100 s (a source lost for the rest of the session)
S, E = 60 * L.FPS, 140 * L.FPS    # frames of the clip (on GOP boundaries, copied)
CLIP = os.path.join(L.RES, 'clips', 'audio_clip.mp4')
CLIP2 = os.path.join(L.RES, 'clips', 'audio_clip_without_messenger.mp4')


def load():
    return json.load(open(OUT, encoding='utf-8')) if os.path.exists(OUT) else {}


def save(d):
    json.dump(d, open(OUT, 'w', encoding='utf-8'), indent=1)


def crosstalk(pcm, t):
    """Mean energy (RMS) of track t inside its OWN window of each 100 ms slot and inside the windows of the OTHER tracks; phase from the first burst of the track."""
    bs = L.bursts(pcm)
    if not bs:
        return None
    phase = bs[0][0] % 0.1
    n = int(len(pcm) / 2 / 48000.0 * 10) - 1
    res = {}
    for u in range(3):
        off = (L.SLOT_WINDOWS[u][0] - L.SLOT_WINDOWS[t][0])
        acc = []
        for k in range(2, n - 2):
            a = int((phase + k * 0.1 + off) * 48000)
            if a < 0:
                continue
            ch = pcm[a * 2:(a + 960) * 2]       # 20 ms
            if len(ch) >= 1920:
                acc.append(audioop.rms(ch, 2))
        res[L.TRACKS[u]] = round(sum(acc) / len(acc), 2) if acc else None
    return res


def analyse(path, tag, first_id, last_id, names=L.TRACKS):
    ids, pts, pcm, rc = L.verify(path, tag, n_audio=len(names))
    d = {'rc': rc, 'frames': len(ids), 'first_id': ids[0] if ids else None, 'last_id': ids[-1] if ids else None, 'tracks': {}}
    for t in range(len(names)):
        raw = pcm.get(t, b'')
        bs = L.bursts(raw)
        d['tracks'][names[t]] = {'pcm_seconds': round(len(raw) / 2 / 48000.0, 4), 'bursts': len(bs), 'pcm_sha256_16': hashlib.sha256(raw).hexdigest()[:16],
                                    'first_burst_s': round(bs[0][0], 4) if bs else None, 'last_burst_s': round(bs[-1][0], 4) if bs else None,
                                    'energy_in_own_and_other_windows_rms': crosstalk(raw, L.TRACKS.index(names[t])) if raw else None,
                                    'last_burst_slot': L.slot_of(bs[-1][1]) if bs else None}
    return d


if __name__ == '__main__':
    cmd = sys.argv[1]
    d = load()
    if cmd in ('render', 'all'):
        p = L.session('audio-render', 150, 60, SESS, drop_track=DROP, muxer='hls')
        if os.path.exists(os.path.join(L.T47, 'init.mp4')):
            os.replace(os.path.join(L.T47, 'init.mp4'), os.path.join(SESS, 'init.mp4'))
        d['render_rc'] = p.returncode
        save(d)
    if cmd in ('clip', 'all'):
        os.makedirs(os.path.dirname(CLIP), exist_ok=True)
        with open(CLIP, 'wb') as o:          # Save Clip by byte concatenation of the init segment and whole fragments (no re-mux, no ffmpeg call)
            o.write(open(os.path.join(SESS, 'init.mp4'), 'rb').read())
            for k in range(S // 60, E // 60):
                o.write(open(os.path.join(SESS, 'seg_%05d.m4s' % k), 'rb').read())
        d['clip_rc'] = 0
        d['clip'] = analyse(CLIP, 'audio-clip', S, E)
        save(d)
    if cmd in ('probe', 'all'):
        d['probe_clip'] = L.probe_streams(CLIP, 'audio-probe-clip')
        save(d)
    if cmd in ('disable', 'all'):
        p = L.ff('audio-disable', ['-i', CLIP, '-map', '0:v:0', '-map', '0:a:0', '-map', '0:a:2', '-c', 'copy', CLIP2])
        d['disable_rc'] = p.returncode
        d['clip_without_messenger'] = analyse(CLIP2, 'audio-disable', S, E, names=('game', 'microphone'))
        save(d)
    print(json.dumps({k: v for k, v in d.items() if k.endswith('_rc')}), 'calls', L.calls_used())
