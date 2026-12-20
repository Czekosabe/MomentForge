# instant-replay-media — eksperymenty potoku medialnego Instant Replay (Task 047)

Eksperyment (`poc/`), **nie kod produktu**: źródła wyłącznie syntetyczne (ffmpeg `testsrc2` z 16 polami identyfikatora obrazu i trzema sygnałami audio w oknach 0–20 / 33–53 / 66–86 ms każdego slotu 100 ms). Żadne przechwytywanie okien, pulpitu, mikrofonu ani dźwięku systemu.

- `PLAN.md` (+ `PLAN.sha256`, `PLAN.after-amend1.sha256`): plan zamrożony przed pierwszym uruchomieniem i jego jedna poprawka (z uzasadnieniem).
- `lib/t47lib.py`: wspólna biblioteka; **każde** wywołanie ffmpeg/ffprobe przechodzi przez licznik (`results/calls.log`, limit 180).
- `exp_accuracy.py` (segmenty niezależne, warianty A1/A2/A3/B/C/D), `exp_fmp4.py` (jeden ciągły multiplekser fMP4, warianty F1/F2/CF/CF2/DF), `exp_audio.py` (trzy ścieżki), `perf47.py` + `sampler.ps1` + `aggregate_perf.py` (koszt zasobów A–D).
- `results/`: surowe wyniki (JSONL/JSON) i `calls.log`; klipy i segmenty (setki MB) nie są w repozytorium.

Uruchomienie: skopiować katalog do `perf-results/task047/` (ignorowany przez Git) i uruchomić `python -I <skrypt>`; interpretacja wyników: [raport Task 047](../../docs/phases/MEDIA_PIPELINE_TASK047.md).
