# ADR 0043 — Tryby audio eksportu i limiter miksu (D-088)

Status: **REKOMENDOWANY — realizacja Task 016**. Data: 2026-12-05. Dotyczy `crates/editor/src/export.rs` (`export_filter_graph`, `MIX_LIMIT`), `crates/library-app/src/export_ui.rs`.

## Decyzja

1. Tryby: **osobne** (domyślny, każda ścieżka własnym strumieniem), **miks** (`aformat` 48 kHz stereo `fltp` → `amix normalize=0` → `alimiter limit=0.95`), **brak** (`anullsink` dla niepodłączonych `[aoutK]`).
2. Przesunięcia, wzmocnienie i wyciszenie ścieżek z edytora są zachowane; **wyciszenie w podglądzie ≠ wykluczenie z eksportu** (wykluczenie to osobny wybór).
3. Brak automatycznej normalizacji i wzmacniania: pojedyncza ścieżka zachowuje szczyt źródła (±1 dB); clipping miksu ograniczany tylko limiterem.
4. Limit rozmiaru dotyczy ścieżek audio (bitrate audio wlicza się do planu); tryb „osobne pliki” — limit dotyczy każdego pliku osobno.

## Kontekst i dowód

Wymaganie właściciela: brak sztucznego limitu liczby ścieżek, osobne ścieżki jako domyślne, miks jako wybór świadomy. Dowód (EXP-MIX-01, tony rozróżnialne pasmowo, niezależny `ffmpeg`): osobne — własny ton ≥ 12 dB nad innymi (zmierzono 15,5…19,9 dB); miks — trzy tony w granicach 0,5 dB, ton obcy −48 dB; 1/3/5 ścieżek; przesunięcie 800 ms zachowane; brak — 0 strumieni audio.

## Alternatywy odrzucone

Automatyczna normalizacja głośności (zmienia materiał bez wiedzy użytkownika), `amix` z domyślną normalizacją (cisza ścieżek zmienia poziomy pozostałych), brak limitera (suma trzech spójnych ścieżek ok. +2,5 dBFS = przesterowanie). Limit `alimiter` 0,95 dobrano z pomiaru: szczyt miksu −0,16 dBFS, pojedyncza ścieżka w trybie osobnym bez zmian (−6,98 vs −7,03 dBFS źródła).
