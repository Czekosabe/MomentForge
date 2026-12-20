# Task 047 — variant F: ONE continuous fMP4 muxer (init + fragments on a common timeline), Save = byte concatenation of init + fragments (no re-mux),
# optional zero-based copy remux. Checks the A/V drift and the seams found with independently written segments (exp_accuracy.py, A1).
# usage: exp_fmp4.py render | clip <name> <first_fragment> <count> | remux <name>
import os, sys, json
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'lib'))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import t47lib as L
import exp_accuracy as A

SESS = os.path.join(L.RES, os.environ.get('MF_SESS', 'sess_hls'))
OUT = os.path.join(L.RES, 'fmp4.jsonl')


def bytes_clip(name, first, count):
    p = os.path.join(L.RES, 'clips', name + '.mp4')
    with open(p, 'wb') as o:
        o.write(open(os.path.join(SESS, 'init.mp4'), 'rb').read())
        for k in range(first, first + count):
            o.write(open(os.path.join(SESS, 'seg_%05d.m4s' % k), 'rb').read())
    return p


def log(rec):
    with open(OUT, 'a', encoding='utf-8') as f:
        f.write(json.dumps(rec) + '\n')


if __name__ == '__main__':
    c = sys.argv[1]
    if c == 'render':
        p = L.session('hls-render', 130, 60, SESS, muxer='hls')
        print('rc', p.returncode, p.stderr.decode('utf-8', 'replace')[-300:])
        print(len(os.listdir(SESS)), 'files')
    elif c == 'clip':
        name, first, count = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
        path = bytes_clip(name, first, count)
        r = A.analyse(path, name, first * 60, (first + count) * 60, False)
        log({'name': name, 'kind': 'F1-byte-concat', 'first_fragment': first, 'count': count, 'size': os.path.getsize(path), 'visible': r})
        print(name, 'frames', r['frames'], 'first', r.get('first_id'), 'last', r.get('last_id'), 'extra', r.get('extra_ids'), 'missing', r.get('missing_ids'), 'pts_first', r.get('pts_first'),
              'pts_step_err_ms', r.get('pts_max_step_error_ms'))
        for k, a in r['audio'].items():
            print('  ', k, {x: a.get(x) for x in ('pcm_seconds', 'full_bursts', 'offset_median_ms', 'offset_min_ms', 'offset_max_ms', 'bursts_off_by_more_than_20ms')})
    elif c == 'remux':
        name = sys.argv[2]
        src = os.path.join(L.RES, 'clips', name + '.mp4')
        dst = os.path.join(L.RES, 'clips', name + '_zero.mp4')
        p = L.ff('F2-remux-' + name, ['-i', src, '-c', 'copy', '-map', '0', '-avoid_negative_ts', 'make_zero', '-movflags', '+faststart', dst])
        first = [json.loads(x) for x in open(OUT, encoding='utf-8') if json.loads(x)['name'] == name][0]
        r = A.analyse(dst, name + '_zero', first['first_fragment'] * 60, (first['first_fragment'] + first['count']) * 60, False)
        log({'name': name, 'kind': 'F2-remux-zero', 'rc': p.returncode, 'size': os.path.getsize(dst), 'visible': r})
        print(name, 'zero: frames', r['frames'], 'first', r.get('first_id'), 'pts_first', r.get('pts_first'), 'pts_step_err_ms', r.get('pts_max_step_error_ms'))
        for k, a in r['audio'].items():
            print('  ', k, {x: a.get(x) for x in ('pcm_seconds', 'full_bursts', 'offset_median_ms', 'offset_min_ms', 'offset_max_ms', 'bursts_off_by_more_than_20ms')})


