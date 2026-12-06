# Library & Editor UX — Task 017 (stan roboczy, 2026-12-05)

**Status zadania: NIEUKOŃCZONE, LOKALNE, NIEZACOMMITOWANE.** Sesja zatrzymała się po osiągnięciu limitu użycia. Poniżej wyłącznie to, co faktycznie wykonano i sprawdzono; reszta jest oznaczona jako niewykonana. Żadnych wyników pomiarów nie podano — scenariusze pomiarowe nie były uruchamiane (`NOT RUN`).

Zakres i decyzje koordynatora: specyfikacja Task 017 §1–§30 (nie powielana tutaj). Zgody właściciela dla tej sesji: pełny zakres P0–P2 wg priorytetów; dane/okna syntetyczne i własne okno; budżet 40+35 min; **prywatne klipy: NIE** (klipy rzeczywiste = `NOT RUN`).

## 1. Zrobione i sprawdzone

| Obszar | Co jest | Dowód |
|---|---|---|
| Rejestr budżetu (§25) | `scripts/budget-ledger.ps1`: kategorie z `limits.json`, `-Layout task017` (safety 300 s, views 600 s, timeline 900 s, ui 600 s, build 2100 s) | `test-budget.ps1` 14/14 PASS; `check-ps-scripts` bez uwag |
| Widoki folderów (LIB-VIEW-01/02, §7) | `FolderScope { All, Selected{ids, subfolders} }`; „nic nie zaznaczono” ≠ „wszystkie” (pusta lista, komunikat słowny); klip w nakładających się folderach wyświetlany raz; podfoldery włącz/wyłącz; filtr katalogu z drzewa; zmiana widoku = zapytanie do indeksu (bez skanu, bez kopiowania plików) | `crates/library/tests/views.rs` (8 testów) PASS; testy `query`, `storage`, `scanner`, `userdata` dostosowane do nowego modelu i PASS |
| Drzewo folderów (§8) | `Reader::subdirs` buduje drzewo z indeksu (nie z dysku); okno ładuje węzły leniwie na osobnym wątku (≤ 8 zapytań naraz), bez skanu przy rozwijaniu; liczniki klipów | test `the_tree_comes_from_the_index_and_counts_below_each_directory` PASS |
| Zapisane widoki (LIB-VIEW-03/04, §9) | tabela `saved_views` (schemat v3, kopia bazy przed migracją), foldery wskazywane stabilnym `uid`; zapis/lista/zmiana nazwy/usunięcie (usuwa tylko konfigurację); ostatni widok zapamiętywany i przywracany przy starcie; widok z usuniętym folderem działa i informuje o brakach; format zapisu wersjonowany (nowszy format jest pomijany, nie czytany błędnie) | testy `views_are_saved_listed_renamed_deleted_and_restored…`, `a_view_with_a_removed_folder…`, `a_view_written_by_a_newer_format…` PASS |
| Sortowanie i filtry (§10) | nowe klucze: data modyfikacji pliku, gra, rozdzielczość, FPS, kodek; filtr „tylko ulubione”; polskie etykiety | test `favourites_game_and_new_sort_keys_work_with_the_scope` PASS |
| „Pokaż w Eksploratorze” (§10) | `explorer.rs`: `/select,"<ścieżka>"`, odmowa ścieżki z cudzysłowem/znakiem sterującym, nic nie jest przenoszone ani zmieniane | 2 testy jednostkowe PASS |
| Oś czasu (§12, część) | przyciski ＋/－/„Dopasuj”, pasek przewijania przy powiększeniu, wskaźnik powiększenia, długość klipu, informacja o zaznaczonym zakresie (początek, koniec, czas); klawisze `+`/`−`/`PageUp`/`PageDown`/`Home`; okno widoku zawsze mieści się w klipie (niezerowy początek osi, klip krótszy niż minimalny zakres, wartości nieskończone/NaN) | 2 testy jednostkowe (`clamp_view`/`zoom_view`/`pan_view`/`fit_view`) PASS |

Bramki lokalne tej sesji (kody wyjścia): `cargo test -p library -p library-app` — wszystkie zestawy `ok`; `cargo clippy -p library -p library-app --all-targets -- -D warnings` — 0 uwag. **Pełny Strict, `test-gates` (testy negatywne) i kontrole publikacyjne dla Task 017 NIE były uruchamiane (`NOT RUN`).**

Wcześniej istniejące, a pasujące do §12: zoom kółkiem myszy, przewijanie poziome, ruler, przeciąganie krawędzi zakresów, przeciąganie kursora, wpisywanie czasu w tabeli zakresów, undo/redo, skróty `Spacja`/strzałki/`I`/`O`/`A`/`Delete`/`Esc` (nie przechwytują wpisywania tekstu — `egui_wants_keyboard_input`).

## 2. NIE zrobione (stan: `NOT RUN` / niezaimplementowane)

- **P0:** zaznaczanie zakresu przez przeciągnięcie po pustym miejscu osi; weryfikacja w oknie (UI) wielokrotnego wyboru folderów i widoków (brak scenariusza UI — wyłącznie testy modelu i kompilacja); rzeczywisty przepływ zapisu/eksportu w UI (EXP-UI-R2, EXP-QUEUE-R); komunikat o odrzuceniu źródeł HEVC przed kosztowną pracą w UI; weryfikacja VFR; panel ścieżek (rozdzielenie: głośność główna / per ścieżka / wyciszenie podglądu / wyłączenie z wyniku / wzmocnienie trwałe) — bez zmian względem Task 016.
- **P1:** miniatury osi czasu (EDT-THUMB-01), przebiegi audio (EDT-WAVE-01), przyrostowa aktualizacja biblioteki / watcher (LIB-WATCH-01 — pozostaje ręczny i po-zapisowy rescan).
- **P2:** kolekcje ręczne klipów, grupowanie (data/gra/folder), autosave opisu edycji (EDT-PROJECT-01; REQ-EDT-06 pozostaje otwarte, plan: osobny plik opisu edycji w katalogu danych, identyfikacja źródła po tożsamości klipu, konflikt przy zmianie pliku).
- **Pomiary:** LIB-VIEW-05 (1000 i 50 000 rekordów syntetycznych), UX-RES-01, UX-SAFE-01 — kryteria nie zostały jeszcze zarejestrowane ani zmierzone.
- **Rozliczenie Task 016 (§5–6):** pełny Strict i testy negatywne zakresu Task 016, badanie przyczyny L-102, odnotowanie odstępstwa budżetowego Task 016 (pomiar przeniesiony między kategoriami bez zgody) — patrz L-103 w KNOWN_ISSUES.
- **Publikacja i synchronizacja (§3–4):** zakres `joint-task013-015-c` czeka na interaktywną zgodę właściciela; zdalne `main` nadal `db26c22`; `git fetch`/`reset --mixed` nie wykonywano; osobny checkpoint Task 016 nie został przygotowany (brak zgody nr 2).
- **Dokumentacja:** ADR dla Task 017, aktualizacja REQUIREMENTS §U/ROADMAP/FEATURE_BACKLOG/QUALITY_GATES/TESTING/PERFORMANCE/ARCHITECTURE, lista 10 kroków ręcznych (§21), raport końcowy A–Q.

