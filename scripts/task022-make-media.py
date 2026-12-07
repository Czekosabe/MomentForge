#!/usr/bin/env python3
"""Task 022: SYNTHETIC test source for the validator v2.1 and the practical cases (no private recording involved). Development tool: uses the pinned LGPL ffmpeg
(h264_nvenc) exactly like task020-smart-poc.py make-synth. Written to --out-dir; an existing file is never overwritten.

  s22_tracks3.mp4   1080p30, 40 s, closed GOP (keyint 60), 2 B-frames, three audio tracks:
                      a0  white noise gated by silence (digital silence in the gaps)          -> measurable signal with exact-zero gaps
                      a1  digital silence for the whole file (anullsrc)                       -> "digitally silent" track
                      a2  QUIET but real noise, about -70 dBFS RMS, continuous                -> quiet signal
                    tracks carry distinct titles (identity) and the same codec/rate/layout.
  s22_periodic.mp4  same video, one audio track = a 440 Hz sine (periodic: delay ambiguous modulo the period)
"""
import argparse, os, subprocess, sys


def run(cmd):
    p = subprocess.run(cmd, capture_output=True, stdin=subprocess.DEVNULL)
    if p.returncode != 0:
        raise SystemExit("ffmpeg failed: " + p.stderr.decode("utf-8", "replace")[-500:])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ffmpeg-dir", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--seconds", type=int, default=40)
    a = ap.parse_args()
    ffm = a.ffmpeg_dir.rstrip("\\/") + "/ffmpeg.exe"
    os.makedirs(a.out_dir, exist_ok=True)
    d = a.seconds
    vid = ["-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=%d" % d]
    venc = ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "24", "-b:v", "0", "-maxrate", "30M", "-bufsize", "60M", "-g", "60", "-bf", "2", "-profile:v", "high", "-pix_fmt", "yuv420p"]
    f1 = os.path.join(a.out_dir, "s22_tracks3.mp4")
    if os.path.exists(f1):
        print("exists, kept:", f1)
    else:
        run([ffm, "-hide_banner", "-v", "error", "-y"] + vid + [
            "-f", "lavfi", "-i", "anoisesrc=d=%d:c=white:r=48000:seed=11:a=0.5" % d,
            "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo",
            "-f", "lavfi", "-i", "anoisesrc=d=%d:c=pink:r=48000:seed=33:a=0.0003" % d,
            "-filter_complex",
            "[0:v]noise=alls=10:allf=t,format=yuv420p[v];"
            "[1:a]volume='if(lt(mod(t,3.1),2.0),1,0)':eval=frame,aformat=channel_layouts=stereo[a0];"
            "[2:a]atrim=duration=%d,aformat=channel_layouts=stereo[a1];"
            "[3:a]aformat=channel_layouts=stereo[a2]" % d,
            "-map", "[v]", "-map", "[a0]", "-map", "[a1]", "-map", "[a2]"] + venc + [
            "-c:a", "aac", "-b:a", "160k", "-ar", "48000",
            "-metadata:s:a:0", "title=noise", "-metadata:s:a:1", "title=silence", "-metadata:s:a:2", "title=quiet",
            "-metadata:s:a:0", "language=pol", "-metadata:s:a:1", "language=eng", "-metadata:s:a:2", "language=deu", "-movflags", "+faststart", f1])
        print("made", f1)
    f2 = os.path.join(a.out_dir, "s22_periodic.mp4")
    if os.path.exists(f2):
        print("exists, kept:", f2)
    else:
        run([ffm, "-hide_banner", "-v", "error", "-y"] + vid + ["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=%d" % d,
            "-filter_complex", "[0:v]noise=alls=10:allf=t,format=yuv420p[v];[1:a]aformat=channel_layouts=stereo[a0]", "-map", "[v]", "-map", "[a0]"] + venc + [
            "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-movflags", "+faststart", f2])
        print("made", f2)
    return 0


if __name__ == "__main__":
    sys.exit(main())
