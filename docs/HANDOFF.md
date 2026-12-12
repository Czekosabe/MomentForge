# HANDOFF — wznowienie pracy w nowej sesji

Krótki punkt wznowienia (≈ 6 KB; wzór: decyzje aktywne, odrzucone podejścia, otwarte kroki z oznaczeniem pochodzenia). **Stan projektu** jest wyłącznie w [PROJECT_STATE.md](PROJECT_STATE.md); tutaj tylko to, czego potrzeba do następnego kroku. Pełna dawna treść HANDOFF (zgody historyczne, rekomendacje po każdym zadaniu, pułapki P01): [archiwum](archive/2026-12-11/HANDOFF-to-2026-12-11.md).

**Ostatnia aktualizacja:** 2026-12-12, kontynuacja Task 034 (D-245) — poprawka L-256 wprowadzona i zweryfikowana, równoważność `pick-g1` udokumentowana, bramki końcowe po zamknięciu dokumentacji (wyniki: raport dla koordynatora); bez commita i push.

## Gdzie jesteśmy

- Ostatni opublikowany commit: `115d042` (commit 31, Task 033 — zaakceptowany, D-242; ADR 0065 przyjęty w zakresie zweryfikowanym; regresja audio potwierdzona tylko częściowo przebiegiem deweloperskim).
- Task 034 (Phase 06-G: Window Picker i ręczne nagrywanie wybranego okna) — zakończony lokalnie ([raport](phases/WINDOW_PICKER.md)): `pick-g1` 202 PASS + A/V 23 PASS; zmiany niezacommitowane w drzewie roboczym. Wznowienie 2026-12-12 ([raport §12](phases/WINDOW_PICKER.md#12-wznowienie-2026-12-12--obowiązkowa-weryfikacja-przed-akceptacją)): L-252/L-253/L-255 rozliczone (testy ukierunkowane PASS, bez defektu przechwytywania nieautoryzowanego źródła); jedyny autoryzowany ponowny `test-gates` ukończony — **FAIL** (P0 → Q-11 na literale `unsafe {` w `crates/capture-win/tests/source_rule.rs:224`, L-256). Skrót drzewa podany w poleceniu wznowienia nie występuje w żadnym lokalnym dowodzie; równość stanu z końcem sesji 2026-12-11 potwierdza migawka `task034-end-gates-blocked` (`DiffLive` bez różnic). **Kontynuacja 2026-12-12** ([raport §13](phases/WINDOW_PICKER.md#13-kontynuacja-2026-12-12--poprawka-l-256-i-weryfikacja-końcowa), D-245): poprawka L-256 (tylko reprezentacja tekstu w teście) 6/6 PASS na drzewie; `pick-g1` ważne przez udokumentowaną równoważność (manifest FAIL wyłącznie na pliku testu — zachowany); L-252 skorygowane (wniosek warunkowy, nie gwarancja; do rozliczenia przed ogólnym użyciem); skrót z raportu 2026-12-11 nieodtwarzalny (L-257).
- Task 032 (06-E mikrofon) odroczony (D-238).

## Aktywne decyzje (obowiązujące teraz)

- Kolejność (D-238): 06-F wykonany lokalnie → preferowany następny 06-G (ręczny wybór okna) → 06-I → 06-H → Phase 07 etap 1 → 06-J → Phase 07 etap 2; 06-E wraca po dostępności mikrofonu i autoryzacji. Każdy krok wyłącznie na osobne polecenie.
- Picker (D-243, ADR 0066 — proponowane): okno użytkownika tylko przez `UserSelectedWindowPolicy` (jawny wybór, zakres, dowód; grant potwierdzony `ISSUED_USER_GRANT`); UI nie ma dostępu do backendu (reguła statyczna); testy wyłącznie w trybie `own:` na własnych procesach.
- Model źródła (D-239, ADR 0065): wykrycie ≠ wybór ≠ zgoda ≠ sesja; domyślnie odmowa; każde przechwytywanie przez `SourceSlot` i backend rodzaju źródła (`WgcFeed::open` `pub(crate)`); monitor i gra — kontrakty bez backendu.
- Dokumentacja: ADR 0064 przyjęty w zakresie wdrożonym; bez kolejnej reorganizacji (D-238). Procedury przed ryzykownymi operacjami: [AGENTS.md §2a](../AGENTS.md#2a-obowiązkowy-odczyt-przed-operacją).
- Wymagania źródeł i skrótów: [REQUIREMENTS §W](REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11) — specyfikacja, **nie** autoryzacja przechwytywania.

## Odrzucone podejścia (nie powtarzać)

- ~~Trzy osobne ścieżki nagrywania (gra/okno/monitor)~~ → jeden silnik, wspólny slot i backend na rodzaj (ADR 0065).
- ~~Reguła statyczna skanująca tekst jednego crate'u jako jedyna ochrona trasy przechwytywania~~ → widoczność `pub(crate)` wymuszana przez kompilator.
- ~~UI Automation od korzenia zwracanego przez `Get-MfUiRoot` dla `mf-library`~~ → ukryte okno winit ma puste drzewo; szukać okna `MomentForge*` procesu (`Get-MfAppRoot` w `measure-task034-picker.ps1`).
- ~~`$x = if (...) { $tablica } else { $null }` w PowerShell~~ → rozwija tablicę w kopię; przypisanie zwykłe.
- ~~Zamrażanie generacji przez `budget-ledger -Action Run` z listą binariów~~ → ledger dzieli argumenty po `,`/`;`; `freeze-measurement.ps1` wywoływać bezpośrednio i dopisać czas (`-Action Add`) — generacja `src-g1` stracona.
- ~~Uruchamianie Sonar jako zastępczego mikrofonu, włączanie wyłączonych urządzeń~~ (D-238).

## Blokery

- 06-G: testy wyłącznie w trybie ograniczonym do własnych procesów (wybór koordynatora, Task 034 §2); uruchamianie listy na prywatnych danych właściciela nieautoryzowane.
- D-149 przed integracją wykrywania gier z nagrywaniem; L-234 przed dźwiękiem rzeczywistych aplikacji; mikrofon — dostępność urządzenia i autoryzacja.

## Następne kroki

0. Done (2026-12-12, D-245). Task 034 L-256: poprawka wprowadzona, równoważność `pick-g1` (`perf-results/task034/pick-g1-equivalence-l256.json`), budżet `final` rozszerzony (+2500 s); bramki końcowe — wyniki w raporcie dla koordynatora i `perf-results/task034/gates/`.
1. Open (koordynator). Ocena Task 034 na podstawie bramek końcowych; po akceptacji publikacja commita 32 drzewa bez zmian (zapis akceptacji na początku następnego zadania — precedens D-238) wg [PUBLICATION.md](procedures/PUBLICATION.md) (`-CommitDelta 1` w bramkach — DOC-07 deklaruje 32). Start kolejnej sesji: `docs/phases/WINDOW_PICKER.md` §7–§10 i `perf-results/task034/`.
1a. Open (rekomendacja agenta). Kolejny etap: konfigurowalne skróty klawiszowe (REQ-HKY-01…08) — wyłącznie na osobne polecenie.
2. Open. 06-E (Task 032) po dostępności mikrofonu i autoryzacji — propozycja niżej.

## Task 032 — propozycja (rekomendacja agenta, do decyzji koordynatora i właściciela)

Pierwsze rzeczywiste niezależne źródło audio: **jedno wskazane przez właściciela urządzenie wejściowe (mikrofon)** przez WASAPI capture w trybie współdzielonym, bez zmiany urządzenia domyślnego, głośności, formatu ani routingu; przechwytywanie wyłącznie urządzenia o zapisanym identyfikatorze punktu końcowego (bez powrotu do innego urządzenia ani dźwięku systemu); osobna ścieżka na wspólnej osi czasu; obserwacja zegara urządzenia (`IAudioClock` vs QPC, ppm); korekcja dryfu z Task 030 na rzeczywistym zegarze; utrata urządzenia jako trwała utrata z liczoną ciszą; nagrania wyłącznie lokalnie w `perf-results/`, nigdy w Git, usuwane po zadaniu, analiza tylko miarami obiektywnymi (poziom, ppm, znaczniki), bez odsłuchu i bez przetwarzania mowy. Pełny dawny opis: [archiwum HANDOFF](archive/2026-12-11/HANDOFF-to-2026-12-11.md#następne-rekomendowane-zadanie).

**Tekst wymaganej autoryzacji właściciela (propozycja):** „Autoryzuję w Task 032 przechwytywanie dźwięku wyłącznie z urządzenia wejściowego <nazwa urządzenia, identyfikator punktu końcowego> w trybie współdzielonym, w łącznym czasie nie dłuższym niż <N> s, przez pojedyncze przebiegi nie dłuższe niż 300 s, wyłącznie na potrzeby pomiaru zegara, synchronizacji, korekcji dryfu i obsługi utraty urządzenia. Nagrania pozostają lokalnie poza Git w perf-results i zostaną usunięte po zakończeniu zadania; nie wolno ich odsłuchiwać, transkrybować ani wysyłać. [Zezwalam / Nie zezwalam] na odtwarzanie sygnału testowego z własnego generatora przez głośniki w trakcie pomiaru. Nie autoryzuję zmiany urządzenia domyślnego, głośności, formatu ani routingu, przechwytywania innych urządzeń, dźwięku systemu, gier ani prywatnych aplikacji.” Rekomendowany łączny limit i urządzenie: raport checkpointu §10.

## Pułapki (aktualne)

- Rust wyłącznie po `. .\scripts\env.ps1`; narzędzia cargo w `tools/` (ignorowane).
- Pełne `test-gates` ≈ 1000–1500 s (L-241): uruchamiać z limitem przyznanym przez koordynatora; przerwanie przez środowisko = `NOT RUN`, bez automatycznego ponawiania (L-251, D-241). Host Claude Code zatrzymuje polecenia w tle przy bezczynnej sesji — czekać aktywnie (blokujące wywołania na pierwszym planie), nie zmieniać drzewa w trakcie; ponowny przebieg pod nową etykietą rejestru (inaczej log przerwanego zostaje nadpisany). Przed zamrożeniem generacji: `quality.ps1 -Mode quick` na drzewie (L-256).
- `docs/archive/` nie edytuje się; zmiana treści archiwum lub usunięcie wiersza indeksu daje DOC-10 FAIL.