## 3. Decyzje projektowe (do zapisania jako ADR przy domknięciu)

1. Zakres folderów jest typem, nie liczbą: `All` ≠ `Selected(∅)`; pusty wybór daje pustą listę i komunikat, nigdy „wszystko”.
2. Widoki zapisują konfigurację (foldery po `uid`, filtry, sortowanie, układ), nie kopie; usunięcie widoku nie dotyka nagrań ani danych użytkownika.
3. Drzewo katalogów pochodzi z indeksu SQLite; jego odświeżenie po skanie to unieważnienie pamięci podręcznej węzłów, nie skan dysku.
4. Format zapisu widoku jest wersjonowany (`v=1`); nieznane klucze są ignorowane, nowszy format odrzucany.
5. Schemat bazy v3 (`saved_views`) jest migrowany z kopią zapasową (`VACUUM INTO`) jak v1→v2.

## 4. Ręczna ocena (stan na ten moment)

Okno z nowymi widokami nie było uruchamiane i oglądane w tej sesji. Komenda uruchomienia (dane syntetyczne, izolowany katalog): `pwsh -File scripts/launch-editor-demo.ps1`. Pełna 10-krokowa lista kontrolna (§21) — do spisania przy domknięciu zadania; do tego czasu test automatyczny nie jest oceną ergonomii.

## 5. Od czego zacząć następną sesję

1. Zgoda właściciela na publikację `joint-task013-015-c` (interaktywnie) → dopiero wtedy sync (§4) i osobny checkpoint Task 016.
2. Sprawdź `scripts/mf-store.ps1 -Action DiffLive -Id <ostatnia migawka Task 017>` względem żywego drzewa.
3. Uruchom okno na danych syntetycznych i obejrzyj panel folderów/widoków (nieoglądane!); dopisz scenariusz UI (UI Automation, `scripts/ui-automation-lib.ps1`).
4. Dalej wg priorytetów §24: P0 (zakres przez przeciągnięcie, przepływ eksportu w UI, panel ścieżek) → P1 → P2.

## 6. Lista kontrolna ręczna dla właściciela (10 kroków, §21)

Uruchomienie: `pwsh -File scripts/launch-editor-demo.ps1` (dane syntetyczne, izolowana baza, brak skanu folderów prywatnych; `-SelfCheck` = tylko test startu). Test automatyczny nie jest oceną ergonomii — poniższe kroki wykonuje człowiek.

1. **Foldery:** w panelu „Foldery” przełącz „Wybrane foldery”, zaznacz dwa foldery; sprawdź, że lista pokazuje klipy obu, a „Odznacz wszystkie” daje pustą listę z komunikatem (nie „wszystko”). Przełącz „Z podfolderami”.
2. **Własny widok:** ustaw sortowanie i filtr, wpisz nazwę i „Zapisz bieżący widok”; zmień ustawienia i zastosuj zapisany widok; zmień nazwę; usuń widok (nagrania zostają).
3. **Otwarcie filmu:** zaznacz klip → „Edytuj zakresy…”.
4. **Oś czasu:** ＋/－, „Dopasuj”, pasek przewijania, kółko myszy, `+`/`−`/`PageUp`/`PageDown`/`Home`.
5. **Dwa rozłączne zakresy:** przeciągnij po pustej osi (nowy zakres), potem drugi; zmień obie granice przeciągnięciem i wpisując czas; `Ctrl+Z`/`Ctrl+Y`.
6. **Ścieżki audio:** wycisz, solo, głośność podglądu, „dołącz do pliku”, „zapisz głośność na stałe”.
7. **Zapis wyniku:** zapis szybki lub dokładny; sprawdź, że oryginał jest nietknięty.
8. **Eksport do 25 MB:** wybierz rozdzielczość i FPS z list, kontener i kodek; obserwuj postęp; spróbuj anulować drugie zadanie w kolejce.
9. **Nowy klip:** pojawia się w widoku folderu bez pełnego skanu; otwórz go i odtwórz.
10. **Zamknięcie i ponowne uruchomienie:** ostatni widok, zapisane widoki i układ listy/siatki wracają.

Wynik oceny (co działa / co przeszkadza) zapisz poza repozytorium albo przekaż koordynatorowi; tu nie zapisujemy wrażeń jako wyników pomiarów.

## 7. Kryteria zarejestrowane PRZED pomiarem (2026-12-06; nie zmieniane po zobaczeniu wyników)

| Id | Kryterium | Metoda |
|---|---|---|
| LIB-VIEW-05a | 1 000 rekordów syntetycznych: dla każdego wariantu widoku (wszystkie; jeden folder; trzy foldery z podfolderami; trzy foldery bez podfolderów; ulubione; brak zaznaczenia; filtr katalogu; pięć nowych kluczy sortowania) p95 z 20 powtórzeń „liczba + pierwsza strona 100 wierszy” ≤ **150 ms** | `crates/library/tests/views_scale.rs` |
| LIB-VIEW-05b | 50 000 rekordów: j.w., p95 ≤ **400 ms** | j.w. |
| LIB-VIEW-05c | Liczba wierszy wyboru nakładających się folderów {1,2} równa niezależnemu zliczeniu z listy przynależności (żaden klip dwa razy, żadnego nie brakuje) | j.w. |
| LIB-VIEW-05d | Ścieżki klipów nie istnieją na dysku (`D:\nonexistent\…`): wynik powstaje wyłącznie z indeksu — brak skanu i dostępu do plików | j.w. (konstrukcja testu) |
| UX-SAFE-01 | Zapisanie/zmiana nazwy/usunięcie widoku i wybór folderów nie zmieniają ani jednego pliku nośnika ani wiersza `user_data` (hash plików i liczność `user_data` przed/po) | test w `tests/views.rs` (rozszerzenie) |
| MIG-V3 | Migracja v2→v3 na bazie z danymi użytkownika: dane i `user_version` zachowane, tabela `saved_views` ma oczekiwane kolumny i unikalność nazwy bez rozróżniania wielkości liter, kopia `VACUUM INTO` istnieje i otwiera się jako v2 z tymi samymi danymi; przerwana migracja nie zmienia bazy | test w `tests/views.rs` (niezależny od `latest_version()`) |
| EDT-UX-01 | Czyste funkcje widoku osi (zoom/przesuwanie/dopasowanie, nowy zakres, solo) mają testy jednostkowe: okno nigdy nie wychodzi poza klip, nowy zakres nigdy nie nachodzi na sąsiada, przeciągnięcie < 50 ms nic nie dodaje | testy w `editor_ui.rs` |

Pomiary czasu dotyczą ścieżki zapytań (bez UI); ergonomii okna nie ocenia żaden test automatyczny (lista kontrolna §6).

## 8. Stan po wznowieniu (2026-12-06) — wyniki dopisane do §1–§7

