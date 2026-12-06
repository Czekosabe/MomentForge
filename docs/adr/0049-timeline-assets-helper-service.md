# ADR 0049 — Zasoby osi czasu edytora: miniatury i przebiegi fali jako ograniczone usługi z jednym helperem (D-098, D-099)

Status: **Rekomendowany** (Task 017-T, do przeglądu koordynatora).

## Kontekst
Edytor rysował oś czasu bez podglądu zawartości filmu i bez śladu dźwięku. Miniatury i przebiegi fali są kosztowne (dekodowanie), więc muszą być ograniczone na każdej osi: procesy, pamięć CPU, pamięć GPU, kolejka, dysk; odtwarzacz ma pierwszeństwo; zamknięcie klipu zwalnia wszystko.

## Decyzja
1. **Jeden pinowany helper `ffmpeg.exe` naraz na usługę** (zweryfikowane narzędzia edytora `HelperTools::verify`, Job Object z `proc-job`, bez shella), jeden wątek roboczy na usługę. Brak dekodera na miniaturkę, brak nowych zależności, brak `unsafe`, brak dekodera w procesie okna i brak powierzchni GPU.
2. **Miniatury** (`crates/editor/src/timeline_thumbs.rs`): wyłącznie klatki kluczowe (`-skip_frame nokey`, 1 wątek), seria ≤ 16 sąsiednich kafelków 96×54 RGB na uruchomienie, siatka na zegarze kontenera (kroki 0,25 s … 1 h, sąsiednie ≤ ×1,5), lista życzeń zastępowana w całości, uruchomienie niepasujące do nowej listy jest anulowane; gotowe kafelki zostają. Pamięć: cache CPU 12 MiB (LRU, bajtowo), ≤ 96 tekstur egui (≈ 2 MiB), lista ≤ 256, pamięć niepowodzeń ≤ 2048. Miniaturka jest PRZYBLIŻONYM obrazem miejsca (ostatnia klatka kluczowa nie późniejsza niż czas kafelka), nigdy klatką cięcia.
3. **Przebiegi fali** (`crates/editor/src/timeline_wave.rs`): fragment ≈ 60 s wszystkich ścieżek jednym uruchomieniem (`-ss/-t`, mono 8 kHz s16 do pliku na ścieżkę, czytane blokami 64 KiB i redukowane do min/max na kubełek ≥ 10 ms, pliki kasowane po fragmencie); obwiednia 2 × i8 na kubełek, łącznie ≤ 8 Mi kubełków (grubszy kubełek dla bardzo długich filmów). Położenie ścieżki: `aresample=async=1:first_pts=0` dopełnia początek późnej ścieżki prawdziwą ciszą (kontrakt silnika) — nic nie jest normalizowane do wspólnego startu. Obwiednia to SUROWY sygnał źródła; głośność podglądu, wyciszenie i solo nie są stosowane.
4. **Pierwszeństwo odtwarzacza:** odtwarzanie lub trwający zapis wstrzymuje usługi (`set_hold`): bieżące uruchomienie jest anulowane, żadne nie startuje.
5. **Zwalnianie:** `Drop` usługi anuluje helper, kończy wątek i kasuje plik roboczy; okno wykonuje to w osobnym wątku (zamknięcie klipu nie blokuje UI).
6. Pliki robocze w `%TEMP%\MomentForge-timeline-thumbs` i `%TEMP%\MomentForge-timeline-waves` (jeden plik na ścieżkę i fragment, kasowane po użyciu).

## Dowody
`scripts/task017t-thumbs-checks.ps1` (EDT-THUMB-01/02), `scripts/task017t-wave-checks.ps1` (EDT-WAVE-01/02, wzorzec zbudowany ze znanych parametrów), `scripts/measure-task017t-ui.ps1` (UX-UI-R-T, UX-RES-01/02/03 w prawdziwym oknie); kryteria zarejestrowane przed pomiarami w [LIBRARY_EDITOR_UX §13.3–13.5](../phases/LIBRARY_EDITOR_UX.md). Błąd znaleziony przez EDT-THUMB-02a (zakończone uruchomienie usuwało życzenia innego kroku siatki) naprawiony i objęty testem jednostkowym.

## Konsekwencje i ograniczenia
Miniatury i fale są przybliżeniem do orientacji, nie dowodem treści ani punktem cięcia. Kwantyzacja fali do 8 bitów (cisza głębsza niż ≈ −48 dBFS jest płaską linią). Analiza fali jest wstrzymywana podczas odtwarzania. Nie zmierzono filmów dłuższych niż 5 min ani HEVC (NOT RUN; zob. KNOWN_ISSUES).
