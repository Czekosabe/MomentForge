# Task 023 — Smart Collections, Clip Organization & Advanced Library

> Raport fazy. Status zadania: **wykonany lokalnie; opublikowany jako commit 20 `4fcca4e` po zaliczeniu bramek (D-109, ADR 0052)**. Kryteria w §3 zarejestrowano przed przebiegami pomiarowymi i oficjalnymi; nie zmieniano progów (zmiana metody jednego pomiaru: D-138, jawnie).
> Zasady: `CLAUDE.md`, `AGENTS.md`; poprzednik: [SMART_EVALUATION_SAFE_PLAYBACK.md](SMART_EVALUATION_SAFE_PLAYBACK.md) (Task 022). Nie rozpoczęto nagrywania, Game Discovery, Instant Replay, instalatora ani przebudowy backendów multimedialnych.

## 1. Stan początkowy

* Gałąź `main`, HEAD = `origin/main` = `a3d701c`, drzewo czyste, migawka `chk-task023-start-20261207` zweryfikowana.
* Budżet Task 023: **jedna wspólna pula 7 200 s** (`perf-results/task023/budget/`), w tym publikacja; rejestr `scripts/budget-ledger.ps1 -Dir perf-results/task023/budget`.
* Prywatna produkcyjna baza właściciela nie jest otwierana ani migrowana; wszystkie testy i scenariusze używają odizolowanych baz i syntetycznych kopii materiałów korpusu.

## 2. Model danych i decyzje (skrót; pełny zapis: ADR 0055, D-131…)

* **Jedna baza SQLite, jeden indeks** (bez drugiej bazy). Dane organizacji to **dane użytkownika kluczowane tożsamością klipu** (`user_data.identity`: `fp2-`/`fp1-`/`weak-`/`wip-`/`legacy-`), bez kluczy obcych do `clips`: przeżywają zmianę nazwy, przeniesienie, ponowne dodanie folderu, ponowny skan, niedostępność i restart. Nic nie trafia do plików wideo ani do plików pomocniczych w folderach źródłowych. Podobna nazwa **nie** przypisuje niczego automatycznie. Usunięcie folderu z biblioteki nie usuwa tagów, notatek ani członkostwa w kolekcjach.
* **Schemat v5** (migracja z kopią zapasową, transakcyjna, odmowa nowszej bazy): `tags`, `clip_tags`, `collections`, `collection_clips`. Notatki używają istniejącego `user_data.note`. Przy awansie tożsamości placeholder → odcisk tabele organizacji są przekluczane razem z danymi użytkownika.
* **Kolekcja inteligentna = zapisany widok + typowana reguła** (`library::rules`): bez surowego SQL, bez własnego języka dla użytkownika; format zapisu v2 (stare kompilacje odmawiają zamiast ignorować regułę). Semantyka dwuwartościowa: wartość nieznana nie spełnia porównania; „NIE" jest dopełnieniem; `Present` pyta o obecność jawnie; pusta grupa `All` = prawda, `Any` = fałsz; daty względne („ostatnie N dni") są kompilowane przy każdym zapytaniu w czasie lokalnym (przesunięcie UTC z systemu), nie zamrażane; MB ≠ MiB (UI mówi MiB = 1 048 576 B); porządek stabilny (klucz + id). Odwołanie do usuniętego tagu/kolekcji daje **pustą listę z komunikatem**, nigdy szerszy wynik.
* **Grupowanie** (gra / miesiąc czasu lokalnego / folder źródłowy z indeksu) jako ciągłe serie jednego porządku; licznik nagłówków sumuje się do liczby klipów; klip jest w jednej grupie (`clips.folder_id`, L-160). Grupowanie po tagu odroczone do backlogu (klip z wieloma tagami = wiele grup).
* **Operacje zbiorcze** działają dokładnie na zaznaczonych klipach (limit 5 000); zaznaczenie jest czyszczone, gdy zmienia się definicja listy. Zbiorcze usuwanie fizycznych nagrań **nie** istnieje.

## 3. Kryteria (zarejestrowane przed przebiegami pomiarowymi i oficjalnymi)

Statusy wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A. Kryteriów nie zmieniam po obejrzeniu wyników. Brak testu ≠ PASS; test modelu (bez okna) nie zastępuje kroku wymagającego rzeczywistego okna.