Okno uruchamiane wyłącznie na danych syntetycznych, własny proces; wyniki kroków odczytane z drzewa dostępności okna (nie z tytułu). Skrypty: `scripts/measure-task017-views-ui.ps1`, `scripts/measure-task017-editor-ui.ps1`, `scripts/dump-task017-ui-tree.ps1`; pomocnik `scripts/ui-automation-lib.ps1` (dodano `Drag`, tolerancję błędów wzorców UIA). Kompilacja release: `target/release` (zestaw `set-3870d029c1d96cf2`). To są **przebiegi funkcjonalne (dev)**, nie oficjalne pomiary wydajności — żadnych czasów nie podajemy jako wyniku.

| Id | Status | Dowód / uwaga |
|---|---|---|
| LIB-UI-01…10 (wszystkie/wybrane/brak zaznaczenia/jeden folder z podfolderami i bez/kilka folderów/zapis/zastosowanie/zmiana nazwy/usunięcie widoku/ostatni widok po restarcie) | **PASS** (10/10) | `perf-results/task017/ui-views-run1.json` |
| UX-SAFE-01 (okno) | **PASS** | SHA-256 wszystkich 5 klipów syntetycznych przed/po całym scenariuszu identyczne; w `tests/views.rs` dodatkowo test plików i `user_data` |
| LIB-UI-11 „Pokaż w Eksploratorze” | **NOT RUN** (efekt) | otwiera Eksplorator właściciela; budowa argumentu i odmowa niebezpiecznych ścieżek — testy jednostkowe PASS |
| LIB-UI-12 sortowanie i ulubione w oknie | **NOT RUN** (UI) | listy rozwijane niewidoczne w drzewie dostępności (L-98); logika: `tests/views.rs` PASS |
| LIB-VIEW-05a/b/c/d | **PASS** | `cargo test -p library --test views_scale` (profil debug): najgorsze p95 **2,30 ms** (1 000 rekordów, próg 150) i **100,94 ms** (50 000, próg 400); liczba wierszy nakładających się folderów równa niezależnemu zliczeniu; ścieżki nieistniejące na dysku. Wyniki: `perf-results/task017/lib-view-05.jsonl` |
| MIG-V3 | **PASS** | `a_real_v2_database_migrates_to_v3…`: baza v2 z danymi użytkownika → v3 (literał 3), kolumny `id,name,config,created_ms,updated_ms`, unikalność nazwy bez rozróżniania wielkości liter, dokładnie jedna kopia `.bak-v2-*` otwierająca się jako v2 z tymi samymi danymi bez tabeli `saved_views`; ponowne otwarcie nic nie zmienia. (Test przerwanej migracji: `storage.rs`, istniejący, PASS.) |
| EDT-UX-01 (okno): zakres rysowany przeciągnięciem po pustej osi (3 zakresy), Ctrl+Z / Ctrl+Y, ＋ / „Dopasuj” / długość klipu, panel ścieżek (solo i „dołącz do pliku” przy każdej ścieżce, bez wymyślonych nazw) | **PASS** | `ui-editor-run3.json`, `ui-editor-run4.json` |
| Dostępność wyboru rozdzielczości, FPS i jednostki (L-98) | **PASS** (rozstrzygnięte) | listy zamieniono na grupy przycisków radio (`do 720p`, `do 30 FPS (stała)`, `MB/MiB/GB/GiB`); wybór przez UI Automation powiódł się. Listy sortowania/gry/daty w pasku narzędzi nadal są rozwijane (poza zakresem) |
| EXP-UI-R2: okno potwierdzenia eksportu (MKV, HEVC, hevc_nvenc + AAC, źródło 1280×720 h264 30 FPS) | **PASS** | `ui-editor-run4.json` |
| EXP-UI-R2: **ukończony eksport do 25 MB w oknie** | **FAIL (obserwowany, przyczyna nieustalona)** | patrz L-105: weryfikacja po zapisie odrzuciła plik („277 pictures were written, 279 planned”), plik nie został opublikowany, oryginał nietknięty |
| EXP-UI-R2: anulowanie w trakcie eksportu | **PASS** | komunikat „Anulowano. Niedokończony plik tymczasowy usunięto; oryginał nie został zmieniony.”; brak plików wynikowych i tymczasowych |
| EXP-QUEUE-R: kolejka w oknie | **FAIL (obserwowany)** | drugie zadanie dodane do kolejki i lista kolejki widoczna, ale oba zadania zakończyły `[błąd]` z tej samej przyczyny co wyżej; następne-po-poprzednim w UI **nie zostało wykazane**. Model kolejki (7 testów, Task 016) nadal PASS |
| Otwarcie i odtworzenie wyniku z poziomu okna | **NOT RUN** | brak opublikowanego wyniku przez usterkę powyżej |
| Komunikat o źródle HEVC przed kosztowną pracą (UI) i VFR | **NOT RUN** (UI/VFR) | odrzucenie HEVC jako źródła nadal na poziomie modelu (Task 016); VFR pozostaje otwarte (TIME-04 tylko dla CFR) |

### Czego nie udało się ustalić (uczciwie)

Eksport z okna: plan 279 klatek, tabela zakresów 278 (łączny czas 9,267 s), zapisano 277. Ten sam film, te same ustawienia (MKV, HEVC, 720p, 30 FPS, limit 25 MB, miks audio) wykonane przez `mf-edittool export` na czterech zestawach zakresów (wyrównanych i niewyrównanych do klatek, osobne ścieżki i miks) kończyły się poprawnie (279/279, 276/276; ≈ 9 s). Nie odtworzono dokładnych granic zakresów z okna (tabela pokazywała tylko jeden zakres: 36,500–39,567 s). Hipotezy do sprawdzenia w osobnym zadaniu: (a) różnica reprezentacji czasu zakresów rysowanych myszą (wymierna) vs. milisekundowych z CLI; (b) zachowanie kodera przy równoczesnym podglądzie w oknie; (c) nieokreślony wyścig. Nie osłabiono ani nie pominięto weryfikacji — to ona zatrzymała błędny plik.

### Przesunięte do następnej sesji (nie zrobione w tym przebiegu)

Miniatury osi (EDT-THUMB-01), przebiegi audio (EDT-WAVE-01), autosave opisu edycji (EDT-PROJECT-01, REQ-EDT-06 otwarte), watcher (LIB-WATCH-01: pozostaje ręczny rescan i skan po zapisie), grupowanie i kolekcje ręczne, UX-RES-01 (pomiar zasobów okna z widokami/osią), ręczne rozróżnienie „szybki podgląd vs dokładny seek” poza przeciąganiem (przy rysowaniu zakresu i przeciąganiu krawędzi podgląd podąża co ≥ 120 ms, dokładny seek po puszczeniu przycisku; dla krawędzi — wg istniejącego mechanizmu).

## 9. Bramki i budżet na koniec tej sesji (2026-12-06)

