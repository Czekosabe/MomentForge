#!/usr/bin/env python3
"""Task 018 helper (stdlib only, run with `python3 -I`): independent measurements on REAL recordings, local only.

Nothing here prints a path, a frame, a sample or any content: only numbers (counts, offsets, hashes of packets compared in memory, signal levels).
Decoding is done by the pinned LGPL FFmpeg (independent of the MomentForge player and of its export validator).

Subcommands (all print ONE JSON document on stdout):
  char     --ffprobe P --ffmpeg F --file X                   container / codec / timing characterisation + per-track signal level (volumedetect)
  packets  --ffprobe P --a X --b Y --pairs a0:b0:n ...      compares the compressed packets (SHA-256 of payload) stream by stream:
                                                            the first n packets of kind v/a1/a2.. of A starting at index a0 vs those of B at b0
  frames   --ffmpeg F --a X --b Y --pairs sa:sb:dur ...     decoded 16x9 luma signatures of A[sa..sa+dur) and B[sb..sb+dur): mean |diff| per aligned
                                                            frame at lag 0 and the best lag in +-6 frames (lossy re-encoding: similarity, not equality)
  sync     --ffmpeg F --a X --b Y --stream k --pairs sa:sb:dur ...   cross-correlation (8 kHz mono, +-120 ms) of the audio of track k:
                                                            delay of B relative to A in ms, normalised peak, and RMS of A (a silent source -> INCONCLUSIVE)
"""
import argparse
import array
import hashlib
import json
import math
import re
import subprocess
import sys


def run(cmd, text=True, binary_out=False):
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL)
    if binary_out:
        return p.returncode, p.stdout, p.stderr.decode('utf-8', 'replace')
    return p.returncode, p.stdout.decode('utf-8', 'replace'), p.stderr.decode('utf-8', 'replace')


def probe_json(ffprobe, file, extra):
    rc, out, err = run([ffprobe, '-v', 'error', '-print_format', 'json'] + extra + ['--', file])
    return json.loads(out) if rc == 0 and out.strip() else {}


def cmd_char(a):
    j = probe_json(a.ffprobe, a.file, ['-show_format', '-show_streams'])
    v = [s for s in j.get('streams', []) if s['codec_type'] == 'video']
    au = [s for s in j.get('streams', []) if s['codec_type'] == 'audio']
    res = {'container': j['format'].get('format_name'), 'bytes': int(j['format']['size']), 'duration_s': float(j['format']['duration']),
           'avg_bitrate_mbps': round(int(j['format']['bit_rate']) / 1e6, 2), 'video': None, 'audio': []}
    if v:
        s = v[0]
        pk = probe_json(a.ffprobe, a.file, ['-select_streams', 'v:0', '-show_entries', 'packet=pts,dts,flags'])
        pts = sorted(int(p['pts']) for p in pk.get('packets', []) if 'pts' in p)
        tb = [int(x) for x in s['time_base'].split('/')]
        deltas = {}
        for i in range(1, len(pts)):
            d = pts[i] - pts[i - 1]
            deltas[d] = deltas.get(d, 0) + 1
        top = sorted(deltas.items(), key=lambda kv: -kv[1])[:3]
        keys = sum(1 for p in pk.get('packets', []) if 'K' in p.get('flags', ''))
        res['video'] = {'codec': s['codec_name'], 'profile': s.get('profile'), 'pix_fmt': s.get('pix_fmt'), 'width': s['width'], 'height': s['height'],
                        'bit_depth': s.get('bits_per_raw_sample'), 'color_transfer': s.get('color_transfer'), 'declared_avg_fps': s['avg_frame_rate'],
                        'declared_r_fps': s['r_frame_rate'], 'time_base': s['time_base'], 'packets': len(pts), 'keyframes': keys,
                        'distinct_pts_deltas': len(deltas), 'top_pts_deltas_ticks': top,
                        'measured_fps': round(len(pts) / float(j['format']['duration']), 3),
                        'cfr': len(deltas) == 1, 'cfr_note': 'single PTS delta' if len(deltas) == 1 else 'several PTS deltas (VFR or B-frame reordering artefact): not asserted',
                        'start_time_s': float(s.get('start_time', 0))}
    for i, s in enumerate(au):
        rc, out, err = run([a.ffmpeg, '-hide_banner', '-nostats', '-i', a.file, '-map', '0:a:%d' % i, '-af', 'volumedetect', '-f', 'null', '-'])
        mean = re.search(r'mean_volume: (-?[\d.inf]+) dB', err)
        mx = re.search(r'max_volume: (-?[\d.inf]+) dB', err)
        tags = s.get('tags', {})
        res['audio'].append({'index': i, 'codec': s['codec_name'], 'channels': s['channels'], 'sample_rate': s['sample_rate'],
                             'start_time_s': float(s.get('start_time', 0)), 'bitrate_kbps': round(int(s.get('bit_rate', 0)) / 1000),
                             'name_metadata_present': bool(tags.get('title') or tags.get('handler_name')), 'decode_rc': rc,
                             'mean_volume_db': mean.group(1) if mean else None, 'max_volume_db': mx.group(1) if mx else None})
    return res


