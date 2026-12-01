# Phase 01 / P01-G — Odtwarzanie i wielościeżkowe audio (PoC) — raport

**Status: W TOKU (Task 007, część C).** Raport jest uzupełniany wyłącznie na podstawie wykonanych pomiarów; do czasu zakończenia pomiarów **żaden scenariusz G01–G12 nie ma statusu PASS**.

Powiązania: [FEATURE_BACKLOG](../FEATURE_BACKLOG.md) (REQ-PLY-07…10, REQ-AUD-09, REQ-LIB-15), [REQUIREMENTS](../REQUIREMENTS.md), [PERFORMANCE §3a](../PERFORMANCE.md#3a-budżety-stanów-aplikacji-task-007--propozycje), [DECISIONS D-036](../DECISIONS.md).

## 1. Zakres

Minimalny Proof of Concept odtwarzacza jako podstawa przyszłej biblioteki i edytora: otwieranie lokalnych plików, odczyt metadanych i ścieżek, odtwarzanie/pauza/wznowienie/seek, przechodzenie między klipami, sprzętowe dekodowanie (jawnie raportowane), niezależny mikser wielu ścieżek audio (1/2/4/8), stabilność i cykl życia zasobów. **Poza zakresem:** produkcyjne UI, biblioteka, edytor, eksport, przechwytywanie audio aplikacji/mikrofonu (P01-B/C), prywatne klipy właściciela, słyszalne wyjście dźwięku (wymaga osobnej zgody).

## 2. Scenariusze (kryteria rejestrowane przed pomiarami)

| ID | Zakres | Stan |
|---|---|---|
| G01 | inwentaryzacja backendów i formatów | NOT RUN |
| G02 | otwieranie plików i odczyt ścieżek | NOT RUN |
| G03 | sprzętowe dekodowanie H.264 | NOT RUN |
| G04 | HEVC i pozostałe istotne kodeki | NOT RUN |
| G05 | odtwarzanie 1080p60 | NOT RUN |
| G06 | pierwsza klatka i seek | NOT RUN |
| G07 | szybkie przełączanie plików | NOT RUN |
| G08 | mikser 1–8 ścieżek | NOT RUN |
| G09 | regulacja głośności i mute | NOT RUN |
| G10 | wielokrotne otwieranie i zwalnianie zasobów | NOT RUN |
| G11 | uszkodzone pliki, błędy i anulowanie | NOT RUN |
| G12 | opcjonalne odtwarzanie 4K60 | NOT RUN |
