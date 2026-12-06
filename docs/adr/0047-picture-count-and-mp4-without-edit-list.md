# ADR 0047 — Liczba obrazów wyniku eksportu i brak listy edycji w MP4 (D-092, D-093)

> **Zmiana (Task 017-S):** część D-093 („MP4 bez listy edycji”, `-use_editlist 0`) została WYCOFANA przez D-094 ([ADR 0048](0048-output-integrity-validation.md)): opcja opóźniała dźwięk o ≈ 21–23 ms. D-092 (liczba obrazów) obowiązuje bez zmian.

Status: **REKOMENDOWANY — decyzja z Task 017-R (naprawa L-105 i L-108)**. Data: 2026-12-06. Dotyczy `crates/export-core/src/plan.rs`, `crates/editor/src/{export,exact}.rs`, `crates/library-app/src/editor_ui.rs`.

## Problem

1. (L-105) Eksport z okna odrzucał własny plik: „277 pictures were written, 279 planned" (tabela zakresów: 278 obrazów). Plan liczył obrazy z czasów zaokrąglonych do mikrosekund, więc przy konwersji stałej częstotliwości `⌈D·R⌉` bywał o 1 za duży; zapis z kolei tracił ostatni obraz (filtr `fps` po `interleave` kończył strumień o jeden obraz za wcześnie), a przypięta podstawa czasu kodera (`-enc_time_base` źródła) przy `-fps_mode cfr` liczyła obrazy w tikach źródła.
2. (L-108, znalezione przy powtórce w prawdziwym oknie) Plik H.264/MP4 miał 278 pakietów, ale dekoder oddawał 277 obrazów. Kodery nie nadają pakietom czasu trwania, więc muxer MP4 nie zna długości OSTATNIEGO obrazu i kończy listę edycji na początku ostatniego obrazu, zaokrąglając do milisekundy; gdy ułamek milisekundy wypada „w dół" (dla czasów `k/30` s: gdy `(obrazy − 1) mod 3 = 1`), ostatni obraz jest obcinany przez każdy odtwarzacz, który honoruje listę edycji. Dotyczyło też zapisu dokładnego (Task 014).

## Decyzja

**D-092 — semantyka liczby obrazów (jedna definicja, licząca dokładnie):**
- Źródłem prawdy jest plan: dla zakresów wybranych w czasie wymiernym (`edit_core::time::Time`, licznik/mianownik) liczba obrazów wyniku to: (a) zachowanie obrazów (`Passthrough`) = liczba obrazów źródła wybranych przez zakresy (`ExactSegment::frames`, suma); (b) konwersja do stałej częstotliwości `R` = `⌈D·R⌉` liczone w arytmetyce wymiernej na DOKŁADNYM `D` (`FileInput::exact`, `frames_for`), nigdy z czasu zaokrąglonego do µs (rezerwa: wzór µs tylko, gdy brak dokładnej długości).
- Konwersja odbywa się po stronie kodera (`-fps_mode:v cfr -r:v R -frames:v N`, bez przypiętej podstawy czasu kodera), bez dodatkowego `fps` po scaleniu; liczba obrazów jest ograniczona z góry (`-frames:v`), a niedobór nie jest naprawiany — kończy się odrzuceniem.
- Weryfikacja po zapisie wymaga **równości** (`check_picture_count`): brak tolerancji, brak automatycznego wydłużania/skracania zakresów, brak cichego wymuszania CFR (konwersja tylko na żądanie użytkownika w planie).
- Niezależny dowód: regresja EXP-L105 dekoduje wynik (nie nagłówki kontenera) na materiale syntetycznym z numerowanymi obrazami i sygnałami audio.

**D-093 — MP4 bez listy edycji:** dla kontenera MP4 argumenty kodera dostają `-movflags +negative_cts_offsets -use_editlist 0` (w eksporcie i w zapisie dokładnym). Opóźnienie obrazów B przenoszą ujemne przesunięcia kompozycji, więc nic nie obcina ścieżki. Ograniczenie: czas trwania ścieżki wideo w metadanych kontenera nadal jest o jeden obraz krótszy (kończy się na początku ostatniego obrazu); dekodowanie jest kompletne (sprawdzone dekodowaniem), a Windows Media Foundation odtwarza taki plik (EXP-UI-R3).

## Dowód

`docs/phases/LIBRARY_EDITOR_UX.md` §10–§11: regresja `regression-task017r-g4` (14 przypadków + 3 kontrole negatywne PASS; stary plik binarny `task017r-g2` na przypadkach 209 obrazów: 3 × FAIL 208/209), porównanie okno↔CLI (plan, segmenty, graf, argumenty kodera identyczne).

## Konsekwencje i ograniczenia

- Weryfikacja po zapisie MP4/miks liczy PAKIETY (`verify_converted`); ukrycie obrazu przez listę edycji wykrywa dopiero dekodowanie (L-109). Zabezpieczeniem jest brak listy edycji + regresja z dekodowaniem.
- Źródła o zmiennej częstotliwości (VFR) przy konwersji: liczba obrazów wyniku jest `⌈D·R⌉`; obraz wyniku może odbiegać od czasu źródła o najwyżej jeden okres wyjściowy (L-110). Nie deklarujemy pełnej obsługi VFR ani HEVC jako źródła eksportu (komunikat „Źródło nieobsługiwane" jest zweryfikowany w oknie).
