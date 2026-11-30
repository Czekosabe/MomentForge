# TESTING — strategia, procedury i scenariusze testowe

Źródło prawdy dla strategii testów. Bramki i statusy: [QUALITY_GATES.md](QUALITY_GATES.md). Wydajność: [PERFORMANCE.md](PERFORMANCE.md). Stan na Phase 00: **brak kodu, brak testów aplikacji**; istnieje wyłącznie bramka dokumentacyjna (`scripts/check-docs.ps1`).

## 1. Piramida testów (docelowa)

| Warstwa | Cel | Narzędzia (kandydaci) | Od fazy |
|---|---|---|---|
| Jednostkowe | logika czysta: czas/PTS, EDL, planer eksportu, estymator rozmiaru, jednostki (MB/MiB/Mb/s), polityki buforów | `cargo test`/`cargo nextest` | 01 |
| Property-based | niezmienniki: konwersje czasu bez dryfu, EDL (cięcia nie zmieniają źródła), estymator monotoniczny, bufory ograniczone nigdy nie przekraczają limitu | `proptest` | 01–02 |
| Integracyjne | potoki z prawdziwymi plikami (probe, demux, mux, export), baza, watcher | `cargo test --test`, fixture'y w `tests/fixtures/` | 02 |
| Poprawność plików multimedialnych | pliki wynikowe odtwarzalne i spójne | `ffprobe`/`ffmpeg -xerror -f null` jako **wyrocznia zewnętrzna** | 01 |
| Regresyjne | każdy naprawiony błąd ma test | zestaw w repo | od pierwszego błędu |
| Fuzzing | parsery wejść niezaufanych, planer eksportu, deserializacja projektów | `cargo fuzz` (Windows/MSVC — do potwierdzenia), alternatywa: `proptest` z generatorami bajtów | 02+ |
| Obsługa błędów | utrata źródła, pełny dysk, uszkodzone pliki | testy z wstrzykiwaniem błędów | 01+ |
| Wydajnościowe | budżety z PERFORMANCE | benchmarki, harness trendów | 01+ |
| Długotrwałe/odpornościowe | wycieki, dryf, stabilność | harness nocny | 01 (PoC) → 08 |
| UI | zachowanie krytyczne UI (responsywność, brak blokad) | testy logiki UI + ręczne scenariusze; automatyzacja UI do oceny | 01+ |
| Dokumentacja | aktualność | `check-docs.ps1` | 00+ |

## 2. Zasady

1. Testy sprawdzają **zachowanie**, nie implementację; asercje nie są osłabiane dla „zielonego” wyniku.
2. Wyrocznie zewnętrzne dla mediów: `ffprobe`/`ffmpeg` (lokalnie GPL build dev — narzędzie testowe, nie część dystrybucji).
3. Fixture'y: małe, **syntetyczne**, generowane skryptem (`lavfi` — jak w audycie), wersjonowane przez skrypt, nie przez pliki binarne; pliki binarne tylko wyjątkowo (`git add -f`) i opisane tutaj. Brak prawdziwych nagrań użytkownika w repo.
4. Testy nie zależą od dostępności konkretnego GPU: testy wymagające sprzętu mają jawny status `BLOCKED` gdy brak urządzenia (nie PASS, nie ciche pominięcie).
5. Testy wymagające przechwytywania ekranu/audio są oznaczone i uruchamiane tylko świadomie (zgoda właściciela, profil `capture` — nie w `quick`).
6. Każdy test długotrwały ma harness z metrykami zasobów i test kontrolny „celowy wyciek”.

## 3. Korpus plików multimedialnych (plan; Phase 02)

Pliki poprawne: H.264/HEVC/AV1 × MP4/MKV/fMP4 × CFR/VFR × 1…N ścieżek audio × Opus/AAC × różne rozdzielczości/FPS/proporcje; pliki graniczne: zero ścieżek audio, ścieżki o różnych częstotliwościach, bardzo długie, duże, z metadanymi Unicode w ścieżce. Pliki uszkodzone: obcięte w losowym punkcie, zerowy rozmiar, zepsuty nagłówek/indeks, losowe bajty, niekompletne (brak `moov`), nagłe zakończenie zapisu. Oczekiwanie: **brak crashu/panic i brak nieograniczonego użycia zasobów**; czytelny błąd; aplikacja żyje.

## 4. Testy dryfu i synchronizacji A/V (Phase 01+)

Syntetyczne źródło impulsów: sygnał audio „klaps” + błysk obrazu o znanym czasie → pomiar różnicy PTS w pliku wynikowym w czasie (1 h i 2 h) → limit dryfu z [PERFORMANCE.md](PERFORMANCE.md). Test z celowym dryfem zegara (resampling ±100 ppm) — korekcja ma go ograniczyć.

## 5. Scenariusze odpornościowe

Pełna lista S-01…S-18: [PERFORMANCE.md §6](PERFORMANCE.md#6-scenariusze). Dla każdego scenariusza w fazie wykonania definiujemy: **warunek początkowy, wstrzyknięcie błędu, oczekiwane zachowanie, metrykę sukcesu, sposób sprzątania**. Zasada: każdy scenariusz kończy się albo odzyskaniem danych, albo jawnym, poprawnym komunikatem — nigdy cichą utratą.

## 6. Macierz wymagań i testów

W Phase 00 puste (nie ma testów); wypełniana od Phase 01. Format:

| Wymaganie | Typ testu | ID testu | Faza | Status ([QUALITY_GATES.md](QUALITY_GATES.md#1-statusy-jedyne-dozwolone)) |
|---|---|---|---|---|
| REQ-NFR-10 (dokumentacja aktualna) | `check-docs.ps1` | G0-01…G0-08 | 00 | zob. [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek) |
| pozostałe REQ-* | *do zdefiniowania w fazie realizacji* | — | 01+ | NOT RUN |

## 7. Środowiska testowe

Laptop referencyjny: [ENVIRONMENT.md](ENVIRONMENT.md) (AMD Ryzen 5 5600H + RTX 3060 Laptop, Windows 11). Ograniczenia: jedna konfiguracja sprzętowa (brak Intel QSV, brak AMD dGPU, brak Windows 10) — zakres wsparcia w dokumentacji musi to odzwierciedlać (R-12). CI zdalne: nie ustalono (brak zdalnego repo; wymaga zgody właściciela).
