# ADR 0001 — Rejestrowanie decyzji, język dokumentacji, repozytorium

Status: **Accepted** (decyzja organizacyjna wynikająca wprost z zadania Phase 00)
Data: 2026-11-30 · Decydent: właściciel projektu (zadanie), wykonanie: Claude Code

## Kontekst
Projekt jest rozwijany przez wiele niezależnych sesji i trzy strony (właściciel, ChatGPT, Claude Code). Wiedza nie może żyć w historii rozmów.

## Decyzja
1. Istotne decyzje architektoniczne zapisujemy jako ADR w `docs/adr/` i w rejestrze `docs/DECISIONS.md`.
2. Dokumentacja po polsku z angielskim nazewnictwem technicznym; kod, komentarze w kodzie i komunikaty commitów po angielsku.
3. Repozytorium: lokalne repo Git w katalogu projektu (gałąź `main`). Sprawdzono, że katalog nie leżał w innym repozytorium. Brak zdalnego, brak `push`, **brak commitów bez zgody właściciela**.
4. Jedno źródło prawdy per kategoria informacji; pozostałe dokumenty linkują ([AGENTS.md §2](../../AGENTS.md)).
5. Statusy kontroli ograniczone do PASS/FAIL/BLOCKED/NOT RUN/N/A.

## Konsekwencje
Wymagany narzut dokumentacyjny w każdej sesji; automatycznie kontrolowany przez `scripts/check-docs.ps1`.

## Ponowna ocena
Jeśli narzut przestanie być proporcjonalny — uprościć strukturę po decyzji koordynatora.
