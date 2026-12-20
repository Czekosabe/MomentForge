# Task 048 — Instant Replay: sekcja interfejsu, model stanów i kontrakt skrótów (raport fazy)

Data: 2026-12-20. Polecenie koordynatora „Tasks 045–048”, D-302/D-303. Budżet `work` 8 000 s, `final` 6 000 s, księga `task048`. Decyzja: D-310. [ADR 0076](../adr/0076-instant-replay-ui-hotkey-contract.md) (PROPONOWANY).

**Co to jest, a czego to nie jest.** To **warstwa sterowania i prezentacji** Instant Replay oraz jej kontrakt, sprawdzona na **kontrolowanym backendzie testowym** (prawdziwy model `replay-buffer` + zegar sterowany ręcznie, bez kodera, bez dysku, bez przechwytywania). **Produkcyjny backend nie istnieje** (nie ma kodu zapisującego segmenty — ADR 0075 wymaga osobnego ADR dla multipleksera/procesu zewnętrznego). Dlatego w aplikacji sekcja jest widoczna, ale **jawnie „niedostępna w tej wersji”**: przyciski wyłączone z podpowiedzią przyczyny, skróty Instant Replay **nie są rejestrowane w systemie**. Nic tu nie udaje działającej funkcji (§8 polecenia).

## 1. Zakres wykonany

| Element | Gdzie | Stan |
|---|---|---|
| Model stanów, odmów, poleceń, ustawień i kontroler | `crates/library-app/src/replay_model.rs` | wykonane, testowane |
| Panel (okno „Instant Replay”) i jego identyfikatory a11y | `crates/library-app/src/replay_ui.rs` | wykonane, testowane na modelu UI (`egui`), nie w uruchomionej aplikacji |
| Backend testowy (prawdziwy `replay_buffer::Buffer`) i scenariusze | `crates/library-app/src/replay_synth.rs` (`#[cfg(test)]`) | wykonane; **nie trafia do produktu** |
| Akcje skrótów (przełączanie Instant Replay, zapis ostatnich X) | `crates/library-app/src/hotkeys.rs` | wykonane; rejestracja wyłączona stałą `INSTANT_REPLAY_RELEASED = false` |
| Integracja z aplikacją (przycisk nawigacji, `logic()`, dziennik) | `crates/library-app/src/app.rs`, `main.rs` | wykonane |
| PL/EN (LOC-1), klucze `rp.*` i `nav.replay*` | `crates/localization/locales/{pl,en}.lang` | wykonane |

## 2. Jeden kontrakt dla przycisku i skrótu

`ReplayController::command(polecenie, pochodzenie, czas)` jest **jedyną** ścieżką; przycisk i skrót dają tę samą odpowiedź na to samo polecenie w tym samym stanie (test `the_button_and_the_hotkey_give_the_same_answer_to_the_same_command`). Różnią się wyłącznie:

- **ochroną przed powtórzeniami** (tylko skrót): okno 500 ms osobno dla przełączania i dla zapisu; przycisk nigdy nie jest opóźniany;
- **widocznością odmowy**: odmowa po skrócie **otwiera okno** z przyczyną (skrót nigdy nie zawodzi po cichu); odmowa po przycisku pokazuje przyczynę obok sterowania.

Reguły (każda ma test; część mutantów w §5):

- Zapis ostatnich X: długość spoza zakresu 15 s…60 min → `InvalidLength`; dłuższa niż skonfigurowana historia → `ExceedsHistory`; stan `Disabled` → `NotEnabled`; `Stopping` → `Stopping`; `Error` → `Error`; `Preparing` → `Preparing`; brak materiału (`available_ms == 0`) → `NoHistory` — **backend nie jest wtedy pytany**, nie powstaje pusty klip i nie jest wybierane żadne źródło automatycznie.
- Przełączanie rozstrzygane ze stanu (z `Disabled` włącza, z włączonego wyłącza, w `Stopping` → `ignored-transition`).
- Zapis nie zatrzymuje przechwytywania; zapisy mogą się nakładać (limit 4 w backendzie testowym; powyżej `TooManySaves`); wyłączenie w trakcie zapisu: stan `Stopping`, zapis w toku zostaje dokończony, dopiero potem bufor znika (test `switching_off_while_saving_finishes_the_clip_first_and_leaves_no_buffer`, mutant M23).
- Klip krótszy niż zamówiony jest **jawnie oznaczony** (`shorter`) i tak pokazany w „ostatnim wyniku zapisu” (nie jako pełny — mutant M44).
- Przechwytywanie **nigdy nie jest zapisywane jako „włączone”**: po uruchomieniu aplikacji Instant Replay jest wyłączony (zgodnie z domyślnymi v1: auto-start OFF).

