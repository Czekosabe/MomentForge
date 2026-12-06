# ADR 0048 — Integralność pliku wynikowego: przepisanie MP4 i walidacja przez dekodowanie (D-094, D-095, D-096)

Status: **Rekomendowany** (Task 017-S, do przeglądu koordynatora). Zastępuje D-093 (ADR 0047, część „MP4 bez listy edycji”).

## Kontekst
Task 017-R znalazł w prawdziwym oknie plik MP4 z 278 pakietami wideo, z którego dekoder zwracał 277 obrazów (L-108), a weryfikacja po zapisie tego nie wykryła, bo liczyła pakiety (L-109). Poprawka D-093 (`-use_editlist 0`) przywracała obraz, ale usuwała przycięcie startowe AAC: dźwięk spóźniony o ≈ 21–23 ms (ukryte progiem 30 ms ewaluatora). Oficjalna dokumentacja FFmpeg (ffmpeg-formats, muxer `mov`): opcja `use_editlist` włącza/wyłącza listę edycji; domyślnie lista jest zapisywana, gdy potrzebna; pakiety kodera mają czas trwania 0, więc ostatnia próbka nie ma znanego czasu trwania.

## Diagnoza (zmierzona; `scripts/task017s-mp4-variants.ps1`, `perf-results/task017s/mp4-variants-*`)
| Wariant | pakiety / obrazy zdekodowane | czas ścieżki | audio |
|---|---|---|---|
| A: pierwotny (domyślny muxer) | 278 / 277 | 9,233 s | przycięcie AAC zachowane |
| K: D-093 (`use_editlist 0`) | 278 / 278 | 9,267 s | start audio +21–23 ms |
| S/T: `setts=duration=512` | 278 / 275 | bez zmian | — |
| U/V: przepisanie `-c copy` pliku A | 278 / 278 | 9,267 s | przycięcie AAC zachowane |
`-r` z `-fps_mode passthrough` jest odrzucane przez FFmpeg.

## Decyzja
1. **D-094:** po udanym kodowaniu do MP4 plik jest przepisywany `-map 0 -c copy -f mp4` do pliku obok (nazwa pochodna tymczasowego), po czym zastępuje tymczasowy (rename); błąd/anulowanie usuwa kopię. Dotyczy eksportu i zapisu dokładnego do MP4; MKV bez zmian. Zakres zweryfikowany: H.264 + AAC w MP4 (CFR/VFR, B-klatki, wiele zakresów, konwersja FPS; przypadki G–N regresji EXP-L105 w generacji `task017s-g5`).
2. **D-095:** walidacja (eksport, zapis dokładny): struktura (strumienie, kodeki, liczba pakietów, czasy każdego obrazu względem planu), początek audio ≤ 50 ms, długości audio ±100 ms, następnie PEŁNE dekodowanie przez pomocniczy `ffmpeg.exe` (`-v error`, `-progress`, `-fps_mode:v passthrough`, `-f null -`; klatki odrzucane na bieżąco, pamięć stała) i równość `obrazy zdekodowane == plan` (dla zapisu szybkiego: `== pakiety wideo`); ponowny pomiar rozmiaru i kontrola twardego limitu tuż przed publikacją. Postęp (procent z `out_time`), anulowanie (zabija proces pomocniczy, brak publikacji, plik tymczasowy usunięty), limit czasu 1800 s.
3. **D-096:** patrz DECISIONS.

## Konsekwencje
Koszt walidacji (zmierzony, `perf-results/task017s/res-1`): film 300 s 720p30, 3 ścieżki: pełne dekodowanie ≈ 3,2–4,7 s; szczyt prywatnej pamięci procesu dekodującego 86,7 MiB (10 s) → 110,2 MiB (300 s), bez wzrostu z długością; szczyt drzewa procesów całego eksportu 495 MiB; po zakończeniu lub anulowaniu brak procesów. Odrzucone ryzyko: walidator nie jest „dowodem próbkowym” — liczy wszystkie obrazy. Granice: zgodność treści obrazu z planem (numery klatek) sprawdzają scenariusze regresji, nie walidator produkcyjny; zapis szybki bez izolacji (`--in-process`) nie dekoduje.