| Id | Kryterium | Dowód |
|---|---|---|
| **ORG-MIG-01** | Rzeczywista baza v4 (wytworzona przez poprzedni zestaw migracji) migruje do v5 bez utraty wierszy, z kopią zapasową; baza nowsza niż wspierana jest odrzucona bez zmiany; przerwana migracja nie zmienia niczego, a następne otwarcie ją kończy. Dotyczy wyłącznie baz odizolowanych | `cargo test -p library --test organize` (3 testy migracji), `--test views`, `--test storage` |
| **ORG-ID-01** | Tag, notatka i członkostwo w kolekcji podążają za tożsamością: po zmianie nazwy i przeniesieniu pliku, po usunięciu i ponownym dodaniu folderu, po ponownym skanie, dla klipu niedostępnego i po restarcie; awans placeholder → odcisk przenosi dane; podobna nazwa niczego nie przypisuje | test `organisation_follows_the_identity…` + test awansu tożsamości |
| **ORG-SAFE-01** | Operacje organizacji nie zmieniają żadnego pliku multimedialnego (SHA-256 przed/po), nie tworzą plików w folderach źródłowych, nie zmieniają nazw; usunięcie tagu/kolekcji/kolekcji inteligentnej usuwa wyłącznie ich wpisy | test + scenariusz okna (skróty plików przed/po) |
| **ORG-RESTART-01** | Po zamknięciu i ponownym uruchomieniu okna: tagi, kolekcje, notatki, kolekcje inteligentne, grupowanie i ostatni widok są takie same | scenariusz rzeczywistego okna |
| **TAG-01** | Nazwa tagu: przycinanie, limit długości, Unicode (wielkość liter ignorowana przez `mf_fold` = `to_lowercase`; **bez** normalizacji NFC/NFD — dwa różne zapisy tego samego znaku są różnymi tagami, ograniczenie jawnie opisane), brak duplikatów po złożeniu liter; zmiana nazwy i usunięcie zgodne z regułami (reguła używa identyfikatora, nie nazwy; usunięcie nie rozszerza wyniku) | testy `library` |
| **TAG-BATCH-01** | Operacja zbiorcza dodaje/zdejmuje tag dokładnie na podanych klipach, w jednej transakcji, idempotentnie (powtórzenie nie zmienia licznika), liczby w komunikacie = rzeczywiście zmienione wiersze; > 5 000 odrzucone | testy `library` + okno |
| **NOTE-01** | Notatka: zwykły tekst, limit 4 000 znaków, zapis z opóźnieniem (debounce 900 ms) i przy utracie fokusu/zmianie zaznaczenia/zamknięciu; pusta notatka = brak; wyszukiwanie w notatkach tylko na jawne żądanie (zakres wyszukiwania widoczny w UI); notatka starego klipu nigdy nie trafia do nowego (test modelu) | testy `library`, test `org_ui`, okno |
| **COL-MANUAL-01** | Kolekcja ręczna przechowuje tylko członkostwo; usunięcie kolekcji nie usuwa plików, tagów, notatek ani edycji; brakujący klip nie psuje kolekcji; komunikaty jednoznaczne („usuń z kolekcji" ≠ „usuń plik") | testy + okno |
| **COL-SMART-01** | Kolekcja inteligentna = widok + reguła: tworzenie, edycja, zmiana nazwy, usunięcie bez dotykania nagrań; aktualizuje się z indeksu bez skanowania dysku; przykładowe widoki (wszystkie, ulubione, ostatnio dodane, ostatnie 7 dni, duże, nieukończone edycje, limit rozmiaru z konfigurowalną wartością) istnieją i mają opisane, uczciwe znaczenie (brak „gotowe dla platformy" z samego rozmiaru, brak fałszywego stanu „edytowany") | testy + okno |
| **FILTER-LOGIC-01** | AND/OR/NOT i zagnieżdżenie dają oczekiwane zbiory na zestawie kontrolnym z niezależnie policzonymi odpowiedziami; pusta grupa All/Any; limity (głębokość 4, 32 warunki, 4 096 B, 200 znaków, 32 identyfikatory) odrzucane czytelnym błędem; edytor odtwarza regułę 1:1 (round-trip) i nie spłaszcza reguły głębszej niż pokazuje | testy `library` + `rule_editor` |
| **FILTER-NEG-01** | Wartości brakujące (NULL), zero vs brak, „NIE" wobec brakujących, reguła nieczytelna/stara/odwołująca się do usuniętego elementu → lista pusta z komunikatem, **nigdy** szerszy wynik; brak surowego SQL w ścieżce użytkownika (parametry wiązane) | testy `library` |
| **GROUP-01** | Grupy gra/miesiąc/folder: nagłówki sumują się do liczby klipów, każdy klip raz (także przy nakładających się folderach), serie ciągłe, zwijanie pomija wiersze bez gubienia indeksów, układ zgodny z wirtualizacją (wyszukiwanie binarne grup), pusta wartość → „Bez gry"/„Bez daty" | testy `library` + `org_ui` + okno |
| **ORG-WATCH-01** | Nowy klip dodany przez obserwatora trafia do widoków i kolekcji inteligentnych bez ręcznego skanu; organizacja istniejących klipów nie jest zmieniana przez skan/obserwator; edycja użytkownika i skan nie niszczą się nawzajem (osobne wiersze, pisarz jedyny) | scenariusz okna z obserwatorem |
| **ORG-SCALE-01** | 1 000 i 50 000 rekordów syntetycznych z danymi organizacji: dla każdego wariantu (tag; kolekcja ręczna; reguły AND/OR/NOT; tagi All/None; wyszukiwanie w notatkach; tekst z foldingiem; nieukończone edycje; grupowanie gra/miesiąc/folder z licznikami) p95 z 20 powtórzeń „liczba + pierwsza strona 100 wierszy" (dla grupowania: + liczniki grup) ≤ **150 ms** (1 000) i ≤ **400 ms** (50 000) — progi LIB-VIEW-05 bez zmian; listy tagów/kolekcji i tagi 100 klipów na stronie w tych samych progach; liczby wyników równe niezależnemu zliczeniu z generatora; operacja zbiorcza na 5 000 klipów ≤ 5 s i jedna transakcja; `EXPLAIN QUERY PLAN`: filtry po tagu/kolekcji używają indeksów (`SEARCH`, nie `SCAN` tabel organizacji) | `cargo test -p library --test org_scale` (profil debug, jak LIB-VIEW-05) |
| **ORG-RES-01** | Wielokrotne przełączanie widoków/kolekcji/grupowania w oknie (≥ 200 przełączeń, 1 000 rekordów syntetycznych): uchwyty i pamięć prywatna na końcu ≤ początek + 10 % uchwytów / + 64 MiB po stabilizacji, brak otwarcia dekodera, brak rosnących pamięci podręcznych (strony ≤ 24, tekstury w limicie); wyniki nieaktualne nie nadpisują nowszych (licznik `stale_responses` ≥ 0 i lista zgodna z ostatnim pytaniem) | scenariusz okna (pomiar na zamrożonych plikach binarnych) |
| **ORG-UI-01** | Rzeczywiste okno (zamrożone pliki, dane syntetyczne, UI Automation własnego okna), 1000×640 i 1360×820 (+ jedna skala DPI): (1) start z sekcjami Biblioteka / Foldery źródłowe / Zapisane widoki i inteligentne kolekcje / Kolekcje ręczne / Tagi; (2) utworzenie tagu; (3) zaznaczenie klipów i zbiorcze dodanie tagu; (4) filtr po tagu; (5) notatka zapisana i widoczna po przełączeniu; (6) kolekcja ręczna z zaznaczonych; (7) widok „Ulubione"/„W limicie rozmiaru" z konfigurowalną wartością; (8) grupowanie i zwijanie; (9) usunięcie tagu z potwierdzeniem i komunikatem; (10) restart i ten sam stan; (11) wszystkie pliki bez zmian. Kroki, których drzewo dostępności nie udostępnia (listy rozwijane), mają status NOT RUN z powodem i są pokryte testami modelu — nie PASS | `scripts/measure-task023-org-ui.ps1` + przegląd zrzutów własnego okna |
| **ORG-REG-01** | Brak regresji: pełne testy `library`/`library-app`/pozostałych skrzynek, LIB-VIEW-05, bramki jakości, test migracji z poprzedniej wersji, odtwarzanie/edytor/eksport nietknięte (bramki Strict) | `quality.ps1 -Mode full -Strict`, `test-gates.ps1` |

