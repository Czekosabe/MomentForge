# CHANGELOG

Historia rzeczywiście wykonanych zmian (nie planów). Format: najnowsze na górze. Wersjonowanie produktu rozpocznie się wraz z pierwszym wydaniem (brak wydań).

## [Unreleased]

### 2026-11-30 — Task 002 — zamknięcie Phase 00 (przed P01-0)
**Dodano**
- `docs/MANUAL_REVIEWS.md` (zapisy ręcznych kontroli G0-09/G0-10), `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`.
- Decyzje D-012…D-015 w `docs/DECISIONS.md`; rejestr dokumentacji pierwotnej w `docs/RESEARCH.md`; ryzyko R-19 (konfiguracja środowiska testowego).
- `scripts/check-docs.ps1`: tryby `Historical` (względem baseline commita lub kandydata) i `Current`; raportowanie osobno kontroli automatycznych i ręcznych.

**Zmieniono**
- ADR 0002 → Accepted; ADR 0003 → Accepted jako kierunek polityki (konfiguracja i zgodność prawna niezatwierdzone); ADR 0004 pozostaje Proposed (plan badawczy Phase 01); D-011 (licencja aplikacji) otwarta, bez pliku LICENSE.
- `docs/ENVIRONMENT.md`: poziomy weryfikacji sprzętowej V1–V5 w testach FFmpeg.
- `docs/QUALITY_GATES.md` §2: bramki historyczne i aktualne.
- Phase 00 oznaczona jako zamknięta (zatwierdzona przez koordynatora).

### 2026-11-30 — Phase 00 — Project Foundation
**Dodano**
- Lokalne repozytorium Git (`main`).
- `CLAUDE.md`, `AGENTS.md`, `README.md`, `.gitignore`.
- Dokumentacja `docs/`: `PROJECT_VISION`, `REQUIREMENTS`, `ARCHITECTURE`, `ROADMAP`, `PROJECT_STATE`, `HANDOFF`, `DECISIONS`, `QUALITY_GATES`, `PERFORMANCE`, `TESTING`, `KNOWN_ISSUES`, `ENVIRONMENT`, `BRANDING`, `RESEARCH`.
- ADR: `docs/adr/` 0001–0004 + `README.md`.
- Raport fazy `docs/phases/PHASE_00_FOUNDATION.md`.
- `scripts/check-docs.ps1` — bramka dokumentacyjna Phase 00.

**Zmieniono**
- Brak zmian w istniejących plikach (jedynym istniejącym plikiem było logo `assets/branding/Logo MomentForge.png` — nietknięte, hash w `docs/BRANDING.md`).

**Uwagi**
- Brak kodu produkcyjnego, brak instalacji narzędzi, brak przechwytywania ekranu/audio/mikrofonu.
