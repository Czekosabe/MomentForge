# Task 049 feasibility probe: ONE ffmpeg reading a live AVI stream from stdin (1 BGRA video + 3 PCM audio streams) and writing continuous fMP4 (HLS, no deletion).
import struct, subprocess, sys, time, os, math, json
W, H, FPS, SECS = 640, 360, 60, 6
FF = r'D:/Miki/Programowanie/MomentForge/tools/ffmpeg-lgpl/n8.1/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1/bin/ffmpeg.exe'
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
codec = sys.argv[2] if len(sys.argv) > 2 else 'h264_nvenc'
def chunk(tag, data):
    pad = b'\0' if len(data) % 2 else b''
    return tag + struct.pack('<I', len(data)) + data + pad
def lst(kind, body): return b'LIST' + struct.pack('<I', 4 + len(body)) + kind + body
FRAME = W * H * 4
def strl_video():
    strh = struct.pack('<4s4sIHHIIIIIIIIhhhh', b'vids', b'DIB ', 0, 0, 0, 0, 1, FPS, 0, 0xFFFFFFFF, FRAME, 0xFFFFFFFF, 0, 0, 0, W, H)
    strf = struct.pack('<IiiHHIIiiII', 40, W, -H, 1, 32, 0, FRAME, 0, 0, 0, 0)
    return lst(b'strl', chunk(b'strh', strh) + chunk(b'strf', strf))
def strl_audio():
    rate, ch, bits = 48000, 2, 16
    blk = ch * bits // 8
    strh = struct.pack('<4s4sIHHIIIIIIIIhhhh', b'auds', b'\0\0\0\0', 0, 0, 0, 0, blk, rate * blk, 0, 0xFFFFFFFF, rate * blk, 0xFFFFFFFF, blk, 0, 0, 0, 0)
    strf = struct.pack('<HHIIHHH', 1, ch, rate, rate * blk, blk, bits, 0)
    return lst(b'strl', chunk(b'strh', strh) + chunk(b'strf', strf))
avih = struct.pack('<IIIIIIIIIIIIII', 1000000 // FPS, 0, 0, 0x10, 0xFFFFFFFF, 0, 4, FRAME, W, H, 0, 0, 0, 0)
hdrl = lst(b'hdrl', chunk(b'avih', avih) + strl_video() + strl_audio() * 3)
head = b'RIFF' + struct.pack('<I', 0xFFFFFFFF) + b'AVI ' + hdrl + b'LIST' + struct.pack('<I', 0xFFFFFFFF) + b'movi'
args = [FF, '-hide_banner', '-nostdin', '-loglevel', 'warning', '-f', 'avi', '-i', 'pipe:0',
        '-map', '0:v', '-map', '0:a:0', '-map', '0:a:1', '-map', '0:a:2',
        '-vf', 'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p', '-c:v', codec]
if codec == 'h264_nvenc': args += ['-preset', 'p4', '-rc', 'cbr', '-bf', '0', '-b:v', '5000k', '-maxrate', '5500k', '-bufsize', '5000k']
args += ['-g', '60', '-forced-idr', '1', '-force_key_frames', 'expr:gte(t,n_forced*1)', '-c:a', 'aac', '-b:a', '96k',
         '-f', 'hls', '-hls_time', '1', '-hls_segment_type', 'fmp4', '-hls_flags', 'independent_segments+temp_file+omit_endlist', '-hls_list_size', '5',
         '-hls_fmp4_init_filename', 'init.mp4', '-hls_segment_filename', out + '/seg_%08d.m4s', out + '/index.m3u8']
p = subprocess.Popen(args, stdin=subprocess.PIPE, stderr=open(out + '/ffmpeg.err', 'wb'))
p.stdin.write(head)
t0 = time.time()
spf = 48000 // FPS
def tone(track, n):   # track-specific frequency burst
    f = 440 * (track + 1)
    return b''.join(struct.pack('<hh', int(8000 * math.sin(2 * math.pi * f * (n * spf + i) / 48000)), 0) for i in range(spf))
seen = []
for n in range(FPS * SECS):
    buf = bytearray(FRAME)
    # marker: 16 boxes of 20x20 in the top-left: bit i of n -> white
    for i in range(16):
        if (n >> i) & 1:
            for y in range(20):
                row = (y * W + i * 20) * 4
                buf[row:row + 80] = b'\xff' * 80
    # a blue-ish top-left pixel row marker (orientation test): bottom-left corner pixel red
    bl = ((H - 1) * W) * 4
    buf[bl:bl + 4] = b'\x00\x00\xff\xff'
    p.stdin.write(chunk(b'00db', bytes(buf)))
    for t in range(3):
        p.stdin.write(chunk(b'0%dwb' % (t + 1), tone(t, n)))
    d = t0 + (n + 1) / FPS - time.time()
    if d > 0: time.sleep(d)
    if n % 60 == 59:
        seen.append((n + 1, sorted(f for f in os.listdir(out) if f.endswith('.m4s') or f.endswith('.tmp'))[-3:]))
p.stdin.close(); p.wait(timeout=30)
print(json.dumps({'rc': p.returncode, 'secs': round(time.time() - t0, 2), 'live_listing': seen[:4]}))
print(sorted(os.listdir(out)))