Wspólne warunki: ≥ 25 GiB wolnego miejsca, strażnik zasobów, limit 20 min na scenariusz, brak zamykania aplikacji i gier właściciela, brak zapisów poza katalogiem projektu.

## 4. Punkt 1 raportu — stan Git i publikacji

* Start: `main` = `origin/main` = `a3d701c` (commit 19), migawka `chk-task023-start-20261207`. Zakres: 16 plików zmienionych i 9 nowych w `crates/`, `scripts/`, `docs/` (lista w `git status` przed commitem; w commit nie trafiają `perf-results/`, `target/` ani dane prywatne).
* Publikacja (wykonana: `4fcca4e`): jeden commit 20 `feat(library): add smart collections, tags and advanced clip organization` po zaliczeniu bramek (§14), autor Czekosabe (adres noreply), bez trailerów, bez GitHub Actions, bez przepisywania historii. Stan po publikacji: sekcja „Stan publikacji” w [PROJECT_STATE](../PROJECT_STATE.md).

## 5. Punkt 2 — model danych i migracja

Opis modelu: §2 i [ADR 0055](../adr/0055-clip-organization-and-smart-collections.md). Schemat v5 (`SCHEMA_V5`, pięć wpisów `MIGRATIONS`): kopia zapasowa `VACUUM INTO` przed migracją, osobna transakcja `IMMEDIATE` z `user_version` w środku, odmowa bazy nowszej, przerwana migracja nie zmienia niczego (testy `a_real_version_4_database_migrates_to_5_without_losing_anything`, `a_database_from_a_newer_build_is_refused_untouched`, `an_interrupted_version_5_migration_changes_nothing_and_the_next_open_completes_it`; baza v4 wytwarzana poprzednim zestawem migracji w katalogu tymczasowym — **prywatna baza właściciela nie była otwierana**). **ORG-MIG-01: PASS** (testy modelu, bazy odizolowane).