def boundary_variants():
    """C-F: re-encode only the first and the last GOP, copy the whole fragments in between (concat of three mp4 parts); D-F: full re-encode as the reference."""
    S, E = 6030, 6930
    fs, fe = 100, 115
    head_src = bytes_clip('CF_head_src', fs, 1)
    tail_src = bytes_clip('CF_tail_src', fe, 1)
    mid = bytes_clip('CF_mid', fs + 1, fe - fs - 1)
    cl = os.path.join(L.RES, 'clips')
    head, tail, out = [os.path.join(cl, n) for n in ('CF_head.mp4', 'CF_tail.mp4', 'CF.mp4')]
    p1 = L.ff('CF-head', A.reencode_args([head_src], head, 6060 - S, (S - 6000) / 60.0, 60))
    p2 = L.ff('CF-tail', A.reencode_args([tail_src], tail, E - 6900, 0.0, 60))
    L.concat_list(os.path.join(cl, 'CF.txt'), [head, mid, tail])
    p3 = L.ff('CF-join', ['-f', 'concat', '-safe', '0', '-i', os.path.join(cl, 'CF.txt'), '-c', 'copy', '-map', '0', out])
    r = A.analyse(out, 'CF', S, E, False)
    log({'name': 'CF', 'kind': 'C-on-F', 'rcs': [p1.returncode, p2.returncode, p3.returncode], 'visible': r})
    full_src = bytes_clip('DF_src', fs, 16)
    dfo = os.path.join(cl, 'DF.mp4')
    p4 = L.ff('DF', A.reencode_args([full_src], dfo, 900, (S - 6000) / 60.0, 60))
    r2 = A.analyse(dfo, 'DF', S, E, False)
    log({'name': 'DF', 'kind': 'D-on-F', 'rc': p4.returncode, 'visible': r2})
    for nm, rr in (('CF', r), ('DF', r2)):
        print(nm, 'frames', rr['frames'], 'first', rr.get('first_id'), 'last', rr.get('last_id'), 'extra', rr.get('extra_ids'), 'missing', rr.get('missing_ids'), 'pts_step_err_ms', rr.get('pts_max_step_error_ms'))
        for k, a in rr['audio'].items():
            print('  ', k, {x: a.get(x) for x in ('pcm_seconds', 'full_bursts', 'offset_median_ms', 'offset_min_ms', 'offset_max_ms', 'bursts_off_by_more_than_20ms')})


if __name__ == '__main__' and sys.argv[1] == 'boundary':
    boundary_variants()


def boundary_cf2():
    """C-F2: as C-on-F, but the copied middle is first remuxed to a zero-based timeline (the first attempt kept the absolute timestamps of the fragments)."""
    S, E = 6030, 6930
    cl = os.path.join(L.RES, 'clips')
    head, tail, mid = [os.path.join(cl, n) for n in ('CF_head.mp4', 'CF_tail.mp4', 'CF_mid.mp4')]
    midz, out = os.path.join(cl, 'CF_mid_zero.mp4'), os.path.join(cl, 'CF2.mp4')
    p1 = L.ff('CF2-midzero', ['-i', mid, '-c', 'copy', '-map', '0', '-avoid_negative_ts', 'make_zero', midz])
    L.concat_list(os.path.join(cl, 'CF2.txt'), [head, midz, tail])
    p2 = L.ff('CF2-join', ['-f', 'concat', '-safe', '0', '-i', os.path.join(cl, 'CF2.txt'), '-c', 'copy', '-map', '0', out])
    r = A.analyse(out, 'CF2', S, E, False)
    log({'name': 'CF2', 'kind': 'C-on-F-zero-mid', 'rcs': [p1.returncode, p2.returncode], 'visible': r})
    print('CF2 frames', r['frames'], 'first', r.get('first_id'), 'last', r.get('last_id'), 'extra', r.get('extra_ids'), 'missing', r.get('missing_ids'), 'pts_step_err_ms', r.get('pts_max_step_error_ms'))
    for k, a in r['audio'].items():
        print('  ', k, {x: a.get(x) for x in ('pcm_seconds', 'full_bursts', 'offset_median_ms', 'offset_min_ms', 'offset_max_ms', 'bursts_off_by_more_than_20ms')})


if __name__ == '__main__' and sys.argv[1] == 'boundary2':
    boundary_cf2()