## 3. Stany i prezentacja

Dziewięć stanów: `Disabled`, `Preparing`, `Buffering`, `HistoryAvailable`, `SavingClip`, `SourceLost`, `StorageFull`, `Error`, `Stopping`. Każdy ma stały klucz tekstowy, ton (normalny/uwaga/problem) i znacznik „przechwytywanie aktywne”; cztery stany przechwytują. Sekcja pokazuje: stan, przyczynę niedostępności, przechwytywanie aktywne, źródło, dostępną historię, skonfigurowaną długość, zajętość bufora, źródła audio (każde z własną ścieżką i stanem), zapis w toku, wynik poprzedniego zapisu. Identyfikatory a11y: `mf.rp.*` (lista w teście kompletności kluczy). Dziennik `replay-state` zawiera przejścia (z/do/powód) **bez nazw źródeł i ścieżek** (test prywatności dziennika).

Długości: 15 s, 30 s, 1, 2, 3, 5, 10, 15, 20, 30, 60 min + własna. Lista jest **ograniczana rzeczywistymi możliwościami**: limit bufora w bajtach (`buffer_limit_bytes`: 2,5 MB/s obrazu + 24 kB/s na ścieżkę audio, +120 s zapasu), wolne miejsce na dysku (z rezerwą 2 GiB) i liczba ścieżek; długość zapisu jest przycinana do historii z komunikatem. Wartości stałych bajtowych są **założeniami z ADR 0074/0075**, nie nowym pomiarem.

## 4. Skróty

- Domyślne (zgodne z propozycją polecenia §2): przełączanie Instant Replay **Ctrl+Shift+F8** (było F11), ręczne nagrywanie Ctrl+Shift+F9 (bez zmian), zapis ostatnich X **Ctrl+Shift+F10** (bez zmian), mikrofon **Ctrl+Shift+F11** (było F8; akcja mikrofonu nie jest zaimplementowana, więc zamiana nie dotyka żadnego działającego skrótu). Istniejące powiązania użytkownika nie są nadpisywane (migracja niżej). Dostępność kombinacji w systemie nie jest gwarantowana (REQ-HKY-04) — L-323.
- Akcje Instant Replay dołączają do konfiguracji tylko przy `INSTANT_REPLAY_RELEASED = true` (`implemented_with`); inaczej nie ma ich w `wanted()` i nie są rejestrowane.
- Migracja plików ustawień sprzed Task 048: akcje bez wierszy dostają domyślne; domyślna kombinacja kolidująca z kombinacją użytkownika **ustępuje** (staje się „brak”), użytkownik nie traci niczego; jeden wiersz bez drugiego = plik uszkodzony; wiersz akcji niedostępnej = uszkodzony (`action-not-available`).
- Każdy skrót: osobne wyłączenie, zmiana kombinacji, wykrywanie konfliktów, główny przełącznik, trwałość — istniejący mechanizm (Task 035) bez zmian poza dodaniem akcji.

## 5. Dowody testowe

Polecenie: `cargo test -p library-app --bin mf-library -- replay hotkeys::` → **47 passed, 0 failed** (replay_model 4, replay_synth 17, replay_ui 7, hotkeys 19, w tym 4 nowe). Log: `perf-results/task048/test5.log`. `cargo clippy -p library-app --all-targets -- -D warnings`: bez ostrzeżeń (`perf-results/task048/clippy2.log.err`). `cargo fmt`: zastosowany.

**Testy mutacyjne (własny skrypt `perf-results/task048/mutants/run_mutants.py`, 28 mutantów z kontrolą):** kontrola przeszła; 26 mutantów wykrytych od razu, **2 przeżyły** (M01 brak sprawdzenia historii w kontrolerze, M11 dekodowanie pliku ustawień z zapisem dłuższym niż historia) — dodano **4 testy** (3 w `replay_model`, 1 w `replay_synth`), po czym M01 i M11 są wykryte (28/28). Pliki źródłowe po każdym przebiegu przywrócone z kopii (zweryfikowane `git status`). Mutanty dotyczą reguł kontraktu, nie jakości UI.

