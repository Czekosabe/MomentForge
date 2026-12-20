# ADR 0077 — Instant Replay: zapis segmentów przez nadzorowany proces FFmpeg LGPL, wejście AVI przez stdin, wyjście fMP4 (D-311)

Status: **PROPONOWANY** (agent, Task 049, 2026-12-20; wykonawczy, krótki wg D-013; do oceny koordynatora). Wykonuje [ADR 0075](0075-instant-replay-media-pipeline.md) pkt 8 i [ADR 0074](0074-instant-replay-buffer-storage.md). Polecenie koordynatora „Tasks 049–051” (2026-12-20) upoważnia do wyboru lokalnego FFmpeg LGPL pod nadzorem jako pierwszej ścieżki, o ile spełnia warunki.

## Dokumentacja pierwotna i próba (D-013)
- Opcje muxera i demuxera odczytane z pinowanego FFmpeg n8.1 LGPL (`ffmpeg -h muxer=hls`, `-h demuxer=avi`): `hls_list_size` (domyślnie 5; ograniczona playlista), `hls_flags` `temp_file` (segment pod nazwą docelową dopiero po zamknięciu), `independent_segments`, `omit_endlist`; **`delete_segments` jest opcjonalne — bez niego FFmpeg niczego nie usuwa**, więc jedynym źródłem prawdy rotacji pozostaje model.
- Próba wykonalności (`poc/instant-replay-segment-writer/avi_probe.py`, 2 wywołania FFmpeg + 2 ffprobe/dekodowania): jeden proces FFmpeg czyta **na żywo strumień AVI ze stdin** (1 obraz BGRA 32 bpp z ujemną wysokością = góra-dół, 3 niezależne strumienie PCM 48 kHz) i zapisuje `init.mp4` + fragmenty `seg_NNNNNNNN.m4s` co 1 s (NVENC `h264_nvenc`, `-g 60 -bf 0 -forced-idr 1`, 3 × AAC). Fragment N pojawia się ≈ 1 s po zakończeniu jego danych; po sklejeniu bajtów `init.mp4` + fragmentów ffprobe widzi 1 obraz H.264 + 3 AAC, a dekodowana klatka 100 niesie identyfikator 100, orientacja poprawna.

## Porównanie wariantów wejścia dla wielu strumieni na żywo
| Wariant | Ocena |
|---|---|
| **A. AVI na stdin (wybrany)** | jeden proces, brak gniazd, brak `unsafe`, ograniczone bufory (potok), znaczniki czasu wynikają z liczby klatek/próbek (CFR + Slots, jak w ADR 0072); wymaga własnego pisarza AVI (~150 linii) |
| B. gniazda TCP na pętli zwrotnej | łamie regułę „żaden adres sieciowy nie jest przekazywany” (encode.rs), otwiera port |
| C. nazwane potoki Windows | wymaga nowego `unsafe`/FFI i wpisu w UNSAFE_INVENTORY |
| D. własny multiplekser fMP4 w Rust + procesy kodujące | większy kod i ryzyko zgodności; pozostaje wariantem zapasowym |
| E. `-follow 1` na rosnących plikach PCM | nieograniczony wzrost plików na dysku |

## Decyzja (proponowana)
1. Nowy crate `replay-engine` (`forbid(unsafe_code)`) uruchamia FFmpeg wyłącznie przez `proc-job::spawn_in_job` (Job Object, `kill on close`), z lokalnej, pinowanej ścieżki; żaden adres sieciowy, brak pobierania.
2. Jeden proces na sesję. Wejście: AVI na stdin (obraz + N strumieni PCM). Wyjście: HLS fMP4, `hls_time 1`, `hls_list_size 5`, `temp_file`, bez `delete_segments`, GOP 60 (`-forced-idr`, `-force_key_frames`), bez B-klatek.
3. **Gotowość fragmentu** nie wynika z „pojawienia się następnego numeru”: fragment jest gotowy, gdy (a) istnieje pod nazwą docelową (`temp_file`), (b) struktura pudełek ISO BMFF jest kompletna (`moof`+`mdat`, suma rozmiarów = rozmiar pliku), (c) wszystkie ścieżki mają znaczniki czasu z `tfdt`/`trun`. Model dostaje segment wyłącznie jako zamknięty.
4. Rozdzielenie dostępności historii logicznej od gotowości pliku także w modelu: `Slice.sealed`, `SaveTicket::ready()`; eksport czeka (ograniczenie czasu) na gotowość.
5. Katalog sesji z plikiem-znacznikiem (`.mf-replay-buffer`) **poza korzeniami biblioteki**, sprawdzany przy starcie i przy dodaniu folderu po starcie (kanonizacja: junction, dowiązania, zagnieżdżenie, wielkość liter); skaner biblioteki pomija każdy katalog ze znacznikiem.
6. Indeks sesji wersjonowany (`mf-replay-index 1`), ograniczony liczbą segmentów, zapisywany atomowo; po awarii pozostałości są rozpoznawane po znaczniku i **nigdy nie publikowane** (usuwane jako prywatne dane bufora własnego katalogu roboczego).
7. Eksport: sklejenie `init.mp4` + zamkniętych fragmentów, remux kopią do osi zerowej, weryfikacja, atomowe opublikowanie pod unikalną nazwą bez nadpisywania. Dokładność granic: Task 050.

## Konsekwencje
Pierwsza droga używa istniejącego mechanizmu procesu (Job Object) i bez nowych zależności natywnych. Koszt: jeden proces FFmpeg na sesję i przesyłanie surowych klatek BGRA potokiem (jak w istniejącym nagrywaniu); koszt do pomiaru w Task 051. Jeżeli pomiar lub niezawodność wykaże ograniczenia, wariant D pozostaje do osobnej decyzji.

**Notatka statusu (Task 050, D-312):** zapis klipu: domyślnie `Exact` (nie sklejanie całych fragmentów z Task 049); model trzyma `historia + 1 fragment` dla pre-rollu audio, pliki pośrednie eksportu w prywatnym katalogu sesji (nigdy w bibliotece), limit eksportów atomowo.
