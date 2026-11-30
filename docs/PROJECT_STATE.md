# PROJECT_STATE — aktualny, faktyczny stan projektu

Źródło prawdy o tym, **co faktycznie istnieje**. Aktualizować na końcu każdego zadania. Nie traktować jako dowodu aktualności bez weryfikacji (protokół: [CLAUDE.md](../CLAUDE.md)). Punkt wznowienia: [HANDOFF.md](HANDOFF.md).

**Ostatnia aktualizacja:** 2026-11-30 (zamknięcie Phase 00, Task 002 — przed rozpoczęciem prac P01-0)

## Faza

| Pole | Wartość |
|---|---|
| Faza zamknięta | **Phase 00 — Project Foundation: ZAMKNIĘTA, zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** ([raport](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00)) |
| Zadanie w toku | Task 002 — P01-0 (Rust toolchain i measurement harness); **P01-A i dalsze NIE rozpoczęte** |
| Ostatnie zakończone zadanie | Phase 00 (Task 001) + kontrole zamykające (Task 002 §4–5) |

## Git (stan faktyczny)

Gałąź: `main`
Liczba commitów: 1
Zdalne repozytorium: brak
Uwagi: pierwszy commit lokalny `docs: establish MomentForge project foundation` (baseline Phase 00) wykonany za zgodą właściciela (D-012); hash zapisany w `docs/BASELINES.md`. Brak push. Kolejne commity wymagają odrębnej zgody. Skrypt `scripts/check-docs.ps1` porównuje linię „Liczba commitów” z rzeczywistością.

## Zawartość repozytorium

- Logo: `assets/branding/Logo MomentForge.png` — **nietknięte** (SHA-256 w [BRANDING.md](BRANDING.md)).
- Dokumentacja: komplet wymaganych plików ([raport Phase 00](phases/PHASE_00_FOUNDATION.md#utworzone-pliki)) + [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md), [DEPENDENCIES.md](DEPENDENCIES.md), [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md); ADR 0001–0004.
- Skrypty: `scripts/check-docs.ps1` (tryby Historical/Current).
- **Kod: brak** (do czasu P01-0).

## Środowisko (skrót; źródło: [ENVIRONMENT.md](ENVIRONMENT.md))

Windows 11 Pro (konfiguracja środowiska: R-19) · Ryzen 5 5600H (6C/12T) · 31,4 GiB RAM · RTX 3060 Laptop 6 GiB + iGPU AMD · 2× NVMe · FFmpeg 8.1 (GPL, tylko dev) · VS 2019 (MSVC 14.29) · Git 2.38.1 · Rust: **jeszcze niezainstalowany** (zgoda właściciela udzielona: D-010).

## Wyniki bramek

Phase 00: [raport fazy](phases/PHASE_00_FOUNDATION.md#wyniki-bramek) i [zamknięcie](phases/PHASE_00_FOUNDATION.md#zamknięcie-phase-00). Zapisy ręczne: [MANUAL_REVIEWS.md](MANUAL_REVIEWS.md).

## Decyzje i ryzyka

- Decyzje: [DECISIONS.md](DECISIONS.md) — ADR 0001–0003 Accepted; ADR 0004 Proposed (plan badawczy Phase 01); D-011 (licencja aplikacji) otwarta, rekomendacja: projekt prywatny, prawa zastrzeżone, brak pliku LICENSE.
- Ryzyka: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — R-01…R-19 otwarte, żadne niezmierzone.
- Pomiary wydajności: **brak** ([PERFORMANCE.md §7](PERFORMANCE.md#7-wyniki-pomiarów)).

## Blokery

1. Brak toolchaina Rust — zgoda jest, instalacja w toku w ramach P01-0.
2. Brak zgody na PoC z przechwytywaniem ekranu/audio (potrzebna przed P01-A…C; poza zakresem Task 002).
3. Brak decyzji o licencji aplikacji (D-011) — nie blokuje PoC.
