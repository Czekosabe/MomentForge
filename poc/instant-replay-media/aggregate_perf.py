# Aggregates results/perf/<cond><rep>/samples.csv: per condition the mean over the samples between 5 s and 55 s of the run (warm-up and tail excluded).
import os, csv, json, re, statistics as st, collections
P = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'results', 'perf')
out = {}
for d in sorted(os.listdir(P)):
    f = os.path.join(P, d, 'samples.csv')
    if not os.path.exists(f) or '_failed' in d:
        continue
    rows = [r for r in csv.reader(open(f, encoding='utf-8')) if len(r) >= 4 and r[0].isdigit()]
    t0 = min(int(r[0]) for r in rows)
    per = collections.defaultdict(lambda: collections.defaultdict(float))     # series -> ts -> sum
    for ts, path, inst, val in rows:
        try:
            v = float(val)
        except ValueError:
            continue
        s = (int(ts) - t0) / 1000.0
        if not (5 <= s <= 55):
            continue
        p = path.lower()
        if 'process v2' in p:
            key = 'proc_cpu_pct' if '% processor' in p else 'proc_private_mb' if 'private' in p else 'proc_io_write_mbps'
            v = v / 1048576 if key != 'proc_cpu_pct' else v
        elif 'gpu engine(pid_' in p and 'engtype' in p and not p.startswith('\\gpu engine(*'):
            m = re.search(r'engtype_([a-z0-9]+)', inst.lower())
            et = m.group(1) if m else 'x'
            key = 'gpu_target_' + et
        elif 'gpu process memory' in p:
            key = 'gpu_target_dedicated_mb'
            v = v / 1048576
        elif 'processor information' in p:
            key = 'cpu_total_pct'
        elif 'available mbytes' in p:
            key = 'mem_available_mb'
        elif 'physicaldisk' in p:
            key = 'disk_write_mbps'
            v = v / 1048576
        else:
            continue
        per[key][ts] += v
    res = {}
    for k, m in per.items():
        vals = list(m.values())
        res[k] = round(st.mean(vals), 3)
        if k.endswith('video_encode') or k.endswith('videoencode'):
            pass
    out[d] = res
json.dump(out, open(os.path.join(P, 'aggregate.json'), 'w'), indent=1)
keys = ['proc_cpu_pct', 'proc_private_mb', 'proc_io_write_mbps', 'gpu_target_3d', 'gpu_target_videoencode', 'gpu_target_copy', 'gpu_target_compute', 'gpu_target_dedicated_mb', 'cpu_total_pct', 'mem_available_mb', 'disk_write_mbps']
print('%-6s ' % 'run' + ' '.join('%-12s' % k[:12] for k in keys))
for d, r in out.items():
    print('%-6s ' % d + ' '.join('%-12s' % r.get(k, '-') for k in keys))
