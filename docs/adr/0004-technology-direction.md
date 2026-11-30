# ADR 0004 — Kierunek technologiczny do weryfikacji w Phase 01

Status: **Proposed.** Zatwierdzony przez koordynatora (Task 002, 2026-11-30) **wyłącznie jako plan badawczy Phase 01**. W odniesieniu do ostatecznych wyborów implementacyjnych ADR pozostaje Proposed: egui, FFmpeg, konkretny mechanizm przechwytywania i architektura wieloprocesowa **nie są** zatwierdzonymi rozwiązaniami. Kolejne decyzje zapadną na podstawie rzeczywistych wyników PoC.
Data: 2026-11-30 · Podstawa: [RESEARCH.md](../RESEARCH.md), [ARCHITECTURE.md](../ARCHITECTURE.md), [ENVIRONMENT.md](../ENVIRONMENT.md)

## Kierunek badawczy (hipotezy robocze PoC)

| Obszar | Kierunek | Odrzucone/wątpliwe | PoC rozstrzygający |
|---|---|---|---|
| Język/struktura | Rust, Cargo workspace, crate'y wg [ARCHITECTURE §2](../ARCHITECTURE.md#2-widok-warstwowy-proponowany-podział-crateów--nazwy-robocze) | — | — |
| WinAPI | `windows-rs` lub `windows-sys` (wersja i wybór do ustalenia per PoC; w P01-0 harness planowo używa `windows-sys`; rejestr zależności: [DEPENDENCIES.md](../DEPENDENCIES.md)) | — | P01-A/B |
| Obraz | WGC (główny), DXGI DD (fallback) | hooki w procesy gier | P01-A |
| Audio | WASAPI + process loopback; własny graf źródło→ścieżka→miks | zależność od Sonar | P01-B/C |
| Kodowanie | enkodery HW (NVENC/AMF/QSV/MF) przez FFmpeg LGPL | AV1 jako domyślny (brak HW encode na dev-laptopie) | P01-D |
| Kontenery | MKV nagrywanie/replay; MP4 eksport; fMP4 do oceny | — | P01-E |
| Odtwarzanie | własny pipeline FFmpeg HW decode + mixer; libmpv jako odniesienie | WebView `<video>` | P01-G |
| UI | egui(wgpu) kandydat 1; Slint/iced do porównania | Tauri (narzut procesu/WebView) | P01-H |
| Baza | SQLite (WAL) | — | Phase 02 |
| Izolacja | proces pomocniczy dla probe/decode (i ewentualnie capture/encode) | wieloprocesowość „na zapas” | P01-F |

## Warunek przejścia z Proposed do Accepted (per obszar)
Wynik PoC z mierzalnymi kryteriami ([PHASE_00_FOUNDATION.md §Propozycja Phase 01](../phases/PHASE_00_FOUNDATION.md#propozycja-phase-01)), **przeczytanie dokumentacji pierwotnej przed PoC (D-013)** i zatwierdzenie koordynatora; każda pozycja może zostać zastąpiona osobnym ADR.
