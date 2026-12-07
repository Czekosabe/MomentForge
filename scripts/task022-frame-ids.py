#!/usr/bin/env python3
"""Task 022 (L-150, B1): reads the 16-bit frame-number strip (256x16 at 0,0, see make-task012-media.ps1 / task021-make-gop-media.ps1)
from frames decoded by ffmpeg, so a delivered picture is identified by its PIXELS, not by a timestamp. Development tool (independent reference).

  python3 -I -X utf8 scripts/task022-frame-ids.py ids  <file> [--ss SEC] [--frames N] [--ffmpeg PATH]   one line per frame: pts_time id
  python3 -I -X utf8 scripts/task022-frame-ids.py seek <file> --targets 180,300 [--ffmpeg PATH]          for each target frame number: ids delivered by
                                                                                                         an input-side `-ss` (the reference accurate seek)
The strip is decoded as 16 cells of 16x16 px; a cell is a 1 when its centre is bright. A frame whose strip is not (yet) refreshed reads as a
different number (e.g. 0), which is exactly the symptom of L-150.
"""
import argparse
import shutil
import subprocess
import sys

W, H = 256, 16


def decode_ids(ffmpeg, path, ss=None, frames=None):
    cmd = [ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin"]
    if ss is not None:
        cmd += ["-ss", str(ss)]
    cmd += ["-i", path, "-an", "-vf", f"crop={W}:{H}:0:0,format=gray", "-f", "rawvideo", "-vsync", "passthrough"]
    if frames:
        cmd += ["-frames:v", str(frames)]
    cmd += ["-"]
    p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=600)
    if p.returncode != 0:
        raise SystemExit("ffmpeg failed: " + p.stderr.decode("utf8", "replace")[:500])
    data = p.stdout
    fs = W * H
    out = []
    for i in range(len(data) // fs):
        f = data[i * fs:(i + 1) * fs]
        v = 0
        for bit in range(16):
            cx = bit * 16 + 8
            s = sum(f[y * W + cx + dx] for y in (6, 8, 10) for dx in (-2, 0, 2)) / 9.0
            if s > 128:
                v |= 1 << bit
        out.append(v)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["ids", "seek"])
    ap.add_argument("file")
    ap.add_argument("--ss", type=float)
    ap.add_argument("--frames", type=int)
    ap.add_argument("--targets", default="")
    ap.add_argument("--fps", type=float, default=30.0)
    ap.add_argument("--ffmpeg", default=shutil.which("ffmpeg") or "ffmpeg")
    a = ap.parse_args()
    if a.mode == "ids":
        for i, v in enumerate(decode_ids(a.ffmpeg, a.file, a.ss, a.frames)):
            print(i, v)
    else:
        for t in [int(x) for x in a.targets.split(",") if x]:
            ids = decode_ids(a.ffmpeg, a.file, ss=t / a.fps, frames=3)
            print(f"target {t}: delivered ids {ids}", "OK" if ids and ids[0] == t else "WRONG")


if __name__ == "__main__":
    sys.exit(main())
