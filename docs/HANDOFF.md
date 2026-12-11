# HANDOFF — wznowienie pracy w nowej sesji

Krótki punkt wznowienia (≈ 6 KB; wzór: decyzje aktywne, odrzucone podejścia, otwarte kroki z oznaczeniem pochodzenia). **Stan projektu** jest wyłącznie w [PROJECT_STATE.md](PROJECT_STATE.md); tutaj tylko to, czego potrzeba do następnego kroku. Pełna dawna treść HANDOFF (zgody historyczne, rekomendacje po każdym zadaniu, pułapki P01): [archiwum](archive/2026-12-11/HANDOFF-to-2026-12-11.md).

**Ostatnia aktualizacja:** 2026-12-11, Task 033 — Phase 06-F ([raport](phases/COMMON_SOURCE_MODEL.md)).

## Gdzie jesteśmy

- Ostatni opublikowany commit: `cb77846` (commit 30, checkpoint dokumentacyjny — zaakceptowany, D-238).
- Task 033 (wspólny model źródła, ADR 0065) zakończony lokalnie: kod, testy, generacja `src-g2` (130 PASS / 0 FAIL), review dwuosiowy, bramki (raport §9): pierwszy pełny `test-gates` przerwany przez środowisko (`NOT RUN`, L-251), ponowny (D-241) 142/0, kod 0; integralność dowodów PASS. **Bez commita i pusha** — czeka na końcową akceptację koordynatora; po akceptacji publikacja jako commit 31 wg [PUBLICATION](procedures/PUBLICATION.md) z `-CommitDelta 1`.
- Task 032 (06-E mikrofon) odroczony (D-238).

## Aktywne decyzje (obowiązujące teraz)

- Kolejność (D-238): 06-F wykonany lokalnie → preferowany następny 06-G (ręczny wybór okna) → 06-I → 06-H → Phase 07 etap 1 → 06-J → Phase 07 etap 2; 06-E wraca po dostępności mikrofonu i autoryzacji. Każdy krok wyłącznie na osobne polecenie.
- Model źródła (D-239, ADR 0065): wykrycie ≠ wybór ≠ zgoda ≠ sesja; domyślnie odmowa; każde przechwytywanie przez `SourceSlot` i backend rodzaju źródła (`WgcFeed::open` `pub(crate)`); monitor i gra — kontrakty bez backendu.
- Dokumentacja: ADR 0064 przyjęty w zakresie wdrożonym; bez kolejnej reorganizacji (D-238). Procedury przed ryzykownymi operacjami: [AGENTS.md §2a](../AGENTS.md#2a-obowiązkowy-odczyt-przed-operacją).
- Wymagania źródeł i skrótów: [REQUIREMENTS §W](REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11) — specyfikacja, **nie** autoryzacja przechwytywania.

## Odrzucone podejścia (nie powtarzać)

- ~~Trzy osobne ścieżki nagrywania (gra/okno/monitor)~~ → jeden silnik, wspólny slot i backend na rodzaj (ADR 0065).
- ~~Reguła statyczna skanująca tekst jednego crate'u jako jedyna ochrona trasy przechwytywania~~ → widoczność `pub(crate)` wymuszana przez kompilator.
- ~~Zamrażanie generacji przez `budget-ledger -Action Run` z listą binariów~~ → ledger dzieli argumenty po `,`/`;`; `freeze-measurement.ps1` wywoływać bezpośrednio i dopisać czas (`-Action Add`) — generacja `src-g1` stracona.
- ~~Uruchamianie Sonar jako zastępczego mikrofonu, włączanie wyłączonych urządzeń~~ (D-238).

## Blokery

- Brak blokera Task 033 (oczekuje na ocenę). 06-G wymaga: ADR dowodu tożsamości okna aplikacji bez nonce i osobnej zgody właściciela na odczyt listy jego okien.
- D-149 przed integracją wykrywania gier z nagrywaniem; L-234 przed dźwiękiem rzeczywistych aplikacji; mikrofon — dostępność urządzenia i autoryzacja.

## Następne kroki

1. Open. Ocena Task 033 przez koordynatora (raport [COMMON_SOURCE_MODEL](phases/COMMON_SOURCE_MODEL.md)); po akceptacji: Authorize → PreCommit → commit 31 → PrePush → push.
2. Open. Po osobnym poleceniu: 06-G — rekomendowany zakres w raporcie Task 033 §8; najpierw migawka i budżet ([EVIDENCE](procedures/EVIDENCE.md)).
3. Open. 06-E (Task 032) po dostępności mikrofonu i autoryzacji — propozycja niżej.

## Task 032 — propozycja (rekomendacja agenta, do decyzji koordynatora i właściciela)

Pierwsze rzeczywiste niezależne źródło audio: **jedno wskazane przez właściciela urządzenie wejściowe (mikrofon)** przez WASAPI capture w trybie współdzielonym, bez zmiany urządzenia domyślnego, głośności, formatu ani routingu; przechwytywanie wyłącznie urządzenia o zapisanym identyfikatorze punktu końcowego (bez powrotu do innego urządzenia ani dźwięku systemu); osobna ścieżka na wspólnej osi czasu; obserwacja zegara urządzenia (`IAudioClock` vs QPC, ppm); korekcja dryfu z Task 030 na rzeczywistym zegarze; utrata urządzenia jako trwała utrata z liczoną ciszą; nagrania wyłącznie lokalnie w `perf-results/`, nigdy w Git, usuwane po zadaniu, analiza tylko miarami obiektywnymi (poziom, ppm, znaczniki), bez odsłuchu i bez przetwarzania mowy. Pełny dawny opis: [archiwum HANDOFF](archive/2026-12-11/HANDOFF-to-2026-12-11.md#następne-rekomendowane-zadanie).

**Tekst wymaganej autoryzacji właściciela (propozycja):** „Autoryzuję w Task 032 przechwytywanie dźwięku wyłącznie z urządzenia wejściowego <nazwa urządzenia, identyfikator punktu końcowego> w trybie współdzielonym, w łącznym czasie nie dłuższym niż <N> s, przez pojedyncze przebiegi nie dłuższe niż 300 s, wyłącznie na potrzeby pomiaru zegara, synchronizacji, korekcji dryfu i obsługi utraty urządzenia. Nagrania pozostają lokalnie poza Git w perf-results i zostaną usunięte po zakończeniu zadania; nie wolno ich odsłuchiwać, transkrybować ani wysyłać. [Zezwalam / Nie zezwalam] na odtwarzanie sygnału testowego z własnego generatora przez głośniki w trakcie pomiaru. Nie autoryzuję zmiany urządzenia domyślnego, głośności, formatu ani routingu, przechwytywania innych urządzeń, dźwięku systemu, gier ani prywatnych aplikacji.” Rekomendowany łączny limit i urządzenie: raport checkpointu §10.

## Pułapki (aktualne)

- Rust wyłącznie po `. .\scripts\env.ps1`; narzędzia cargo w `tools/` (ignorowane).
- Pełne `test-gates` ≈ 1000–1500 s (L-241): uruchamiać z limitem przyznanym przez koordynatora; przerwanie przez środowisko = `NOT RUN`, bez automatycznego ponawiania (L-251, D-241).
- `docs/archive/` nie edytuje się; zmiana treści archiwum lub usunięcie wiersza indeksu daje DOC-10 FAIL.
