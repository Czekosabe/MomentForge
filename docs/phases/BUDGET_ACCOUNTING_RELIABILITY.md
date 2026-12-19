# Niezawodność rozliczania czasu budżetu — etap `budgetfix` (D-303, L-305)

Etap techniczny zlecony poleceniem koordynatora (2026-12-16, sekcja 4) po incydentach rozliczania czasu w Task 041/042. Budżet: `work` 3 000 s, `final` 4 500 s (księga `perf-results/budgetfix/budget`, identyfikator `budgetfix`, poza Git). Stan: wdrożone jako narzędzia w `scripts/`; publikacja razem z kolejnym zakresem zgodnie z [PUBLICATION.md](../procedures/PUBLICATION.md).

## 1. Analiza incydentów
| Incydent | Przyczyna w mechanizmie | Zachowanie nowego narzędzia |
|---|---|---|
| Oczekiwanie na koordynatora księgowane jako praca (2 812,9 s; 4 155,9 s; 414,6 s) | synchronizacja zegarem ściennym księguje każdą sekundę od ostatniego znacznika | `WaitBegin`/`WaitEnd`/`WaitAdd`: oznaczone oczekiwanie jest wyłączone z księgowania; ponad 1 800 s nieoznaczonego czasu = `BUDGET-UNCERTAIN` |
| Podwójne księgowanie okien (D-278a) | odejmowanie sumy sekund wpisów zamiast unii przedziałów | unia przedziałów; nakładki liczone raz |
| **Ujemne korekty (−7 383,4 s) → 7 477 s zamiast ≈ 94 s** | `wall − Σ seconds` z `seconds < 0` dodaje czas | linie `correction` i `seconds ≤ 0` nie tworzą przedziału; test T1 odtwarza przypadek, mutant „covered” (algorytm historyczny) jest wykrywany przez T1 |
| Brak identyfikatora księgi | domyślna ścieżka księgi | `-Dir` i `-Task` obowiązkowe; zgodność z `limits.json`; każdy wpis niesie `task` |
| Nieograniczone oczekiwanie / brak rezerwy | brak kontroli przed etapem | `Check -NeedSeconds -ReserveSeconds` |
| Błędna klasyfikacja `work`/`final` | kategoria domyślna | `-Category` obowiązkowe i walidowane względem `limits.json`; rekwalifikacja nadal wymaga korekty autoryzowanej przez koordynatora (D-289a) |
| Ciche pomijanie błędów | wyjątki połykane przez wywołującego | każdy stan niepewny = komunikat `BUDGET-UNCERTAIN` i exit ≠ 0, bez zapisu |

## 2. Rozwiązanie
`scripts/mf-budget-time.ps1` (funkcje czystej logiki: odczyt ścisły, przedziały, unia, oczekiwania, kursor synchronizacji) i `scripts/budget-sync.ps1` (SyncStart, WaitBegin, WaitEnd, WaitAdd, Sync, Check). Narzędzie wyłącznie **dopisuje** linie; `budget-ledger.ps1` i istniejące księgi bez zmian. Procedura użycia: [EVIDENCE.md §4d](../procedures/EVIDENCE.md).

## 3. Testy
`scripts/test-budget-sync.ps1` na księgach syntetycznych (target/budget-sync-test, usuwany po teście): **12 przypadków PASS** (T1 historyczny; T2 oczekiwanie; T3 idempotencja; T4 nakładanie; T5 inny identyfikator; T6 uszkodzona linia; T7 długa luka; T8 otwarte oczekiwanie; T9 brak znacznika startu; T10 `WaitEnd` bez `WaitBegin` przed zapisem; T11 rezerwa; T12 oczekiwanie dopisane po fakcie) oraz **6 mutantów wykrytych** (wait, merge, covered, strict, task, guard). Q-19 (`check-ps-scripts.ps1`): 0 uwag. Własny błąd w trakcie prac: pułapka PowerShella (`@()` i `return` rozwijają kolekcję z jedną parą `[start,end]` do dwóch liczb) wykryta przez testy i poprawiona (`return , $m`, listy typowane) — zapis w historii etapu, nie ukryty.

## 4. Ograniczenia (L-305)
Zob. L-305: `budget-ledger.ps1` nadal sumuje `seconds` niezależnie od klasy; czas lokalny bez obsługi zmiany czasu letniego; test niepodpięty do `quality.ps1`; historyczne księgi bez migracji; rekwalifikacja `work`/`final` nadal przez korektę koordynatora. Mechanizmy chronione przez środowisko (edycja księgi) nie zostały zmienione ani obejście ich nie było próbowane.

## 5. Retrospektywa (≤ 10 linii)
- Dobrze: przypadek historyczny jest odtwarzany na księdze syntetycznej (mutant „covered” = algorytm historyczny jest wykrywany przez T1); mutanty zabijane przez właściwe przypadki, nie przez „wszystko pada”.
- Źle: pierwsza wersja testów dawała pozornie „zabite” mutanty, bo cała implementacja padała na pułapce `@()`; wykryte dopiero po odczycie, które przypadki padają na kodzie rzeczywistym.
- Następnym razem: najpierw uruchamiać przypadki na kodzie rzeczywistym i dopiero potem liczyć mutanty; używać `Write-Host` diagnostycznego w teście od razu.