| Kontrola | Status | Uwaga |
|---|---|---|
| Pełny Strict drzewa głównego (po `cargo fmt`) | **PASS** (18 PASS, 0 FAIL, 2 N/A) | `perf-results/task017/guard-main-strict.txt`, dowód `perf-results/last-quality-full-strict.json` |
| Pełny Strict klonu publikacyjnego (zakres `joint-task013-015-d`, 129 plików) | **PASS** (18/0) | z `-CommitDelta 1`; kontrola PreCommit: 11 PASS + P15 (zgoda właściciela) oczekuje |
| Testy negatywne bramek (`test-gates`) | **FAIL → naprawione, powtórka NOT RUN** | 87 przypadków, 86 zgodnych z oczekiwaniem; niezgodna była kontrola pozytywna P0: rustfmt (Q-05) wykrył niesformatowany nowy kod (`views_ui.rs` i in.). Naprawiono `cargo fmt --all`, bramka szybka PASS (13/0); pełna powtórka testów negatywnych (652 s) nie mieści się w budżecie build → **NOT RUN**. Nowe przypadki D6–D10 (DOC-07) PASS |
| `check-docs -Mode All`, `check-no-workflows` | **PASS** | |
| Zależności / ABI-unsafe / zamrożenie / integralność źródeł | objęte `quality.ps1 -Strict` (PASS); osobna kontrola `freeze-measurement -Action Check` i zamrożenie generacji Task 017: **NOT RUN** (przebiegi UI to przebiegi funkcjonalne, nie oficjalne pomiary) |
| Procesy własne po zakończeniu | **PASS** | brak procesów `mf-*`/`cargo`/`ffmpeg` |

Budżet (rejestr `perf-results/task017/budget`): build+bramki **2 067 / 2 100 s** (w tym oznaczone oszacowanie 300 s, L-107); UI **864 / 900 s** (limit podniesiony o 300 s za zgodą właściciela); safety 38 / 300 s; views 0 / 600; timeline 0 / 900. Nie przenoszono czasu między kategoriami. Wyczerpanie budżetu build jest powodem, dla którego miniatury, waveformy, autosave i watcher (wymagają kompilacji i testów) **nie zostały zaczęte**; ich dalsze wykonanie wymaga zgody na nowy budżet.

## 10. Task 017-R — niezawodność eksportu z UI (L-105): pre-rejestracja kryteriów

> Ta sekcja została zapisana **przed** oficjalnym przebiegiem regresji (generacja `task017r-g2` (`task017r-g1` to przerwana próba zamrożenia, niezarejestrowana)). Progi poniżej nie są zmieniane po zobaczeniu jej wyników; ewentualna zmiana wymaga nowej generacji i jawnego zapisu w §11.

### 10.1 Zdefiniowana semantyka liczby klatek (decyzja, ADR 0047)

- **Obraz przepisywany** (bez konwersji liczby klatek, także gdy wybrane FPS = FPS źródła): liczba klatek wyniku = **liczba klatek źródłowych** wybranych zakresów (suma klatek segmentów planu dokładnego zapisu). Liczba, nie zaokrąglenie.
- **Konwersja do stałej liczby klatek R**: liczba klatek wyniku = **⌈D · R⌉**, gdzie D to **dokładny** czas zakresów (ułamek sekundy z planu, nie czas zaokrąglony do µs). Ostatnia klatka wyniku może trwać do jednej klatki wyjściowej dłużej niż zaznaczenie.
- **Weryfikacja po zapisie: dokładna równość** liczby klatek (usunięto tolerancję ±1, która ukrywała utratę klatki).

### 10.2 Kryteria niezależnej oceny (dekodowanie, `scripts/l105-evaluate.ps1`)

Źródło syntetyczne `l105_ids_cfr.mp4` / `l105_ids_vfr.mp4` (`scripts/make-task017r-media.ps1`): każda klatka koduje swój numer N w jasności i barwie; audio: 3 ścieżki z 100‑ms sygnałem co pełną sekundę. Zakresy: `5/4–15/4`, `9/2–15/2`, `33/4–39/4` s (poza sygnałami, niewyrównane do granic klatek).

| Kontrola | Kryterium (stałe) |
|---|---|
| liczba zdekodowanych klatek | = plan (przepisywanie: klatki zakresów; konwersja: ⌈D·R⌉) |
| czasy prezentacji | ściśle rosnące; = k/30 (przepisywanie, źródło CFR) lub k/R (konwersja) z dokładnością 0,6 ms (Matroska zaokrągla do 1 ms) |
| tożsamość klatek (przepisywanie) | numery klatek identyczne z wybranymi przez plan, w tej samej kolejności (także dla VFR) |
| tożsamość klatek (konwersja) | każda klatka należy do zaznaczenia; kolejność nie cofa się; pierwsza = pierwsza zaznaczona; **klatka dla chwili k/R nie jest z przyszłości i nie jest starsza niż jedna klatka wyjściowa (30/R klatek źródłowych)** |
| audio | liczba sygnałów = zaplanowana; każdy w ±30 ms od zaplanowanego czasu; koniec audio w ±60 ms od końca obrazu |
| kontrole negatywne | N1 (utrata ostatniej klatki), N2 (audio opóźnione o 100 ms), N3 (utrata klatki w środku) **muszą** zostać wykryte przez ewaluator |

Uwaga o historii kryteriów: pierwotnie zgadłem, że klatka konwertowanego obrazu ma być w odległości ≤ 1 klatki *źródłowej* od swojej chwili. Diagnostyczna generacja 2 (`perf-results/task017/l105/regression-gen2`) pokazała, że mechanizm synchronizacji FFmpeg (`-fps_mode cfr`) wybiera klatkę starszą o do jednej klatki *wyjściowej* (np. 1,25 źródłowej przy 24 FPS), nigdy nowszą. Kryterium poprawiono przed oficjalnym przebiegiem i zapisano powyżej; generacja 2 nie jest oficjalna.

## 11. Task 017-R — wyniki (2026-12-06)

Kryteria i semantyka: §10 (nie zmieniane po zobaczeniu wyników; jedyną korektą było kryterium opóźnienia konwersji, zapisane w §10 przed oficjalnym przebiegiem). Wszystkie liczby obrazów pochodzą z DEKODOWANIA pliku (`ffprobe -count_frames`, `signalstats`, `silencedetect`), nie z nagłówków kontenera.

