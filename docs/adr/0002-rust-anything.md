# ADR 0002 — Rust Anything: nie wykorzystywać na obecnym etapie

Status: **Accepted** (zatwierdzone przez koordynatora w Task 002, 2026-11-30; rekomendacja agenta z Phase 00)
Data: 2026-11-30

## Kontekst
Właściciel wskazał `https://github.com/erkamyaman/rust-anything`. Analiza (odczyt publicznych plików repozytorium przez API GitHub, 2026-11-30; szczegóły i źródła: [RESEARCH.md](../RESEARCH.md#analiza-rust-anything-rekomendacja-nie-wykorzystywać)): narzędzie służy do **migracji istniejącego kodu** (TS/JS, Python, Go, Ruby, Java, C, C#, PHP…) do Rust z nagrywaniem zachowania oryginału, testami różnicowymi i bramką `gate`. Jest młode (repo z 2026-11-16, v5.1.0 w dniu analizy), bardzo szybko się zmienia. `rust-anything setup` modyfikuje konfigurację kilku agentów (m.in. Claude Code: rejestracja MCP i kopia skilla do `~/.claude/skills/`). `record` wykonuje kod oryginału; sandbox nie działa na Windows.

## Opcje
1. **Wykorzystać** jako narzędzie/bramkę — brak oryginału do migracji; GG zamknięty; nowa powierzchnia ryzyka.
2. **Wykorzystać wybrane elementy** — koncepcje (testy różnicowe względem wyroczni, bramka „zgodność albo nie”) da się zrealizować własnymi testami z `ffprobe`/`ffmpeg` jako wyrocznią.
3. **Odłożyć decyzję** — możliwe, ale nie ma bodźca do powrotu bez konkretnego kodu do migracji.
4. **Nie wykorzystywać** — wybrane.

## Decyzja
**Opcja 4: nie wykorzystywać** jako zależności, mechanizmu agentów ani bramki. **Nie instalować narzędzia, nie uruchamiać `rust-anything setup`, nie modyfikować konfiguracji agentów.** MomentForge ma własne bramki ([QUALITY_GATES.md](../QUALITY_GATES.md)). Dozwolone jest wykorzystywanie *idei* testów różnicowych i kontroli zgodności zachowania, realizowanych własnymi narzędziami.

## Warunek ponownej oceny
Pojawi się konkretny fragment kodu (np. biblioteka open source) wybrany do migracji na Rust. Wtedy: użycie wyłącznie w izolowanej kopii, bez `setup`, po zgodzie właściciela, z przeglądem aktualnego stanu projektu i licencji (README: MIT OR Apache-2.0; metadane GitHub: Apache-2.0).
