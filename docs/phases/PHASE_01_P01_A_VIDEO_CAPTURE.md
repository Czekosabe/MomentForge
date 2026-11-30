# PHASE 01 / P01-A — Video Capture Proof of Concept (raport)

Zadanie: Task 003, część B. **Stan: w toku** — wyniki poniżej uzupełniane wyłącznie z rzeczywistych uruchomień (`scripts/run-p01a.ps1`, `perf-results/p01a/`). Do czasu wpisania wyniku każdy scenariusz ma status `NOT RUN`.
Decyzje: [ADR 0006](../adr/0006-windows-bindings-p01-a.md) (wiązania Windows — decyzja badawcza), D-018. Poprzedni etap: [P01-0R](PHASE_01_P01_0R_HARNESS_HARDENING.md).

Nie oznaczamy R-03 / R-04 / R-08 jako w pełni zamkniętych. Nie rozpoczęto P01-D/B/C, kodowania, audio ani gier.

## Kryteria ustalone PRZED pierwszym uruchomieniem
Zapisane w nagłówku `scripts/run-p01a.ps1` (A01–A13). Główne kryterium (A03): ≥ 10 min źródła 1080p60 o zweryfikowanym rozmiarze i tempie, ≥ 99,5% unikalnych klatek dostępnych (mianownik jawny: patrz niżej), brak nieograniczonego wzrostu RAM/uchwytów/tekstur, brak awarii i procesów-sierot. **FAIL zostaje zachowany i przeanalizowany.**

Mianowniki (`poc/capture-poc/src/compare.rs`): **PRIMARY** = klatki wyprodukowane przez źródło między czasem prezentacji pierwszej i ostatniej przechwyconej klatki (pomija start i zatrzymanie sesji); **strict** = klatki zaprezentowane w `[start, stop]` sesji. Raportowane są oba.

## Wyniki scenariuszy

| ID | Scenariusz | Status |
|---|---|---|
| A01 | Inwentarz GPU, mapowanie LUID DXGI↔PDH, D3D11 | NOT RUN |
| A02 | Smoke WGC własnego okna | NOT RUN |
| A03 | WGC 1080p60, 10 min | NOT RUN |
| A04 | Źródło statyczne | NOT RUN |
| A05 | Zmiana rozmiaru | NOT RUN |
| A06 | Zamknięcie źródła w trakcie | NOT RUN |
| A07 | Start/stop ×20 | NOT RUN |
| A08 | Przeciążony odbiorca | NOT RUN |
| A09 | Anulowanie i timeout | NOT RUN |
| A10 | Macierz adapterów | NOT RUN |
| A11 | Liczniki GPU na własnych procesach | NOT RUN |
| A12 | DXGI Desktop Duplication (osobna zgoda + potwierdzenie monitora) | NOT RUN |
| A13 | Wstrzykiwanie błędów | NOT RUN |