### 11.1 L-105: przyczyny i naprawa
1. **Plan +1:** liczba obrazów konwersji liczona z czasu zaokrąglonego do µs (`⌈D·R⌉` z `D` w µs) bywała o 1 za duża → „279 planned". Teraz: arytmetyka wymierna na dokładnym `D` (`FileInput::exact`, `frames_for`).
2. **Utrata ostatniego obrazu:** `fps` po scaleniu `interleave` kończył strumień o obraz za wcześnie („277 written"). Teraz: konwersja po stronie kodera (`-fps_mode:v cfr -r:v R -frames:v N`).
3. **Podstawa czasu kodera:** przypięcie `-enc_time_base` źródła przy `cfr` liczyło obrazy w tikach źródła; dla konwersji usunięte.
4. **Zapis dokładny, wiele zakresów:** ta sama klasa błędu (regresja znaleziona i naprawiona).
5. **Weryfikacja:** równość liczby obrazów (`check_picture_count`), bez tolerancji.
Odtworzenie: `scripts/l105-plan-matrix.ps1`, `l105-export-case.ps1`, `l105-run-cases.ps1`; ślady żądań okna: `MF_EXPORT_TRACE_DIR` (`*-replay-args.txt`, `*-attempt-file*.txt`).

### 11.2 Okno ↔ CLI (EXP-L105-02)
Żądanie zapisane przez okno (`replay-args.txt`, 3 zakresy ułamkowe, MKV/HEVC, 720p, 30 FPS, limit 25 MB, miks) odtworzone przez `mf-edittool --args-file` (`scripts/l105-compare-ui-cli.ps1`, generacja `task017r-g7`, `perf-results/task017/l105/ui-vs-cli-task017r-g7.json`): plan i segmenty, graf filtrów i argumenty kodera **identyczne**; plik okna i plik CLI mają po 278 obrazów (dekodowanie). Porównywane elementy: przeliczenie czasu (ułamki), przedziały półotwarte, pierwszy/ostatni obraz segmentu, `interleave`, `fps/eof_action`, audio względem końca obrazu; kolejka używa zaakceptowanego planu.

### 11.3 Regresja EXP-L105-01…06 (generacja `task017r-g4`, oficjalna, zamrożone pliki binarne i skrypty)
| Przypadek | Wynik |
|---|---|
| A–D CFR zachowane / 24 / 20 / 15 FPS, MKV+HEVC | PASS (210/210, 168, 140, 105 obrazów; dźwięki 6/6) |
| E–F VFR zachowane / 24 FPS, MKV+HEVC | PASS (179/179, 167) |
| G zapis dokładny H.264/MP4 | PASS (210/210) |
| H–K H.264/MP4 (miks, osobne, 24 FPS, VFR) | PASS |
| L–N H.264/MP4 i zapis dokładny, 209 obrazów (ułamek 1/3 ms) | PASS 209/209 |
| Kontrole negatywne N1 (brak ostatniego), N2 (audio +100 ms), N3 (brak środkowego) | wszystkie wykryte |
Stary plik binarny `task017r-g2` na przypadkach L/M/N: **FAIL 208/209** (odtworzenie L-108); poprawiony: PASS. Starsza generacja `task017r-g2` (MKV, 7/7 + kontrole) pozostaje w historii.

### 11.4 Rzeczywiste okno (EXP-UI-R3, EXP-QUEUE-R2) — generacje `g3`, `g4`, `g5` (pełny scenariusz), `g6` (odtwarzanie)
Pełny scenariusz `task017r-g5` (oficjalny, z zamrożonych plików): PASS — otwarcie edytora, 3 zakresy narysowane myszą (9,267 s), cofnij/ponów, zoom, panel ścieżek, wybór 720p/30/MKV/HEVC/25 MB/miks, okno potwierdzenia, eksport 3,0 s (HEVC, 1280×720, **278 obrazów = tabela zakresów = plan = plik**, 549 KB ≤ 25 MB, dekodowanie czyste), anulowanie aktywnego, kolejka (jedno kodowanie naraz — próbkowanie procesów `ffmpeg`: 1; oba wyniki 278 obrazów), kolejka z anulowaniem oczekującego i aktywnego (brak plików tymczasowych, żadnego `[gotowe]` bez zweryfikowanego pliku), eksport H.264/MP4 (278 obrazów po poprawce L-108), komunikat źródła HEVC: „Źródło nieobsługiwane: wideo źródłowe to hevc (eksport w tej wersji obsługuje źródła H.264; zapis szybki działa dla innych kodeków)" (okno najpierw prosi o chwilę, gdy parametry źródła są jeszcze badane; eksport nie startuje), oryginał bajt w bajt ten sam. **FAIL:** `UI.reopen-play-h264` (kolejność kroków skryptu, L-111).
Scenariusz odtwarzania `task017r-g6` (`measure-task017r-reopen.ps1`, oficjalny): edytor → zamknięcie → „Zamknij" → wyszukanie wyniku → karta w widoku „wszystkie foldery" → otwarcie → odtwarzanie: **PASS** dla H.264/MP4 (Media Foundation, zegar 0:01.0 / 0:09.2) i HEVC/MKV (tryb eksperymentalny FFmpeg, 0:01.3 / 0:09.2); oryginał bez zmian.
Nie powtórzono pełnego scenariusza po poprawce skryptu (wyczerpany budżet UI: 47 s) — oba wyniki wchodzą do raportu osobno. Przebiegi `g3`/`g4` zachowane jako historia (g3: FAIL kroków, które były błędami scenariusza i defektem MP4; g4: jak g5).
Pomiary UI nie są pomiarami wydajności; tożsamość plików binarnych i skryptów zapewniają manifesty `manifest-task017r-g{4,5,6,7}.json`.

### 11.5 Bramki (rozdzielone według zakresu)
| Zakres | Wynik |
|---|---|
| Drzewo publikacyjne Task 013–015 (`joint-task013-015-d`, hash AA98540D7CB7, 129 plików) | **OPUBLIKOWANE** (commit `a1f76a6`, 2026-12-06, po interaktywnej zgodzie właściciela powiązanej z hashem i po potwierdzeniu w rozmowie): PreCommit 12/12 PASS, PrePush 13/13 PASS, pełny Strict tego drzewa PASS (przebieg z Task 017), autor/committer Czekosabe + noreply, brak trailerów, Actions wyłączone |
| Checkpoint Task 016 | nie publikowany; jego Strict (PASS, Task 017) dotyczy tamtego stanu |
| Bieżące drzewo Task 017-R (lokalne) | `quality quick`: PASS (Q-19 po poprawie skryptów diagnostycznych: patrz niżej), `test-gates` pełny powtórzony: **87/87 PASS** (806 s; poprzednio 86/87 przez fmt), `quality full -Strict`: **PASS** (209 s; 569 testów, clippy/fmt/audyt/Q-19 bez uwag; `perf-results/task017/gates/quality-full-strict-017r.json`); `freeze-measurement -Action Check`: PASS (44 artefakty, 12 generacji) |
Wynik Strict całego bieżącego drzewa NIE jest niezależnym Strict wcześniejszego checkpointu.
Bramka Q-19 wykryła w pierwszym przebiegu `quick` niezdefiniowane funkcje w skryptach diagnostycznych (`l105-ui-diag*.ps1`) — naprawione przez osadzenie funkcji.

### 11.6 Budżet (rejestr `perf-results/task017/budget`, stan po zakończeniu prac funkcjonalnych)
safety 38/300, views 0/600, timeline 0/900, ui 1453/1500, build+bramki 3414/3600 (w tym `test-gates` 806 s i Strict 209 s), l105 1148/1200 (limit podniesiony za zgodą właściciela o 900 → 1200 po znalezieniu L-108). Pula funkcjonalna 2639/4500 s. Wyjaśnienie zerowych kategorii: L-112.

## 12. Task 017-S — integralność plików wynikowych, bezpieczna nawigacja, konsolidacja checkpointu

### 12.1 Kryteria scenariuszy (zarejestrowane PRZED pomiarami oficjalnymi; nie zmieniane po zobaczeniu wyników)
| ID | Kryterium PASS |
|---|---|
| GIT-SYNC-01 | `HEAD` = `a1f76a669c1f279bcad42ab191220cf883c27060`, indeks zgodny z `HEAD` dla plików opublikowanych, zawartość plików roboczych NIEZMIENIONA względem migawki początkowej (manifest zawartości przed/po, DiffLive), gałąź lokalna z `71f55fa` zachowana, brak `reset --hard`/`clean` |
| OUT-MP4-01 | MP4 z kodera + przepisanie `-c copy` (`remux_mp4`): liczba obrazów ZDEKODOWANYCH = liczba pakietów = plan, dla: z B-klatkami i bez, początek niezerowy, wiele zakresów, konwersja FPS; czas prezentacji ostatniego obrazu i długość ścieżki wideo zgodne z planem do 1 okresu klatki; historyczny przypadek 278/277 odtworzony i naprawiony |
| OUT-AUD-01 | początek każdej ścieżki audio względem pierwszego obrazu ≤ 50 ms (oczekiwane ≈ 0 z zachowanym przycięciem AAC); odchylenie sygnału (beep) ≤ 30 ms jak w ewaluatorze L-105; wszystkie ścieżki dekodowalne |
| OUT-VERIFY-01 | prawidłowy plik jest przyjmowany przez walidator produkcyjny (`mf-edittool export-verify`) |
| OUT-VERIFY-02 | odrzucone: historyczny plik 278/277, plik obcięty, plik poprawny strukturalnie lecz krótszy, brak ścieżki audio, przesunięcie audio 300 ms, plik niemedialny; powód odrzucenia czytelny |
| OUT-SIZE-01 | plik większy niż twardy limit odrzucony przy walidacji (ponowna kontrola przed publikacją) |
| OUT-CANCEL-01 | anulowanie na początku walidacji (eksport rzeczywisty): kod błędu „anulowano”, nic nie opublikowane, brak plików tymczasowych, oryginał bez zmian (hash); anulowanie w trakcie pełnego dekodowania długiego pliku — w ramach OUT-RES-01 |
| OUT-FAST-R | zapis szybki (kopiowanie pakietów): wynik po weryfikacji produkcyjnej zapisu szybkiego oraz niezależne ffprobe/dekodowanie: obrazy zdekodowane = pakiety |
| OUT-EXACT-R | zapis dokładny H.264/MP4: obrazy zdekodowane = plan, audio ≤ 50 ms od początku obrazu |
| NAV-01 | „Otwórz klip” dla innego klipu przy otwartym filmie bez niezapisanych zmian zamyka stary film i otwiera nowy (odtwarza się); z niezapisaną zmianą: pytanie (zostań / odrzuć świadomie), „zostań” nie zmienia nic, „odrzuć” otwiera; brak automatycznego odrzucenia; trwający zapis nie jest anulowany przez otwarcie (otwarcie odmówione z komunikatem) |
| EXP-UI-R4 | scenariusz `scripts/measure-task017s-ui.ps1` (kroki R4.1–R4.9) w jednej sesji; krok, który się nie powiódł, pozostaje FAIL (nie jest zastępowany osobnym przebiegiem); wynik g5 zachowany jako historia |
| OUT-RES-01 | koszt walidacji (czas kodowania, czas walidacji, razem, szczyt pamięci prywatnej drzewa procesów, CPU, GPU, I/O, powrót zasobów) dla klipu krótkiego i ~4–5 min z kilkoma niezależnymi ścieżkami audio; pamięć NIE rośnie z długością filmu |

Kryteria liczbowe OUT-RES-01 (zarejestrowane przed pomiarem): szczyt pamięci prywatnej FAZY WALIDACJI (proces dekodujący) dla filmu 300 s nie przekracza szczytu dla filmu 10 s o więcej niż 100 MiB (pamięć nie rośnie z długością); szczyt drzewa procesów całego eksportu < 1 GiB; po zakończeniu lub anulowaniu żaden proces drzewa nie pozostaje (odzyskanie ≤ 5 s); anulowanie walidacji pliku 300 s kończy się w ≤ 5 s od żądania; wszystkie liczby pochodzą z próbkowania co ≈ 300 ms (wartość niepróbkowana = null). Pomiary kosztu nie są oceną wydajności produktu; są przypisane do generacji zamrożonej `task017s-g4`.

### 12.2 Wyniki (generacja `task017s-g5` dla pomiarów oficjalnych; `g1` przerwana przy zamrażaniu, `g2`–`g4` zachowane jako historia)
| Scenariusz | Wynik | Dowód |
|---|---|---|
| GIT-SYNC-01 | **PASS** | `git reset --mixed a1f76a6…` (bez `--hard`/`clean`); zawartość plików roboczych identyczna z migawką `chk-task017s-start-20261206` (DiffLive PASS, 377 plików, hash `bbdecb2085af`); gałąź `local/unpushed-71f55fa-before-doc07-fix` zachowana w klonie publikacyjnym; `check-docs -Mode All` PASS (commits=13) |
| OUT-MP4-01 | **PASS** w zakresie H.264+AAC/MP4 (przypadki G–N) | regresja `task017s-g5`: obrazy zdekodowane = plan (210/210, 168 dla 24 FPS, 179/179 VFR, 209/209 ×3), czas prezentacji ostatniego obrazu zgodny; historyczny plik 278/277 odrzucany (OUT-VERIFY-02 C1); diagnoza wariantów: ADR 0048 |
| OUT-AUD-01 | **PASS** | `beep_dev_s` 0,000–0,002 (D-093 miał 0,021–0,023); ścieżki audio dekodowalne; kontrola C5 (przesunięcie 300 ms) odrzucona |
| OUT-VERIFY-01 | **PASS** | C0: plik z tego programu przyjęty (278 obrazów, 9,267 s, 24,4 MB) |
| OUT-VERIFY-02 | **PASS** (8/8) | `controls-3`: C1 historyczny 278/277 („a picture is hidden”), C2 obcięty, C3 poprawny strukturalnie lecz krótszy („153 pictures were written, 278 planned”), C4 brak audio, C5 audio +300 ms („starts 278 ms after the first picture”), C6 plik niemedialny, C7 limit, C8 anulowanie |
| OUT-SIZE-01 | **PASS** | C7: „24416589 bytes, 14416589 over the limit of 10000000”; ponowna kontrola rozmiaru przed publikacją w `verify_export_output` |
| OUT-CANCEL-01 | **PASS** | C9 (eksport rzeczywisty anulowany na starcie walidacji: nic nie opublikowane, brak plików, oryginał bez zmian); okno: „anulowanie podczas walidacji” (R4.8) PASS; anulowanie w trakcie pełnego dekodowania filmu 300 s: zatrzymanie ≈ 40 ms po żądaniu, brak procesów |
| OUT-FAST-R | **PASS z odrzuceniem** | 7 filmów korpusu: obrazy = pakiety, bez komunikatów; `film_opengop.mp4`: 305 pakietów / 303 obrazy + błędy dekodera → zapis szybki jest teraz ODRZUCANY (L-114) |
| OUT-EXACT-R | **PASS** | przypadki G i N regresji (210/210, 209/209, audio 0,000) |
| NAV-01 | **PASS** | `ui-r4-g5.json` (R4.5, NAV-01) |
| EXP-UI-R4 | **PASS** (12/12 w jednej sesji, g5) | `perf-results/task017s/ui-r4-g5.json`; historia: g2 5×FAIL (błąd skryptu: parsowanie zegara z wiodącą spacją, kliknięcie suwaka bez pauzy; R4.5 diagnoza), g3 1×FAIL (wyrażenie ewaluatora + komunikat „nie przeszedł weryfikacji” przy anulowaniu — poprawka produktu: anulowanie w walidacji = anulowanie) |
| OUT-RES-01 | **PASS** wg kryteriów 12.1 (z zastrzeżeniem L-117) | `perf-results/task017s/res-1/summary.json`, `decode-memory.json` |

Koszt walidacji (`res-1`, NVENC, synteza; pojedyncze przebiegi, bez median — informacja, nie ocena wydajności):
| Film | Eksport łącznie | Kodowanie (faza) | Walidacja (`export-verify`) | Szczyt pamięci drzewa | GPU | Odzyskanie |
|---|---|---|---|---|---|---|
| 10 s, 5 ścieżek audio | 5,0 s | < 1 s | 0,38 s | 452 MiB | Video Encode nieuchwycone przy 200 ms | brak procesów po ≈ 1 s |
| 300 s, 3 ścieżki audio | 27,1 s | ≈ 16 s | 4,7 s (w tym ≈ 2,5 s rozruch, skan i weryfikacja struktury) | 495 MiB | Video Encode do 99,9 %, Video Decode 0 % | brak procesów po ≈ 1 s |
Pamięć procesu dekodującego walidację (25 ms, `decode-memory.json`): 86,7 MiB (10 s), 81,2 MiB (30 s), 110,2 MiB (300 s) — plateau, bez wzrostu z długością. Walidacja ≈ 1/6 czasu kodowania filmu 300 s.

### 12.3 Co zmieniono w produkcie (Task 017-S)
`editor::exact::{decode_count, remux_mp4}` (+ `decode_check_args` z `-progress`, `-fps_mode:v passthrough`), `export.rs` (przepisanie MP4, walidacja przez dekodowanie, start audio, ponowny pomiar rozmiaru, postęp `Validating{permille}`), `verify_exact.rs`, `save.rs` (zapis szybki: dekodowanie = pakiety), `edit_core::savesafe` (anulowanie w walidacji = `Cancelled`), `mf-edittool export-verify`, okno: „Otwórz klip” przy otwartym filmie, pytanie o niezapisane zmiany, „Otwórz wynik”, procent walidacji. Skrypty: `task017s-verify-controls.ps1`, `task017s-fast-diag.ps1`, `task017s-mp4-variants.ps1`, `measure-task017s-ui.ps1`, `measure-task017s-resources.ps1`, `measure-task017s-decode-memory.ps1`.

### 12.4 Bramki i budżet Task 017-S
| Kontrola | Wynik |
|---|---|
| `quality full -Strict` (pierwszy przebieg na drzewie po zmianach) | 17 PASS, **1 FAIL (Q-19: kolizja wielkości liter zmiennej `$Films`/`$films` w dwóch nowych skryptach pomiarowych)**, 2 N/A — naprawione (zmiana nazwy zmiennej), pomiary tych dwóch skryptów powtórzone w nowej generacji `task017s-g6` (decode-memory 86,8 / 81,8 / 109,9 MiB; zapis szybki: te same wyniki, otwarty GOP odrzucony); Q-07/Q-10 570 testów PASS, clippy bez ostrzeżeń, Q-11/Q-12/Q-13/Q-14/Q-20 PASS |
| `test-gates` (testy negatywne bramek, 829 s) | **87/87 PASS** (`perf-results/task017s/test-gates.json`; zawiera testy strażnika zasobów po zmianie pustego stdin) |
| Pełny `quality full -Strict` na drzewie końcowym (przed ostatnimi zmianami wyłącznie dokumentacji) | **PASS=18 FAIL=0 BLOCKED=0 NOT RUN=0 N/A=2** (269 s; Q-16/Q-18 poza trybem `full`) |
| L-102 | pozostaje OTWARTE; w tym zadaniu nie zaobserwowano niestabilnego testu (nie wyłączano ani nie osłabiano żadnego testu) |
| Zgoda na l105 1200 s (L-112) | `perf-results/task017/budget/limits.json` (pole `approved`: „l105 900 s … owner consent … +300 s = 1200, limits.before-mp4-extension.json”) oraz odpowiedź właściciela „Tak, +300 s l105” w sesji Task 017-R; nie założono ani naruszenia, ani zgody bez dowodu |

Budżet Task 017-S (zatwierdzony: 75 min = 4500 s: sync 300, integralność+zasoby 1200, UI 600, kompilacje+bramki 2400; rejestr `perf-results/task017s/budget`, bez przenoszenia czasu między kategoriami, historyczny budżet Task 017/017-R nietknięty): sync 2 s; integralność 949 s (w tym 600 s zaksięgowane jako **zawieszone** — `verify-controls-2`, zob. `time-classes.json`; 17 + 21 + 42 + … s diagnostyk, pomiar kosztu, regresja MP4); UI 316 s (przebiegi g2 110 s, g3 97 s, g5 100 s, samokontrola uruchomienia 9 s); kompilacje i bramki 1376 s przed końcowym Strict. Zawieszone 600 s (nieustalona przyczyna; polecenie uruchomione w tle z otwartym stdin) i historyczne 300 s oczekiwania na stdin z Task 017-R są teraz widoczne jako klasa `hung`; polecenia strzeżone dostają pusty stdin.

## 13. Task 017-T — kontrola przedpublikacyjna (audio, klatki), miniatury, waveformy

### 13.1 Kryteria PUB-AUD-R / PUB-OUT-R (zarejestrowane PRZED pomiarami; nie zmieniane po zobaczeniu wyników)
**Kontrakt (kod: `edit-core/src/exact.rs`, `editor/src/exact.rs` linia filtra audio):** audio segmentu jest cięte na tym samym przedziale co obraz, w zegarze źródła (`atrim`), `asetpts=PTS-a0`, `aresample=async=1:first_pts=0` (WYPEŁNIA ciszą początek ścieżki, która zaczyna się później), `apad`, `atrim=end_pts=długość segmentu`. Zatem: (1) **strumień** każdej ścieżki zaczyna się w chwili obrazu (cisza jawna), (2) **rzeczywisty sygnał** późnej ścieżki zaczyna się w `max(0, offset − początek segmentu)` względem początku segmentu w wyniku, (3) przy łączeniu zakresów offsety stosują się do każdego segmentu osobno. Rozróżniane wielkości: początek strumienia (PTS pierwszego pakietu), PTS pakietu, początek rzeczywistego sygnału po dekodowaniu. Nie wolno normalizować ścieżek do wspólnego początku.
**Źródło:** `film5min.mp4` (30 fps, 3 ścieżki 440/880/1320 Hz, sygnał od 0/500/1500 ms; numer klatki wypalony w obrazie), `film_offset.mp4` (obraz od 400 ms, ścieżki 0/1500 ms). Dane syntetyczne.
**Wielkości i tolerancje (uzasadnienie: ramka AAC 1024 próbek = 21,3 ms przy 48 kHz; połowa ramki = 10,7 ms; przesunięcie wycofanego D-093 = 21–23 ms ≈ jedna ramka, więc musi być WIDOCZNE):**
- początek sygnału tonu (okno Goertzla 10 ms, krok 1 ms, próg 50 % poziomu ustalonego, punkt = środek okna) względem planu: **|błąd| ≤ 12 ms**;
- cisza przed początkiem późnej ścieżki (od 60 ms po początku segmentu do 30 ms przed początkiem sygnału): amplituda tonu < 10 % poziomu;
- sygnał ciągły do końca segmentu (ostatnie 100 ms: amplituda ≥ 50 % poziomu tam, gdzie źródło ma ton); brak przerw w tonie > 10 ms;
- długość zdekodowanego audio względem czasu obrazu: **≤ 30 ms**;
- początek strumienia audio względem pierwszego obrazu (ffprobe, `start_time`): raportowany; kandydat na zaostrzenie walidatora produkcyjnego z 50 ms do < połowy ramki kodeka — decyzja po pomiarze, z uzasadnieniem w D-097;
- miks: każdy ton wykrywany Goertzlem na swojej częstotliwości z tymi samymi tolerancjami; brak audio: plik bez strumieni audio i bez błędów dekodera.
**Przypadki (kod `exact-save` i `export`; MP4/H.264):** A1 `0-5000` (naturalne offsety); A2 `1000-5000` (cięcie po początku 2. ścieżki, 3. zaczyna się 500 ms po początku wyniku); A3 `200-400` (dwie późne ścieżki puste); A4 `0-2000`+`10000-12000` (rozłączne, offsety w 1. segmencie); A5 `1000-2500`+`3000-4000`; A6 eksport osobne ścieżki / miks / brak audio dla A4; A7 `film_offset.mp4` `1000-3000`+`10000-12000` (obraz od 400 ms, ścieżka 1500 ms).
**Kontrole negatywne (muszą zostać wykryte przez pomiar sygnału):** K1 audio opóźnione o 22 ms (`-itsoffset`, odpowiednik skutku D-093), K2 audio opóźnione o 300 ms, K3 późna ścieżka znormalizowana do wspólnego początku (ton od 0 zamiast od 1500 ms), K4 wariant `-use_editlist 0` pliku dobrego. Dla każdej kontroli zapisuję też werdykt walidatora produkcyjnego (`mf-edittool export-verify`), niezależnie od wyniku pomiaru sygnału.
**PUB-OUT-R (obraz):** identyfikatory klatek wypalone w obrazie, odczytane z DEKODOWANYCH klatek, są dokładnie listą oczekiwaną z planu (kolejność prezentacji, brak pominięć i powtórzeń); czas prezentacji każdej zdekodowanej klatki = plan ±1 ms; czas końca (ostatnia klatka + jej okres) = długość obrazu planu ±2 ms; ostatnia klatka zakresu obecna. Komunikaty dekodera: klasyfikowane (błąd danych / ostrzeżenie diagnostyczne bez wpływu); odmowa pozostaje domyślną polityką, gdy nie można potwierdzić integralności.
**Ograniczenie dowodu:** identyfikatory klatek na materiale kontrolowanym są niezależnym dowodem regresji, nie dowodem treści obrazu dowolnego filmu.

### 13.2 Wyniki PUB-AUD-R / PUB-OUT-R (generacja `task017t-g1`, zamrożone pliki binarne; `perf-results/task017t/pub-g1/summary.json`)
- **Przypadki A1–A7 (9 przebiegów, `exact-save` i `export`, MP4/H.264): 9/9 PASS.** Początek sygnału każdego tonu względem planu: 0 / 0 / −1 ms (440/880/1320 Hz; miks: 0 / 3 / 1 ms) — kryterium ≤ 12 ms; cisza przed późnym tonem, ciągłość na złączeniach rozłącznych zakresów i na końcu segmentu, brak przerw w tonie; długość audio względem obrazu +10,7…+17,3 ms (kryterium ≤ 30 ms; dopełnienie AAC); brak audio: plik bez strumieni audio i bez komunikatów dekodera. Start STRUMIENIA każdej ścieżki = pierwszy obraz (ffprobe 0,0 ms; pakiet pierwszy −21,3 ms = przycięty priming).
- **PUB-OUT-R (obraz):** identyfikatory klatek z DEKODOWANYCH obrazów = lista z planu we wszystkich 9 przebiegach (150, 120, 6, 120, 75, 120, 120, 120, 120 obrazów); czasy prezentacji = plan, najgorszy błąd 0,0 ms (kryterium 1 ms); rozpiętość obrazu = plan (5,0 / 4,0 / 0,2 / 4,0 / 2,5 / 4,0 s); ostatnia klatka każdego zakresu obecna. Pozostaje zastrzeżenie L-118(4).
- **Wykryta regresja walidatora (przed poprawką, `perf-results/task017t/pub-dev-3`, `pub-dev-5`):** produkcyjne `export-verify` PRZYJMOWAŁO plik z audio o +22 ms i o +300 ms (strumień startujący 278 ms po obrazie) — sprawdzenie startu audio istniało tylko w ścieżce plików z konwersją (L-118, D-097). Pomiar sygnału wykrywał oba (błędy +21 / +299 ms).
- **Historia poprawki:** pierwsza wersja (symetryczne ±10 ms) odrzuciła WSZYSTKIE dobre pliki (`pub-dev-6`: „audio track 1 starts −21 ms”), bo pierwszy pakiet AAC w MP4 jest oznaczony −1024 próbki (przycięty priming) — zachowane jako historia; poprawna semantyka: oczekiwany start = −priming ± 5 ms (D-097). Testy jednostkowe `verify_exact::tests` (3).
- **Kontrole negatywne po poprawce (`pub-g1`):** K0 (dobry plik) czysty i przyjęty; K1 (+22 ms) wykryta pomiarem (+21/+20 ms) i ODRZUCONA przez walidator produkcyjny (start 0 ms = nieprzycięty priming); K2 (+300 ms) wykryta i odrzucona (start 278 ms); K3 (późna ścieżka znormalizowana do wspólnego początku) wykryta pomiarem tonów, walidator produkcyjny ją PRZYJMUJE (granica dowodu, L-118); K4 (`-use_editlist 0`) wykryta pomiarem (−79 ms) i odrzucona przez walidator (obraz od 100 ms).
- **Regresja MP4/MKV na zmienionym walidatorze (`regression-task017t-g1`):** 14/14 przypadków PASS (HEVC/MKV z konwersją FPS, VFR, zapis dokładny, H.264/MP4 miks i osobne ścieżki, 209/210 obrazów), 3/3 kontrole negatywne wykryte.
- **Budżet kategorii „integralność” (600 s):** wykorzystane 511 s (przebiegi deweloperskie 328 s + oficjalne 183 s), w tym nieudany (3 s, błędna ścieżka skryptu) przebieg `regression-official-g1`.