def packet_hashes(ffprobe, file, sel):
    rc, out, err = run([ffprobe, '-v', 'error', '-select_streams', sel, '-show_entries', 'packet=size,flags,data_hash', '-show_data_hash', 'sha256',
                        '-of', 'csv=p=0', '--', file])
    hs = []
    for line in out.splitlines():
        parts = line.strip().split(',')
        h = [x for x in parts if x.startswith('SHA256:')]
        if h:
            hs.append(h[0])
    return hs


def cmd_packets(a):
    res = {'streams': []}
    kinds = ['v:0'] + ['a:%d' % i for i in range(a.audio)]
    cache = {}
    for sel in kinds:
        ha = cache.setdefault(('a', sel), packet_hashes(a.ffprobe, a.a, sel))
        hb = cache.setdefault(('b', sel), packet_hashes(a.ffprobe, a.b, sel))
        for pair in a.pairs:
            if not pair.startswith(sel + '='):
                continue
            a0, b0, n = [int(x) for x in pair.split('=')[1].split(':')]
            sa, sb = ha[a0:a0 + n], hb[b0:b0 + n]
            eq = sum(1 for x, y in zip(sa, sb) if x == y)
            res['streams'].append({'stream': sel, 'a_start': a0, 'b_start': b0, 'compared': min(len(sa), len(sb)), 'requested': n, 'identical': eq,
                                   'all_identical': eq == n and len(sa) == n and len(sb) == n})
        res.setdefault('totals', {})[sel] = {'a_packets': len(ha), 'b_packets': len(hb)}
    return res


def signatures(ffmpeg, file, ss, dur):
    cmd = [ffmpeg, '-hide_banner', '-v', 'error', '-ss', str(ss), '-t', str(dur), '-i', file, '-map', '0:v:0', '-vf',
           'scale=16:9:flags=area,format=gray', '-f', 'rawvideo', '-']
    rc, out, err = run(cmd, binary_out=True)
    n = len(out) // 144
    return [out[i * 144:(i + 1) * 144] for i in range(n)], rc


def l1(x, y):
    return sum(abs(p - q) for p, q in zip(x, y)) / 144.0


def cmd_frames(a):
    res = {'pairs': []}
    for pair in a.pairs:
        sa, sb, dur = [float(x) for x in pair.split(':')]
        A, rca = signatures(a.ffmpeg, a.a, sa, dur)
        B, rcb = signatures(a.ffmpeg, a.b, sb, dur)
        n = min(len(A), len(B))
        d0 = [l1(A[i], B[i]) for i in range(n)]
        best = None
        for lag in range(-6, 7):
            ds = [l1(A[i + lag], B[i]) for i in range(max(0, -lag), min(n, len(A) - lag))]
            if ds:
                m = sum(ds) / len(ds)
                if best is None or m < best[1]:
                    best = (lag, m)
        d0s = sorted(d0)
        res['pairs'].append({'a_start_s': sa, 'b_start_s': sb, 'duration_s': dur, 'frames_a': len(A), 'frames_b': len(B), 'decode_rc': [rca, rcb],
                             'mean_abs_diff_lag0': round(sum(d0) / max(1, n), 3), 'p95_abs_diff_lag0': round(d0s[int(0.95 * (n - 1))], 3) if n else None,
                             'best_lag_frames': best[0] if best else None, 'best_lag_mean_diff': round(best[1], 3) if best else None,
                             'first_frame_diff': round(d0[0], 3) if n else None, 'last_frame_diff': round(d0[-1], 3) if n else None})
    return res


