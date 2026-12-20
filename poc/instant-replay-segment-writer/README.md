# poc/instant-replay-segment-writer (Task 049, ADR 0077)

`avi_probe.py` — próba wykonalności: jeden proces FFmpeg LGPL czyta na żywo strumień AVI ze stdin (1 wideo BGRA + 3 ścieżki PCM) i zapisuje ciągły fMP4 (HLS, bez usuwania).
Wynik i wnioski: [ADR 0077](../../docs/adr/0077-instant-replay-segment-writer.md). Produktowa implementacja: `crates/replay-engine`. Źródło syntetyczne, bez przechwytywania.

## Jak uruchomić

`python -I avi_probe.py <katalog-wyjściowy> [kodek]` (domyślnie `h264_nvenc`; `libopenh264` jako kontrola bez GPU). Skrypt generuje 6 s syntetycznego obrazu 640×360@60 i trzech ścieżek audio, podaje je na żywo do jednego FFmpeg i zapisuje `init.mp4` oraz `seg_*.m4s`; następnie sprawdza ffprobe, że fragmenty mają niezależne punkty dekodowania i że nic nie zostało usunięte. Wymaga FFmpeg LGPL z `tools/ffmpeg-lgpl` (ścieżka w nagłówku skryptu). Dwa wywołania FFmpeg i dwa ffprobe — wliczone w licznik Task 049 (109, patrz raport).

## Co próba wykazała (skrót)

- Jeden proces FFmpeg przyjmuje przez stdin żywy AVI z jednym strumieniem wideo BGRA (ujemna wysokość = obraz od góry) i kilkoma niezależnymi strumieniami PCM s16le 48 kHz; kontener nie niesie znaczników czasu, więc oś czasu wyznacza wyłącznie liczba obrazów i próbek (dokładnie jeden obraz i 800 próbek audio na ścieżkę na szczelinę 1/60 s).
- Wyjście HLS-fMP4 bez `delete_segments` daje zamknięte fragmenty pod nazwą docelową (`temp_file`) i wspólny `init.mp4`; każdy fragment zaczyna się od klatki IDR, więc daje się dekodować niezależnie.
- Odrzucone warianty: TCP lokalny (reguła projektu: brak adresu sieciowego), potoki nazwane (wymagają nowego `unsafe`/FFI), własny multiplekser (tylko wariant zapasowy), `-follow 1` (nieograniczony przyrost).
- Szczegóły decyzji, tabela wariantów i dowód kompletności fragmentu: ADR 0077.