## 6. Punkt 3 — tagi i notatki

Tag: nazwa przycinana, ≤ limit znaków, Unicode, unikalność po złożeniu liter (`to_lowercase`, bez NFC — L-162); zmiana nazwy i usunięcie spójne z regułami (reguła trzyma identyfikator, więc usunięcie tagu zawęża, nigdy nie poszerza). Notatka: zwykły tekst ≤ 4 000 znaków, zapis z opóźnieniem 900 ms i przy zmianie zaznaczenia/zamknięciu, znaki sterujące (np. z wklejenia) są usuwane przed zapisem; wyszukiwanie w notatkach tylko po zaznaczeniu pola „szukaj w notatkach”. **TAG-01, TAG-BATCH-01, NOTE-01: PASS** (`cargo test -p library --test organize`, 19 testów; w oknie: ORG-UI-01.2–.6, .10 na trzech konfiguracjach).

## 7. Punkt 4 — kolekcje ręczne

Członkostwo po tożsamości; usunięcie kolekcji usuwa tylko jej wpisy; komunikaty „Usunięto z kolekcji … (pliki nietknięte)”. **COL-MANUAL-01: PASS** (testy + ORG-UI-01.7: kolekcja z 9 zaznaczonych klipów, „usuń z kolekcji” dla jednego → 8, potwierdzone zapytaniem do bazy).

## 8. Punkt 5 — inteligentne kolekcje

Zapisany widok (format v2) + typowana reguła; przykładowe widoki: Wszystkie, Ulubione, Ostatnio dodane, Ostatnie 7 dni, Duże pliki (próg konfigurowalny), Nieukończone edycje (klipy z zapisaną nieukończoną edycją; nie udaje stanu „edytowany”), W limicie rozmiaru (limit konfigurowalny; opis mówi, że sam rozmiar nie oznacza przydatności dla platformy). Edytor reguł bez SQL i bez JSON (szkic ↔ reguła 1:1, głębokość i liczba warunków z limitami). **COL-SMART-01: PASS w zakresie testów modelu i widoków w oknie** (presety i limit rozmiaru w ORG-UI-01.8/.8b — liczby z plików na dysku); **tworzenie/edycja reguły w prawdziwym oknie: NOT RUN** (listy rozwijane niedostępne dla UI Automation, L-165) — pokrycie testami `rule_editor` i `library`.

## 9. Punkt 6 — zaawansowane filtrowanie

AND/OR/NOT i zagnieżdżenie na zestawie kontrolnym z niezależnie policzonymi odpowiedziami; wartości brakujące, zero vs brak, „NIE” wobec brakujących; reguła nieczytelna, stara lub z usuniętym odwołaniem = pusta lista z komunikatem. Poprawki z przeglądu niezależnego: nieczytelna reguła zapisana w „ostatnim widoku” pozostaje nieczytelna po restarcie (wcześniej mogła stać się „bez reguły” = wszystkie klipy); reguła z tagami nie jest wykonywana, zanim przyjdą listy tagów/kolekcji (wcześniej `NOT tag` mógł chwilę pokazać za dużo). **FILTER-LOGIC-01, FILTER-NEG-01: PASS** (testy `library`).

## 10. Punkt 7 — grupowanie i operacje zbiorcze