def pcm(ffmpeg, file, stream, ss, dur):  # stream = audio stream ordinal within the file
    cmd = [ffmpeg, '-hide_banner', '-v', 'error', '-ss', str(ss), '-t', str(dur), '-i', file, '-map', '0:a:%d' % stream, '-ac', '1', '-ar', '8000',
           '-f', 's16le', '-']
    rc, out, err = run(cmd, binary_out=True)
    x = array.array('h')
    x.frombytes(out[:len(out) // 2 * 2])
    return x


def xcorr_delay(x, y, maxlag):
    """lag L (in samples) maximising sum x[i]*y[i+L]: y is x delayed by L samples. Coarse search on a 4x decimated copy, then refinement."""
    def dec(v, k):
        return [sum(v[i:i + k]) / k for i in range(0, len(v) - k + 1, k)]
    xs, ys = dec(x, 4), dec(y, 4)

    def score(p, q, lag):
        if lag >= 0:
            n = min(len(p), len(q) - lag)
            return sum(map(lambda t, u: t * u, p[:n], q[lag:lag + n])) if n > 0 else 0.0, max(n, 0)
        n = min(len(p) + lag, len(q))
        return sum(map(lambda t, u: t * u, p[-lag:-lag + n], q[:n])) if n > 0 else 0.0, max(n, 0)
    best = max(range(-maxlag // 4, maxlag // 4 + 1), key=lambda L: score(xs, ys, L)[0])
    cands = range(best * 4 - 4, best * 4 + 5)
    scored = [(score(x, y, L)[0], L) for L in cands]
    s, L = max(scored)
    ex = math.sqrt(sum(t * t for t in x)) or 1.0
    ey = math.sqrt(sum(t * t for t in y)) or 1.0
    return L, s / (ex * ey)


def cmd_sync(a):
    res = {'pairs': []}
    for pair in a.pairs:
        sa, sb, dur = [float(x) for x in pair.split(':')]
        x, y = pcm(a.ffmpeg, a.a, a.stream, sa, dur), pcm(a.ffmpeg, a.b, a.stream if a.stream_b is None else a.stream_b, sb, dur)
        n = min(len(x), len(y))
        x, y = x[:n], y[:n]
        rms = math.sqrt(sum(t * t for t in x) / max(1, n)) / 32768.0
        rec = {'a_start_s': sa, 'b_start_s': sb, 'duration_s': dur, 'samples': n, 'rms_a_dbfs': round(20 * math.log10(rms), 1) if rms > 0 else None}
        if n < 8000 or rms < 10 ** (-60 / 20):
            rec['verdict'] = 'INCONCLUSIVE'
            rec['reason'] = 'signal of the source window below -60 dBFS RMS (or too short): no reliable measurement'
        else:
            lag, nc = xcorr_delay(list(x), list(y), 960)  # +-120 ms at 8 kHz
            rec['delay_ms'] = round(lag / 8.0, 3)
            rec['normalised_peak'] = round(nc, 4)
            rec['verdict'] = 'MEASURED' if nc >= 0.5 else 'INCONCLUSIVE'
            if nc < 0.5:
                rec['reason'] = 'normalised correlation peak below 0.5 (after re-encoding, mixing or gain): not reliable'
        res['pairs'].append(rec)
    return res


def main():
    ap = argparse.ArgumentParser()
    sp = ap.add_subparsers(dest='cmd', required=True)
    for name in ('char', 'packets', 'frames', 'sync'):
        p = sp.add_parser(name)
        p.add_argument('--ffprobe')
        p.add_argument('--ffmpeg')
        p.add_argument('--file')
        p.add_argument('--a')
        p.add_argument('--b')
        p.add_argument('--stream', type=int, default=0)
        p.add_argument('--stream-b', dest='stream_b', type=int, default=None)
        p.add_argument('--audio', type=int, default=0)
        p.add_argument('--pairs', nargs='*', default=[])
    a = ap.parse_args()
    out = {'char': cmd_char, 'packets': cmd_packets, 'frames': cmd_frames, 'sync': cmd_sync}[a.cmd](a)
    sys.stdout.write(json.dumps(out))


if __name__ == '__main__':
    main()
