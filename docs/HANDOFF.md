# HANDOFF — wznowienie pracy w nowej sesji

Krótki punkt wznowienia (≈ 6 KB; wzór: decyzje aktywne, odrzucone podejścia, otwarte kroki z oznaczeniem pochodzenia). **Stan projektu** jest wyłącznie w [PROJECT_STATE.md](PROJECT_STATE.md); tutaj tylko to, czego potrzeba do następnego kroku. Pełna dawna treść HANDOFF (zgody historyczne, rekomendacje po każdym zadaniu, pułapki P01): [archiwum](archive/2026-12-11/HANDOFF-to-2026-12-11.md).

**Ostatnia aktualizacja:** 2026-12-12, Task 035 — decyzja koordynatora (D-252: odstępstwo warunkowe dla `REG-34-I`, L-263 otwarte; D-250 przyjęta) i publikacja jako commit 33.

## Gdzie jesteśmy

- Ostatni opublikowany commit: commit 33 (`feat(hotkeys): add configurable global recording shortcuts`, Task 035, D-252; skrót — `git log`); poprzednio `8a0be12` (commit 32, Task 034, D-246; L-252 warunkiem ogólnego użytku ręcznego nagrywania dowolnych okien).
- Task 035 (Phase 06-I, ADR 0067 przyjęty w zakresie zweryfikowanym) — zaakceptowany i opublikowany z udokumentowanymi ograniczeniami (D-252; [raport §15](phases/GLOBAL_HOTKEYS.md#15-decyzja-koordynatora-i-publikacja-2026-12-12--l-263-l-260-lokalizacja-plan-06-h)); wcześniej ([raport §13](phases/GLOBAL_HOTKEYS.md#13-akceptacja-końcowa-2026-12-12--l-260-hky-g2-lokalizacja)): `hky-g2` 36 PASS / 0 FAIL / 0 BLOCKED / 0 NOT RUN, regresja Window Picker 198 PASS / 4 FAIL / 0 BLOCKED / 0 NOT RUN (+3 N/A raportowe; 4 × FAIL w `REG-34-I` — kontrolowana trasa 1080p60 bez `mf-library`, binaria identyczne z `hky-g1`, L-263); wymagania lokalizacji REQ-LANG-01…06 (D-250).
- Task 032 (06-E mikrofon) odroczony (D-238).

## Aktywne decyzje (obowiązujące teraz)

- Kolejność (D-238): 06-F wykonany lokalnie → preferowany następny 06-G (ręczny wybór okna) → 06-I → 06-H → Phase 07 etap 1 → 06-J → Phase 07 etap 2; 06-E wraca po dostępności mikrofonu i autoryzacji. Każdy krok wyłącznie na osobne polecenie.
- Skróty (D-247, D-249, ADR 0067 — przyjęty w zakresie zweryfikowanym): produkt wysyła `WM_HOTKEY` wyłącznie do własnego wątku rejestratora (`HotkeyService::post_hotkey`); testy innego procesu tylko przez narzędzie `mf-hotkey-post` (cel: `mf-library.exe` z katalogu narzędzia, uruchomiony przez ten sam proces sterujący testem), nigdy przez tryb w produkcie; rejestracja wyłącznie `RegisterHotKey` na wątku `mf-hotkeys`, nowy id dla każdego przypisania, najpierw rejestracja nowej kombinacji; domyślnie wyłączone; skrót = ta sama akcja co przycisk (`Recorder::command`), nigdy własna ścieżka startu; testy rejestracji tylko F13–F24 we własnych procesach, nigdy Ctrl+Shift+F9.
- Picker (D-243, ADR 0066 — proponowane): okno użytkownika tylko przez `UserSelectedWindowPolicy` (jawny wybór, zakres, dowód; grant potwierdzony `ISSUED_USER_GRANT`); UI nie ma dostępu do backendu (reguła statyczna); testy wyłącznie w trybie `own:` na własnych procesach.
- Model źródła (D-239, ADR 0065): wykrycie ≠ wybór ≠ zgoda ≠ sesja; domyślnie odmowa; każde przechwytywanie przez `SourceSlot` i backend rodzaju źródła (`WgcFeed::open` `pub(crate)`); monitor i gra — kontrakty bez backendu.
- Dokumentacja: ADR 0064 przyjęty w zakresie wdrożonym; bez kolejnej reorganizacji (D-238). Procedury przed ryzykownymi operacjami: [AGENTS.md §2a](../AGENTS.md#2a-obowiązkowy-odczyt-przed-operacją).
- Odstępstwo `REG-34-I` (D-252): wyłącznie dla publikacji etapu rozwojowego Task 035, nie dla jakości produktu; wyniki i limit 0,5 % bez zmian; nie deklarować stabilności 1080p60 do diagnostyki (ROADMAP pkt 5a).
- Lokalizacja (D-250, przyjęta przez koordynatora — D-252): REQ-LANG-01…06 — język wg języka interfejsu Windows (polski → polski, reszta → angielski), ręczny wybór, angielski bazowy; biblioteka i format niezatwierdzone; LOC-1 przed Phase 07 etap 1, LOC-2 w Phase 09; bez implementacji do osobnego polecenia.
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

0. Done (2026-12-12). Task 035 — akceptacja końcowa (D-249, D-250), decyzja koordynatora w sprawie L-263 (D-252), bramki końcowe i publikacja commita 33 (wyniki: raport dla koordynatora, `perf-results/task035/gates-publish/`).
1. **Open (koordynator) — zacznij tutaj.** Polecenie kolejnego etapu. Rekomendacja: 06-H w wariancie bez przechwytywania prywatnego pulpitu ([raport §15](phases/GLOBAL_HOTKEYS.md#15-decyzja-koordynatora-i-publikacja-2026-12-12--l-263-l-260-lokalizacja-plan-06-h)) — najpierw ADR tożsamości monitora (D-013), testy symulowane, rzeczywista weryfikacja `NOT RUN` do autoryzacji/środowiska izolowanego. Przed startem: zapisz akceptację publikacji na początku zadania (bez edycji opublikowanego drzewa po Strict).
1a. Open. Pełny plan 06-H i wymagane autoryzacje: [§14](phases/GLOBAL_HOTKEYS.md#14-phase-06-h--zakres-i-plan-bezpiecznej-weryfikacji-propozycja-wyłącznie-na-osobne-polecenie); wyłącznie na osobne polecenie.
1b. Open. Przed Phase 07 etap 1: diagnostyka stabilności nagrywania L-205/L-250/L-261/L-263 ([ROADMAP pkt 5a](ROADMAP.md#kolejność-realizacji-d-238); bez założenia wspólnej przyczyny, wymagany margines względem progów) i LOC-1 (fundament lokalizacji, rozliczenie L-262) — każde na osobne polecenie.
2. Open. 06-E (Task 032) po dostępności mikrofonu i autoryzacji — propozycja niżej.

## Task 032 — propozycja (rekomendacja agenta, do decyzji koordynatora i właściciela)

Pierwsze rzeczywiste niezależne źródło audio: **jedno wskazane przez właściciela urządzenie wejściowe (mikrofon)** przez WASAPI capture w trybie współdzielonym, bez zmiany urządzenia domyślnego, głośności, formatu ani routingu; przechwytywanie wyłącznie urządzenia o zapisanym identyfikatorze punktu końcowego (bez powrotu do innego urządzenia ani dźwięku systemu); osobna ścieżka na wspólnej osi czasu; obserwacja zegara urządzenia (`IAudioClock` vs QPC, ppm); korekcja dryfu z Task 030 na rzeczywistym zegarze; utrata urządzenia jako trwała utrata z liczoną ciszą; nagrania wyłącznie lokalnie w `perf-results/`, nigdy w Git, usuwane po zadaniu, analiza tylko miarami obiektywnymi (poziom, ppm, znaczniki), bez odsłuchu i bez przetwarzania mowy. Pełny dawny opis: [archiwum HANDOFF](archive/2026-12-11/HANDOFF-to-2026-12-11.md#następne-rekomendowane-zadanie).

**Tekst wymaganej autoryzacji właściciela (propozycja):** „Autoryzuję w Task 032 przechwytywanie dźwięku wyłącznie z urządzenia wejściowego <nazwa urządzenia, identyfikator punktu końcowego> w trybie współdzielonym, w łącznym czasie nie dłuższym niż <N> s, przez pojedyncze przebiegi nie dłuższe niż 300 s, wyłącznie na potrzeby pomiaru zegara, synchronizacji, korekcji dryfu i obsługi utraty urządzenia. Nagrania pozostają lokalnie poza Git w perf-results i zostaną usunięte po zakończeniu zadania; nie wolno ich odsłuchiwać, transkrybować ani wysyłać. [Zezwalam / Nie zezwalam] na odtwarzanie sygnału testowego z własnego generatora przez głośniki w trakcie pomiaru. Nie autoryzuję zmiany urządzenia domyślnego, głośności, formatu ani routingu, przechwytywania innych urządzeń, dźwięku systemu, gier ani prywatnych aplikacji.” Rekomendowany łączny limit i urządzenie: raport checkpointu §10.

## Pułapki (aktualne)

- Rust wyłącznie po `. .\scripts\env.ps1`; narzędzia cargo w `tools/` (ignorowane).
- Pełne `test-gates` ≈ 1000–1500 s (L-241): uruchamiać z limitem przyznanym przez koordynatora; przerwanie przez środowisko = `NOT RUN`, bez automatycznego ponawiania (L-251, D-241). Host Claude Code zatrzymuje polecenia w tle przy bezczynnej sesji — czekać aktywnie (blokujące wywołania na pierwszym planie), nie zmieniać drzewa w trakcie; ponowny przebieg pod nową etykietą rejestru (inaczej log przerwanego zostaje nadpisany). Przed zamrożeniem generacji: `quality.ps1 -Mode quick` na drzewie (L-256).
- Narzędzie `mf-hotkey-post` odmawia celu uruchomionego przez inny proces niż ten, który uruchamia narzędzie (reguła rodzica): sterownik testu musi sam uruchamiać `mf-library` (`Start-Process`/`Process.Start`) i narzędzie (`&`).
- `docs/archive/` nie edytuje się; zmiana treści archiwum lub usunięcie wiersza indeksu daje DOC-10 FAIL.