Grupowanie: brak / gra / miesiąc (czas lokalny) / folder — widoczne przyciski „Grupuj:” (lista rozwijana była niedostępna dla UI Automation i została zastąpiona, D-133); nagłówki z licznikami, zwijanie, układ zgodny z wirtualizacją. Operacje zbiorcze: tag, kolekcja, ulubione, gra — na dokładnie zaznaczonych klipach (≤ 5 000, jedna transakcja, liczby = zmienione wiersze, w tym dla ulubionych po poprawce z przeglądu); zaznaczenie nie obejmuje klipów z innej listy ani ze zwiniętych grup, a kotwica zakresu przestaje obowiązywać po przesunięciu listy. **GROUP-01: PASS** (testy + ORG-UI-01.9: „Grupa A (5)” i „Grupa B (4)”, suma 9, zwinięcie nagłówka; na 1000×640 oba nagłówki liczone po zwinięciu pierwszej grupy). Zbiorczego usuwania fizycznych nagrań nie dodano.

## 11. Punkt 8 — zmiany interfejsu

Pasek boczny: Biblioteka / Foldery źródłowe / Zapisane widoki i inteligentne kolekcje / Kolekcje ręczne / Tagi; panel szczegółów „Tagi i notatka”; pasek akcji zbiorczych nad listą (przy zaznaczeniu wielu klipów panel szczegółów pokazuje tylko wskazówkę, żeby dwa zestawy przycisków o różnych celach nie myliły); „Grupuj:”; „szukaj w notatkach”; ulubione na karcie rysowane jako gwiazda (font systemowy nie ma glifu ★); polskie liczebniki w komunikatach („1 klip”, „2 klipy”, „5 klipów”); motyw i czcionki istniejące. Okna sprawdzone w rzeczywistości: 1360×820, 1000×640 i 1360×820 ze skalą 1,5 (zrzuty w `perf-results/task023/ui-run-offg3*/shots`, lokalnie).

## 12. Punkt 9 — watcher i istniejące widoki

Zapisy organizacji idą przez jedyny wątek pisarza (`Cmd::Org`), odpowiedzi pomocnicze nie podlegają odrzucaniu wg generacji, a wynik nieaktualny nie nadpisuje nowszego (ORG-RES-01b). **ORG-WATCH-01: PASS** (okno, 3 konfiguracje): nowy klip skopiowany do folderu źródłowego trafił na listę bez ręcznego skanu (9 → 10), widok „W limicie rozmiaru” urósł, przypisania istniejących klipów bez zmian (9 → 9), nowy klip bez tagu. Zapisane widoki sprzed Task 023 dekodują się bez zmian; widok w formacie v2 powstaje tylko, gdy użyto nowych pól (test `saved_views_keep_their_old_settings_and_a_smart_view_adds_to_them`). Znane ograniczenie: starszy szybki filtr daty zapisuje datę bezwzględną (L-159).

## 13. Punkt 10 — bezpieczeństwo danych

Żadnych zapisów w plikach wideo i w folderach źródłowych; brak plików pomocniczych; surowy SQL niemożliwy (kolumny z zamkniętych enumeracji, wartości wiązane; test z napisem `'; DROP TABLE clips; --`). **ORG-SAFE-01: PASS** — SHA-256, rozmiary i nazwy wszystkich 9 syntetycznych klipów identyczne przed i po całym scenariuszu (3 konfiguracje); jedyny plik dodany w folderze źródłowym to klip skopiowany świadomie w kroku ORG-WATCH-01. **ORG-ID-01: PASS** (testy: zmiana nazwy/przeniesienie, usunięcie i ponowne dodanie folderu, niedostępność, awans tożsamości z placeholdera). **ORG-RESTART-01: PASS** (okno, 3 konfiguracje: tagi/przypisania/kolekcje/członkostwa/notatki przed = po restarcie, tag i kolekcja widoczne). Notatki, tagi i ścieżki nie są wysyłane nigdzie; zadanie nie otwierało prywatnej bazy ani nie skanowało prywatnych folderów.

## 14. Punkt 11 — pomiary 1 000 i 50 000 rekordów (ORG-SCALE-01)

Oficjalny przebieg w trybie release (`cargo test -p library --release --test org_scale -- --nocapture --test-threads 1`, wynik w `perf-results/task023/official/org-scale-release.jsonl`, lokalnie): każdy wariant — p95 z 20 powtórzeń „liczba + pierwsza strona 100 wierszy”; liczby wyników równe niezależnemu zliczeniu z generatora (asercje w teście).

| Rekordy | Najgorszy wariant | Najgorszy p95 | Próg (bez zmian, LIB-VIEW-05) | Status |
|---|---|---|---|---|
| 1 000 | grupowanie po miesiącu | **3,06 ms** | 150 ms | **PASS** |
| 50 000 | grupowanie po miesiącu | **81,02 ms** | 400 ms | **PASS** |