**Bramka próby 1 (FAIL, zachowany dowód `perf-results/task048/final-attempt1-FAIL/`):** `quality quick` Q-07 — test `language_ui::tests::every_key_used_by_the_application_exists_in_the_english_base` zgłosił literał `"app.rs"` z mojego testu w `replay_ui.rs` (`include_str!("app.rs")`) jako brakujący klucz tłumaczenia. Defekt testu (mój literał pasujący do prefiksu `app.`), nie produktu; naprawiony (`concat!`), pełne testy `library-app` + `localization` 146+5+20 passed; łańcuch bramek ponowiony (próba 2 z maksymalnie 2 dodatkowych wg D-302). Filtr `replay hotkeys::` użyty wcześniej nie obejmował tego testu — przed zamknięciem uruchamiać pełny crate.

Reguła „w bibliotece tylko ukończone klipy”: test `unfinished_files_carry_names_the_library_never_indexes` sprawdza na prawdziwych predykatach `library::paths::is_supported_name` i `library::watch::is_own_temporary`, że plik zapisu w toku (`*.part`, `.mf-tmp-`) **nie jest kandydatem**, a ukończony jest. **Odkrycie (L-324):** `init.mp4` bufora ma nazwę rozpoznawaną jako nośnik — katalog bufora produkcyjnego **musi leżeć poza każdym korzeniem biblioteki** (warunek dla przyszłego backendu).

## 6. Czego NIE zrobiono (NOT RUN / BLOCKED)

- **NOT RUN:** uruchomiona aplikacja z nową sekcją (zrzut, ręczny przepływ, UI Automation); regresje `measure-ui-*` dla nowej sekcji; rzeczywista rejestracja skrótów Instant Replay (wyłączona stałą — nie ma czego rejestrować); test zgodności z grami (REQ-HKY-08); rzeczywisty przepływ zapisu 5 minut na prawdziwym potoku; trzy ścieżki audio na prawdziwym potoku; CPU/GPU/RAM/VRAM/dysk **dla Task 048** (brak backendu do mierzenia; wyniki medialne: Task 047); test 8 h (obowiązkowy przed zamknięciem Phase 07 — plan i instrumentacja: Task 046/047, **nie uruchomiony**).
- **Niezaimplementowane świadomie:** produkcyjny backend (segment writer, wybór źródła, mikser audio), wybór źródeł audio w UI (brak prywatnych źródeł domyślnie), powiadomienie systemowe o zapisie, ustawienia auto-startu (domyślnie wyłączone, brak funkcji).
- Zmiana języka w trakcie pracy backendu testowego nie restartuje przechwytywania (test `a_language_change_or_a_redraw_never_restarts_capture`: licznik sesji bez zmian) — **w produkcie nie ma przechwytywania Instant Replay do restartowania**.

## 7. Warunki zdjęcia flagi `INSTANT_REPLAY_RELEASED` (propozycja, ADR 0076)

1. Produkcyjny backend z ADR (multiplekser/proces zewnętrzny, `unsafe`/FFI wg zasad) i bufor poza korzeniami biblioteki (L-324).
2. Rzeczywisty test 8 h zaliczony (kryteria z planu Task 046), odzyskiwanie po awarii na rzeczywistym potoku, brak miejsca na dysku.
3. Rzeczywiste źródła audio po osobnej autoryzacji; test granicy wielu ścieżek.
4. Sprawdzenie dostępności kombinacji w systemie (L-323) i decyzja, czy skróty globalne mają być domyślnie włączone (polecenie: **wyłączone**).
5. Zgodność MP4 w odtwarzaczach/edytorach z listy (WMP, mpv, DaVinci Resolve, Premiere, własny edytor) — dziś NOT RUN poza VLC (Task 047).

## 8. Budżet

Limity: `work` 8 000 s, `final` 6 000 s. Księga `perf-results/task048/budget/ledger.jsonl`. Zapisano jedną **zamkniętą przerwę** 2026-12-20 03:19:59…15:55:10 (≈ 12,6 h bez żądań do modelu: żądanie API zakończone pustą odpowiedzią, wznowione dopiero kolejnym „continue” użytkownika) — to **nie** jest czas pracy (D-303, `WaitAdd`). Końcowe zaksięgowanie — w końcowym raporcie zbiorczym.
