# ADR 0042 — Etykieta stałej częstotliwości klatek po `interleave` (L-92, D-087)

Status: **REKOMENDOWANY — realizacja Task 016**. Data: 2026-12-05. Dotyczy `crates/editor/src/exact.rs` (`strict_constant_rate`, `filter_graph`).

## Decyzja

Po `interleave` strumień nie ma częstotliwości klatek, a koder nadaje ostatniemu pakietowi czas trwania 8 tyknięć (kontener o 1 klatkę krótszy). Gdy **wszystkie** odstępy PTS źródła są dokładnie równe
(ułamek nieskracalny, 1…1000 fps), dopisujemy `fps=N/D:eof_action=pass` po `interleave`. Liczba klatek jest weryfikowana po zapisie (żadna nie jest dodana/usunięta). Dla VFR i czasów zaokrąglonych do ms
częstotliwości nie zgadujemy. Odrzucone: `fps` bez `eof_action=pass` (gubi klatkę), `setts`, `-enc_time_base`, `settb`, `-r`.

## Konsekwencje

TIME-04 PASS (1/3/5 zakresów, H.264/HEVC). VFR pozostaje otwarte (L-92).

## Kontekst i dowód

Objaw: trzy zakresy po 2 s dawały 180 klatek (PTS 0…5,9667 s), ale `ffprobe` podawał czas strumienia 5,967 s i 6,000 s kontenera; wcześniej opisane jako L-92 (Task 014/015) bez przyczyny. Przyczynę ustalono eksperymentami deweloperskimi (PHASE_05_B §6) i potwierdzono niezależnym dekoderem (180 obrazów, maksymalny odstęp 0,0333 s). Ryzyko poprawki: etykieta częstotliwości na źródle o nierównych odstępach mogłaby po cichu dodawać lub usuwać klatki — dlatego warunek „ściśle stała częstotliwość” i weryfikacja liczby klatek po zapisie.

## Alternatywy odrzucone

Zgadywanie częstotliwości dla VFR (zmienia liczbę klatek), `setts` (psuje kolejność PTS/DTS), `-enc_time_base 1:30` (liczba klatek poprawna, koniec nadal 5,9667 s), `-r` (konflikt z przekazaniem strumienia), `fps` bez `eof_action=pass` (traci ostatnią klatkę: 179). Ocena: scenariusz TIME-04 (1/3/5 zakresów, H.264 i HEVC, osobne pliki) — PASS.