Pozostałe warianty przy 50 000: tag 21,88 ms; kolekcja ręczna 14,34 ms; reguła ulubione+rozmiar 21,06 ms; (tag 1 LUB 2) I NIE ulubione 37,79 ms; tagi „wszystkie z” 19,32 ms; „bez żadnego tagu” 18,81 ms; tekst ze złożeniem liter 7,66 ms; nieukończone edycje 16,20 ms; wyszukiwanie w notatkach 28,98 ms; grupowanie po grze 38,18 ms i po folderze 40,29 ms; listy boczne + tagi 100 klipów + notatka 40,13 ms; operacja zbiorcza na 5 000 klipów **46,9 ms** (jedna transakcja, próg 5 s). Plan zapytań: `SCAN c USING COVERING INDEX clips_identity | SEARCH t EXISTS USING PRIMARY KEY (identity=? AND tag_id=?)` (tabela organizacji jest przeszukiwana po kluczu, nie skanowana; „SCAN c” to przejście po indeksie pokrywającym klipów). Regresja LIB-VIEW-05 (`views_scale` w release): **PASS** (progi wewnątrz testu bez zmian). **ORG-SCALE-01: PASS.** Ograniczenie: liczba grup nie jest limitowana (L-163).

## 15. Punkt 12 — wyniki rzeczywistego przepływu UI

Zamrożone binaria **ostatecznej generacji `task023-final-g5`** (ten sam przebieg wykonano wcześniej na g3/g4 z identycznym wynikiem; `mf-library.exe` SHA-256 `a3c04338…`); g5 powstała po przebudowie wywołanej zmianą samego komentarza w `winshell.rs` (kontrola prywatności P11, §17); okno własnego procesu, drzewo UI Automation, dane syntetyczne z korpusu, izolowana baza. Weryfikacja każdego kroku **niezależnym, tylko do odczytu zapytaniem SQL** i skrótami plików.

| Id | 1360×820 | 1000×640 | 1360×820 ×1,5 |
|---|---|---|---|
| ORG-UI-01.1 start i sekcje | PASS | PASS | PASS |
| .2 utworzenie tagu / .3 tag jednego klipu | PASS | PASS | PASS |
| .4 zbiorczy tag na 9 zaznaczonych (9 przypisań, 9 klipów) | PASS | PASS | PASS |
| .5 filtr po tagu / .6 notatka zapisana i wczytana | PASS | PASS | PASS |
| .7 kolekcja ręczna (9 → usuń jeden → 8) | PASS | PASS | PASS |
| .8/.8b presety i limit rozmiaru (6 plików ≤ 10 MiB; limit 12 MiB → 8, liczone z dysku) | PASS | PASS | PASS |
| .9 grupowanie po folderze, zwinięcie | PASS | PASS | PASS |
| .10 usunięcie tagu (ostrzeżenie; notatki zostają; 0 sierot) | PASS | PASS | PASS |
| ORG-WATCH-01 / ORG-RESTART-01 / ORG-SAFE-01 | PASS | PASS | PASS |

Każda kolumna: 14 kontroli PASS na g5 (`perf-results/task023/official/org-ui-g5-{a,b,c}.json`; identyczny wynik 14/14 na g3). Historia (zachowana): przebieg g2 na 1000×640 dał 6 FAIL z **wady skryptu** (pole tekstowe okna podręcznego wybierane z sąsiedniego wiersza w wąskim oknie; nagłówek drugiej grupy poza widocznym obszarem) — skrypt poprawiono, nowa generacja g3; nie zmieniono aplikacji. **NOT RUN:** edytor reguł w oknie i przełączanie na zapisaną kolekcję inteligentną w oknie (L-165). **ORG-RES-01 (g5): PASS** — 240 przełączeń (15 z 16 źródeł osiągalnych), rozmiary list zgodne z SQL (24 porównania), 10 serii po 5 przełączeń kończy się na liczbie ostatniego źródła, uchwyty 1374 → 1363, pamięć prywatna 483,4 → 496,4 MiB (+13,0 MiB wobec progu 64), 0 procesów dekodera (g4: +12,4 MiB). Historia: g3 dał **FAIL** (+85 MiB); przyczyną było odpytywanie drzewa UIA, nie przełączanie widoków (doświadczenie kontrolne, L-167, D-138); progi bez zmian.

## 16. Punkt 13 — niezależny przegląd

