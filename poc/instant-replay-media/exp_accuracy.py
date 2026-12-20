# Task 047 §5.2 — accuracy of clip boundaries for stream-copy / boundary re-encode variants (A1, A2, B, C, D, E). Synthetic session only.
# usage: exp_accuracy.py render60 | render30 | run <scenario-id>... | list     (every ffmpeg/ffprobe call is counted by t47lib, limit 180)
import os, sys, json, math
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'lib'))
import t47lib as L

SESS60 = os.path.join(L.RES, 'sess60')
SESS30 = os.path.join(L.RES, 'sess30')
CLIPS = os.path.join(L.RES, 'clips')
OUT = os.path.join(L.RES, 'accuracy.jsonl')
SESSION_SECONDS = 330
B0 = 300 * 60         # the GOP boundary (frame number) around which the "hotkey moments" are placed: 300 s into the session (a 300 s clip then starts at 30 s)
ALIGN = {'on-gop': 0, 'one-before': -1, 'one-after': 1, 'inside': 30}

# frozen scenario list (PLAN.md): id -> (length seconds, alignment, gop, variants)
SCEN = {}
for al in ALIGN:
    SCEN['L15-%s' % al] = (15, al, 60, ['A1', 'A2', 'A3', 'B', 'C', 'D'] if al in ('inside', 'on-gop') else ['A1', 'A2', 'B', 'C', 'D'])
for al in ('on-gop', 'inside'):
    SCEN['L60-%s' % al] = (60, al, 60, ['A1', 'A2', 'A3', 'B', 'C', 'D'] if al == 'inside' else ['A1', 'A2', 'B', 'C', 'D'])
SCEN['L30-inside'] = (30, 'inside', 60, ['A1', 'A2', 'B', 'C', 'D'])
SCEN['L300-inside'] = (300, 'inside', 60, ['A1', 'A2', 'A3', 'B', 'C', 'D'])
SCEN['E30-L15-inside'] = (15, 'inside', 30, ['A1', 'A2'])      # variant E: a 0.5 s GOP halves the boundary error of stream copy


def frames_to_ts(f):
    return f / float(L.FPS)


def seg_range(sess, a, b):          # segment files k = a .. b-1
    return [L.seg_path(sess, k) for k in range(a, b)]


def clip_name(scn, var):
    return os.path.join(CLIPS, '%s_%s.mp4' % (scn, var))


def reencode_args(extra_in, out, frames, off_s, gop):
    """Decode the given segment(s), cut frame-accurately (output-side -ss decodes up to it), re-encode video (NVENC, product settings) and every audio track."""
    a = ['-i'] + extra_in
    a += ['-ss', '%.6f' % off_s, '-frames:v', str(frames), '-t', '%.6f' % (frames / float(L.FPS)), '-map', '0:v:0', '-map', '0:a:0', '-map', '0:a:1', '-map', '0:a:2']
    a += L.NV_ARGS + ['-g', str(gop), '-forced-idr', '1', '-c:a', 'aac', '-b:a', '96k', '-ar', '48000', '-ac', '1']
    for t, name in enumerate(L.TRACKS):
        a += ['-metadata:s:a:%d' % t, 'title=%s' % name]
    return a + [out]


