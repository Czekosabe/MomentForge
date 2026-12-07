# ADR 0053 — Dowód punktów dostępu z tablic próbek i eksperymentalny moduł smart-render (D-123…D-126)

Status: **Przyjęty jako eksperyment** (Task 021). Uzupełnia [ADR 0033](0033-smart-rendering-plan.md) (plan, nadal nie funkcja produktu) i [indeks ADR](README.md) w zakresie procesów zewnętrznych użytych jako narzędzia laboratoryjne.

## Kontekst
Task 020 pomijał krok wstecz przed dokładnym seekiem na podstawie braku `ctts` albo indeksu pakietów edytora; dowody te opisują kolejność prezentacji, nie zależności referencyjne (L-146). Smart rendering miał tylko laboratoryjny PoC w Pythonie z luką weryfikatora (L-147).

## Decyzja
1. **`edit_core::gop`** — jedyny dowód „każdy punkt synchronizacji MP4/AVC jest startem IDR bez obrazów wiodących” (z tablic `stsz/stts/ctts/stss/stsc/stco|co64` i pierwszej jednostki NAL każdej próbki synchronizacji; ograniczony, tylko do odczytu, anulowalny). Używają go: odtwarzacz (`player-mf::Session::open`: krok wstecz pomijany tylko przy `ClosedIdr`), edytor (dodatni dowód wady usuwa punkt z możliwych startów kopii), moduł smart-render i narzędzia (`mf-gopproof`, `mf-play seek-bench --prove`). Brak dowodu = zachowanie zachowawcze jak dotąd; Matroska, fragmentowany MP4 i HEVC nie są udowadniane.
2. **`edit_core::smart`** — czyste planowanie (głowa/środek/ogon z punktów IDR) i klasyfikacja źródła (MP4, H.264, 8-bit 4:2:0, CFR, SDR, dowód GOP, jeden SPS/PPS, audio AAC); każda odmowa ma wypisaną przyczynę; brak niejawnego przejścia na inny tryb.
3. **`poc/smart-render` (`mf-smartrender`)** — eksperymentalne CLI, **poza aplikacją**, domyślnie nieużywane: zewnętrzny proces `ffmpeg`/`ffprobe` (przypięte LGPL, NVENC; tylko narzędzie laboratoryjne, nie komponent produktu), wynik wyłącznie do jawnie podanego katalogu o nazwie zawierającej `smart-experimental`, plik pod nazwą tymczasową → weryfikacja w procesie (czyste dekodowanie, liczba klatek, regularna siatka czasu, ścieżki audio, parametry SPS/PPS zmierzone) → rezerwacja nazwy `create_new` → publikacja. Odmowa, anulowanie i błąd nie zostawiają pliku ani katalogu roboczego. Niezależna weryfikacja: `scripts/task021-verify.py` (walidator v2).
4. **Walidator v2** jest nową wersją (nie zmienia zamrożonej generacji `task020-smart-g4`); „nic nie zmierzono” = FAIL; minimum PSNR na klatkę, zawartość przy łączeniach, każda ścieżka audio osobno (tolerancja 2 ms), kompletność wszystkich SPS/PPS, świeżość dowodu (identyfikator przebiegu, skrót i mtime wyniku).
5. Nic z tego nie jest widoczne w UI, nie zmienia profilu domyślnego zapisu i nie jest obietnicą w README (D-120 nadal obowiązuje).

## Konsekwencje / ograniczenia
Koszt dowodu: jednostki ms–setki ms na plik (zależnie od liczby próbek i zimnego dysku). Dowód nie obejmuje Matroska/HEVC/fragmentowanego MP4. Media Foundation przy materiale z intra-refresh dostarczało błędne klatki także z krokiem wstecz (L-150) — dowód tylko odmawia, nie naprawia takiego materiału.