Przegląd niezależny (agent bez prawa zapisu, kod i prywatność, przed zamrożeniem): brak problemów o wysokiej wadze (utrata danych, wstrzyknięcie SQL); poprawione: (1) zaznaczenie zbiorcze mogło obejmować klip z innej listy lub zwiniętej grupy; (2) nieczytelna reguła w zapisanym widoku znikała po restarcie; (3) liczba ulubionych w komunikacie nie była liczbą zmienionych wierszy; (4) reguła z tagami wykonywana przed wczytaniem list; (5) przesunięcie UTC czytane raz na start (teraz przy każdym zapytaniu); (7) notatka z wklejonymi znakami sterującymi mogła zostać niezapisana; (9) notatka po awansie tożsamości zaznaczonego klipu. Zostawione i opisane: L-166 (sieroty przy awansie tożsamości, zaokrąglenie rozmiaru w edytorze reguł, kolejka żądań pomocniczych, klucz grupy gry, przełączenie na „Wszystkie klipy” po usunięciu oglądanego tagu z komunikatem). Poprawki mają testy regresji (`bulk_favourites_report_the_rows_that_really_changed`, rozszerzony `invalid_old_and_dangling_rules_show_nothing_and_never_widen`, `polish_plural_forms_of_clip_counts`). Przegląd nie uruchamiał testów ani okna; kod sprawdzano czytaniem.

## 17. Punkt 14 — bramki, generacje i dokładny budżet

**Uwaga o pierwszej próbie autoryzacji:** `check-publication.ps1 -Action Authorize` odmówił (nic nie zapisano) z dwóch powodów: P11 — kontrola prywatności skanuje całe pliki zakresu, a istniejący komentarz w `winshell.rs` z wzorcem ścieżki profilu użytkownika (nie dane prywatne, szablon) pasował do wzorca; **komentarz przeformułowano, kontroli nie osłabiono**; P14 — dowód Strict dotyczył drzewa sprzed poprawek, więc wymagał ponownego pełnego przebiegu. Przy okazji ujawniono wadę mechanizmu dowodowego (L-168).

**Bramki (lokalnie, przez strażnik zasobów; kody wyjścia sprawdzone):**

| Kontrola | Wynik |
|---|---|
| `quality.ps1 -Mode full -Strict -CommitDelta 1` (przed zamrożeniem) | 17 PASS, 1 FAIL (**DOC-07: liczba commitów 19 ≠ deklarowanych po zmianie** — oczekiwane, poprawione zapisem 20 w PROJECT_STATE), 2 N/A; fmt, clippy `-D warnings`, 698 testów debug i 698 release, unsafe/FFI (30 plików, wszystkie udokumentowane, w tym `local_utc_offset_min`), zależności i licencje, audyt, brak workflow — PASS. Kontrola ostateczna (pełny Strict na drzewie po zmianie komentarza i przed commitem) — wynik w zewnętrznym rekordzie dowodowym `perf-results/task023/final-evidence.json` |
| `quality.ps1 -Mode full -Strict -CommitDelta 1` na drzewie bezpośrednio przed commitem | przebieg 1: **FAIL** — `views_scale` w trybie debug: „sort Resolution” 50 000 rekordów p95 2552,4 ms > 400 ms (wartość odstająca pod obciążeniem równoległych testów; ten sam test w izolacji dwukrotnie PASS, w trybie release PASS z dużym zapasem; log zachowany); przebieg 2 (bez zmian w kodzie, skrót drzewa przed i po identyczny): **PASS=18, FAIL=0, 2 N/A**, 698 testów debug i release. Po tym przebiegu zmieniono wyłącznie tekst dokumentacji (L-169, ten wiersz), co sprawdza `check-docs.ps1` |
| `check-docs.ps1 -Mode All -CommitDelta 1` | PASS (8/8 AUTO, 2/2 MANUAL), commit count 20 zgodny po zapisie |
| `test-gates.ps1 -CommitDelta 1` | **PASS** (89 przypadków negatywnych, 0 niezgodnych z oczekiwaniem) |
| `test-publication.ps1` | **PASS** (38 przypadków, 0 niezgodnych) |
| `check-no-workflows.ps1` (Q-20) | PASS |
| `freeze-measurement.ps1 -Action Check` | PASS (260 artefaktów, 59 generacji) |
| `scripts/check-ps-scripts.ps1` (Q-19, w quality) | PASS (nowe skrypty `measure-task023-*`, `launch-org-demo.ps1`) |