def assemble(scn, var, sess, S, E, G, reuse=False):
    """Returns (path, expected_first_id, expected_last_id_exclusive) for a variant; raises on ffmpeg failure."""
    os.makedirs(CLIPS, exist_ok=True)
    out = clip_name(scn, var)
    if reuse and os.path.exists(out):
        # a clip assembled earlier (by this same assembly code): only the analysis is redone; expected range as the assembly would return it
        ceil_S = -(-S // G) * G
        floor_E = (E // G) * G
        class _P:
            returncode = 0
            stderr = b''
        return out, {'A1': ceil_S, 'B': S, 'C': S, 'D': S, 'A2': S, 'A3': S}[var], {'A1': floor_E, 'B': floor_E, 'C': E, 'D': E, 'A2': E, 'A3': E}[var], _P()
    tag = '%s-%s' % (scn, var)
    ceil_S = -(-S // G) * G
    floor_E = (E // G) * G
    floor_S = (S // G) * G
    ceil_E = -(-E // G) * G
    lst = os.path.join(CLIPS, tag + '.txt')
    if var == 'A1':
        L.concat_list(lst, seg_range(sess, ceil_S // G, floor_E // G))
        p = L.ff(tag, ['-f', 'concat', '-safe', '0', '-i', lst, '-c', 'copy', '-map', '0', out])
        return out, ceil_S, floor_E, p
    if var == 'A2':
        # the usual stream-copy cut: start at the keyframe before S and hide the pre-roll with an edit list (input-side seek), end at the frame count
        L.concat_list(lst, seg_range(sess, floor_S // G, ceil_E // G))
        off = (S - floor_S) / float(L.FPS)
        p = L.ff(tag, ['-ss', '%.6f' % off, '-f', 'concat', '-safe', '0', '-i', lst, '-t', '%.6f' % ((E - S) / float(L.FPS)), '-c', 'copy', '-map', '0', out])
        return out, S, E, p
    if var == 'A3':
        # two steps: (1) concat-copy the whole GOPs that cover the range into one mp4, (2) input-side -ss + -t on that file (the usual "cut" with an edit list)
        L.concat_list(lst, seg_range(sess, floor_S // G, ceil_E // G))
        mid = os.path.join(CLIPS, tag + '_cover.mp4')
        p = L.ff(tag + '-cover', ['-f', 'concat', '-safe', '0', '-i', lst, '-c', 'copy', '-map', '0', mid])
        if p.returncode != 0:
            return out, S, E, p
        off = (S - floor_S) / float(L.FPS)
        p = L.ff(tag, ['-ss', '%.6f' % off, '-i', mid, '-t', '%.6f' % ((E - S) / float(L.FPS)), '-c', 'copy', '-map', '0', out])
        return out, S, E, p
    if var == 'D':
        L.concat_list(lst, seg_range(sess, floor_S // G, ceil_E // G))
        a = reencode_args(['__LST__'], out, E - S, (S - floor_S) / float(L.FPS), G)
        a = ['-f', 'concat', '-safe', '0'] + [lst if x == '__LST__' else x for x in a]
        p = L.ff(tag, a)
        return out, S, E, p
    # B and C: re-encode the head (and for C the tail), copy the whole GOPs in between
    parts = []
    head = os.path.join(CLIPS, tag + '_head.mp4')
    if S != ceil_S:
        a = reencode_args([L.seg_path(sess, floor_S // G)], head, ceil_S - S, (S - floor_S) / float(L.FPS), G)
        p = L.ff(tag + '-head', a)
        if p.returncode != 0:
            return out, S, E, p
        parts.append(head)
    body_a, body_b = ceil_S // G, floor_E // G
    parts += seg_range(sess, body_a, body_b)
    last = floor_E
    if var == 'C' and E != floor_E:
        tail = os.path.join(CLIPS, tag + '_tail.mp4')
        a = reencode_args([L.seg_path(sess, floor_E // G)], tail, E - floor_E, 0.0, G)
        p = L.ff(tag + '-tail', a)
        if p.returncode != 0:
            return out, S, E, p
        parts.append(tail)
        last = E
    L.concat_list(lst, parts)
    p = L.ff(tag, ['-f', 'concat', '-safe', '0', '-i', lst, '-c', 'copy', '-map', '0', out])
    return out, S, last, p


def analyse(path, tag, exp_first, exp_last, ignore_editlist):
    ids, pts, pcm, rc = L.verify(path, tag + ('-phys' if ignore_editlist else ''), ignore_editlist=ignore_editlist)
    r = {'verify_rc': rc, 'frames': len(ids), 'expected_frames': exp_last - exp_first}
    if ids:
        r['first_id'] = ids[0]
        r['last_id'] = ids[-1]
        exp = set(range(exp_first, exp_last))
        got = set(ids)
        r['extra_ids'] = len(got - exp)
        r['missing_ids'] = len(exp - got)
        r['duplicate_ids'] = len(ids) - len(got)
        r['monotone'] = all(b == a + 1 for a, b in zip(ids, ids[1:]))
        if pts:
            r['pts_first'] = pts[0]
            r['pts_max_step_error_ms'] = round(max((abs((b - a) - 1.0 / L.FPS) for a, b in zip(pts, pts[1:])), default=0.0) * 1000, 3)
    a = {}
    ref0 = ids[0] / float(L.FPS) if ids else 0.0
    pts0 = pts[0] if pts else 0.0
    for t in range(3):
        bs = L.bursts(pcm.get(t, b''))
        wa = L.SLOT_WINDOWS[t][0]
        full = [b for b in bs if 18 <= b[2] <= 24 and L.slot_of(b[1]) is not None]
        offs = []
        contents = []
        for pos, freq, ln in full:
            k = L.slot_of(freq)
            # the content time implied by the position on the clip timeline (picture track as the reference), snapped to the slot with the decoded number
            implied = ref0 + (pos - pts0) - wa
            base = round(implied * 10.0)
            n = base + ((k - base + 20) % 40 - 20)
            contents.append(n / 10.0)
            offs.append((pos - (pts0 + (n / 10.0 + wa - ref0))) * 1000.0)
        a[L.TRACKS[t]] = {'pcm_seconds': round(len(pcm.get(t, b'')) / 2 / 48000.0, 4), 'bursts': len(bs), 'full_bursts': len(full)}
        if offs:
            so = sorted(offs)
            a[L.TRACKS[t]].update({'offset_median_ms': round(so[len(so) // 2], 1), 'offset_min_ms': round(so[0], 1), 'offset_max_ms': round(so[-1], 1),
                                   'offset_first_ms': round(offs[0], 1), 'offset_last_ms': round(offs[-1], 1),
                                   'bursts_off_by_more_than_20ms': sum(1 for o in offs if abs(o) > 20.0),
                                   'first_full_burst_content_s': contents[0], 'last_full_burst_content_s': contents[-1],
                                   'first_burst_vs_first_picture_ms': round((contents[0] + wa - ref0) * 1000.0, 1),
                                   'last_burst_vs_last_picture_end_ms': round((contents[-1] + wa + 0.02 - (ids[-1] + 1) / float(L.FPS)) * 1000.0, 1)})
    r['audio'] = a
    return r


def run_scenario(sid):
    ln, al, gop, variants = SCEN[sid]
    sess = SESS60 if gop == 60 else SESS30
    G = gop
    E = B0 + ALIGN[al]
    S = E - ln * L.FPS
    for var in variants:
        done = [json.loads(x) for x in open(OUT, encoding='utf-8')] if os.path.exists(OUT) else []
        if any(d['scenario'] == sid and d['variant'] == var for d in done):
            continue
        out, ef, el, p = assemble(sid, var, sess, S, E, G, reuse=True)
        rec = {'scenario': sid, 'variant': var, 'S': S, 'E': E, 'gop': G, 'request_frames': E - S, 'assemble_rc': p.returncode}
        if p.returncode == 0 and os.path.exists(out):
            rec['size_bytes'] = os.path.getsize(out)
            rec['visible'] = analyse(out, '%s-%s' % (sid, var), ef, el, False)
            if var in ('A2', 'A3') or (var == 'B' and sid == 'L15-inside'):
                rec['physical'] = analyse(out, '%s-%s' % (sid, var), ef, el, True)
        else:
            rec['stderr_tail'] = p.stderr.decode('utf-8', 'replace')[-400:]
        with open(OUT, 'a', encoding='utf-8') as f:
            f.write(json.dumps(rec) + '\n')
        print(sid, var, 'rc', p.returncode, 'calls', L.calls_used(), flush=True)


if __name__ == '__main__':
    cmd = sys.argv[1]
    if cmd == 'render60':
        p = L.session('render60', SESSION_SECONDS, 60, SESS60)
        print('render60 rc', p.returncode, p.stderr.decode('utf-8', 'replace')[-300:])
    elif cmd == 'render30':
        p = L.session('render30', 310, 30, SESS30)   # the E scenario sits at 300 s
        print('render30 rc', p.returncode, p.stderr.decode('utf-8', 'replace')[-300:])
    elif cmd == 'list':
        for k, v in SCEN.items():
            print(k, v)
    elif cmd == 'run':
        for sid in sys.argv[2:]:
            run_scenario(sid)
