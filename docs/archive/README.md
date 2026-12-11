# Archiwum dokumentacji (dosłowne, niezmienne)

Archiwum przechowuje pełną treść przeniesioną z dokumentów startowych i rejestrów podczas checkpointu **Documentation Consolidation** (2026-12-11, D-232, [ADR 0064](../adr/0064-documentation-knowledge-structure.md)). Nic nie zostało usunięte ani zredagowane: każdy fragment jest **dosłowną** kopią stanu z commita `17e7e35`.

## Zawartość

| Ścieżka | Co zawiera | Skąd |
|---|---|---|
| [2026-12-11/CLAUDE-to-2026-12-11.md](2026-12-11/CLAUDE-to-2026-12-11.md) | pełny dawny `CLAUDE.md` (z historią publikacji commitów 13–29) | `CLAUDE.md` |
| [2026-12-11/AGENTS-to-2026-12-11.md](2026-12-11/AGENTS-to-2026-12-11.md) | pełny dawny `AGENTS.md` (sekcje §4b–§4f przeniesione dosłownie do `docs/procedures/`) | `AGENTS.md` |
| [2026-12-11/PROJECT_STATE-to-2026-12-11.md](2026-12-11/PROJECT_STATE-to-2026-12-11.md) | pełny dawny stan z sekcjami „Stan po Task NNN” (Task 008–031), historią liczby commitów i wyników bramek | `docs/PROJECT_STATE.md` |
| [2026-12-11/HANDOFF-to-2026-12-11.md](2026-12-11/HANDOFF-to-2026-12-11.md) | pełny dawny HANDOFF: zgody historyczne, rekomendacje po zadaniach, pułapki P01 | `docs/HANDOFF.md` |
| [2026-12-11/ROADMAP-to-2026-12-11.md](2026-12-11/ROADMAP-to-2026-12-11.md) | pełna dawna roadmapa: zakresy i kryteria faz 00–05, statusy kolejnych zadań | `docs/ROADMAP.md` |
| [decisions/](decisions/D-001-099.md) (`D-001-099.md`, `D-100-199.md`, `D-200-299.md`) | dosłowne wiersze decyzji o statusie ostatecznym zastąpionych w `DECISIONS.md` wierszem indeksu | `docs/DECISIONS.md` |
| [issues/](issues/L-100-199.md) (`L-001-099.md`, `L-100-199.md`, `L-200-299.md`) | dosłowne wiersze ograniczeń o jednoznacznym statusie zamknięcia | `docs/KNOWN_ISSUES.md` |
| `manifest.json` | SHA-256 każdego pliku (także całych plików wierszy) i każdego wiersza (UTF-8, CRLF → LF), skrót blobu Git źródła, pełne listy identyfikatorów D/L/R sprzed migracji | — |

Nazwy kopii dokumentów startowych celowo nie brzmią `CLAUDE.md`/`AGENTS.md` — narzędzia agentowe ładują takie pliki z podkatalogów jako instrukcje.

## Jak znaleźć oryginalny zapis

1. Po identyfikatorze: wiersz `| D-xxx |` lub `| L-xxx |` w rejestrze ([DECISIONS](../DECISIONS.md), [KNOWN_ISSUES](../KNOWN_ISSUES.md)); jeśli to wiersz indeksu, odnośnik „→ pełna treść” wskazuje plik archiwum, w którym jest dokładnie jeden wiersz z tym ID.
2. Po sekcji dawnego dokumentu: kotwice dawnych nagłówków działają w kopiach z katalogu `2026-12-11/` (np. `PROJECT_STATE-to-2026-12-11.md#git-stan-faktyczny`).
3. Odnośniki względne **wewnątrz** kopii dosłownych wskazują pierwotne położenie (`docs/` lub katalog główny) i dawne sekcje — dlatego DOC-03 ich nie sprawdza (D-237); dla nich obowiązuje kontrola skrótu DOC-10.

## Zasady

- **Nie edytuje się** żadnego pliku wymienionego w `manifest.json` (zmiana = DOC-10 FAIL). Historyczne wyniki FAIL, odstępstwa i zakresy akceptacji pozostają w brzmieniu oryginalnym.
- Kolejna archiwizacja = nowa migracja: nowe pliki lub dopisanie na końcu, nowe wpisy w manifeście, wiersze indeksu w rejestrach, przypadki negatywne kontroli; zbiór identyfikatorów przed i po musi być identyczny.
- Podsumowania i wiersze indeksu nie zastępują źródłowych decyzji, wymagań i dowodów — przy wątpliwości obowiązuje treść dosłowna.