**Generacje pomiarowe (każda z własnym katalogiem i migawką; żadna nie została nadpisana):** `task023-final-g1` (nieużyta: skrypt wymagał `mf-mediahelper.exe`, którego nie zamrożono — brak wyników), `g2` (UI: 1360×820 PASS, ×1,5 PASS, **1000×640: 6 FAIL z wady skryptu**, zachowane), `g3` (poprawiony skrypt UI: 14/14 PASS ×3; ORG-RES-01 **FAIL** +85 MiB z powodu odpytywania UIA, zachowany, D-138, L-167), `g4` (zmieniona metoda ORG-RES-01: PASS), `g5` (**ostateczna**: te same skrypty co g4; nowe binaria po zmianie komentarza w `winshell.rs`, UI 14/14 ×3 i ORG-RES-01 PASS). Binaria g1–g4 bajt w bajt identyczne; g5 różni się wyłącznie kompilacją po zmianie komentarza (identyfikator kompilacji zależy od źródeł). Wynik ORG-SCALE-01 i `views_scale` pochodzi z uruchomień `cargo test --release` po zamrożeniu g4 (źródła testów w manifeście g4; test nie jest zamrożonym plikiem wykonywalnym — dodany do rejestru jako ograniczenie).

**Budżet (jedna pula 7 200 s, rejestr `perf-results/task023/budget/`; liczone razem z szacunkami z wcześniejszych etapów i z odrzuconymi/nieudanymi przebiegami):** rust 1 084 s, ui 1 360 s, build+bramki 1 707 s, mem 420 s, perf 200 s — **razem 4 771 s** do chwili pisania (pozostało 2 429 s), z czego 2 907 s czasu rzeczywistego i 1 864 s szacunków. Publikacja i końcowy Strict w `Authorize` są dopisywane w rekordzie dowodowym; budżet nie został przekroczony. Prace wykonywane początkowo bez strażnika zasobów (kompilacje i testy deweloperskie w pętli edycja–test) nie są objęte kontrolą RES-01; kompilacje release, bramki i pomiary oficjalne szły przez `resource-guard.ps1`.

## 18. Punkt 15 — pozostałe ograniczenia

L-159…L-167 w [KNOWN_ISSUES](../KNOWN_ISSUES.md) (m.in.: stary filtr daty zamraża datę, grupowanie po tagu odroczone, jedno przesunięcie UTC, brak normalizacji NFC, brak limitu liczby grup, odpytywanie UIA zwiększa pamięć okna, sieroty przy awansie tożsamości). **NOT RUN:** edytor reguł i przełączenie na zapisaną kolekcję inteligentną w oknie (L-165); test zależny od strefy komputera dla `local_utc_offset_min` (L-164). Pozostają otwarte, bez zmian: L-130, L-135, L-148, L-155…L-158. Oficjalny pomiar ORG-SCALE-01 to `cargo test --release`, nie zamrożony plik wykonywalny. Zrzuty ekranu i wyniki surowe są lokalne (`perf-results/`, ignorowane przez Git).

## 19. Punkt 16 — jedna zweryfikowana komenda demonstracyjna

```powershell
pwsh -File scripts/launch-org-demo.ps1
```

Wymaga `cargo build --release -p library -p library-app`. Otwiera okno na syntetycznej bibliotece 1 000 rekordów z 8 tagami, 6 kolekcjami ręcznymi, notatkami i jedną kolekcją inteligentną („Tag 1 lub 2, nie ulubione”) w izolowanym katalogu `perf-results/task023/demo`; pliki klipów nie istnieją, więc nie ma odtwarzania. **Weryfikacja:** `pwsh -File scripts/launch-org-demo.ps1 -SelfCheck -Fresh` na ostatecznej kompilacji release (te same bajty co zamrożone g4) — kod wyjścia 0, okno żyje po 8 s, tytuł „MomentForge - Biblioteka i edytor”, po teście brak procesów mf-library. Lista kontrolna ręczna dla właściciela: grupowanie (gra/miesiąc/folder) i zwijanie; tag z paska bocznego; zaznaczenie klipów (Ctrl/Shift+klik) i akcje zbiorcze; „szukaj w notatkach”; „+ Nowa inteligentna kolekcja…” (edytor reguł — jedyna część niesprawdzona w oknie).

## 20. Punkt 17 — rekomendowany dalszy kierunek

1. Ręczny przegląd właściciela edytora reguł i grupowania na prawdziwej bibliotece **kopii** (nie otwierać bazy produkcyjnej bez osobnej zgody).
2. Zbadać L-167 (pamięć okna przy odpytywaniu UIA), bo dotyczy także użytkowników czytników ekranu; jedno krótkie zadanie z pomiarem przed/po.
3. Kandydaci na kolejne, osobne zadania: grupowanie po tagu i widok tabeli (L-160), uzgodnienie przesunięcia UTC dla dat historycznych (L-161), następnie dopiero nagrywanie (Phase 06). Żadne z nich nie zostało rozpoczęte.
