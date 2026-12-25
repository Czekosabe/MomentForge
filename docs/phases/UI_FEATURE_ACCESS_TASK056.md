# Task 056 — zachowanie wszystkich funkcji przy zmianie wyglądu (raport fazy)

**Status: kandydat lokalny, NIEOPUBLIKOWANY** (D-109/PUBLICATION: bez publikacji zakresu z niezakończoną bramką L-351). Decyzja właściciela i rejestr: [D-315](../DECISIONS.md), [docs/feature-access/](../feature-access/README.md), procedura [UI_CHANGE_REVIEW](../procedures/UI_CHANGE_REVIEW.md). Wersja odniesienia: niezależna kopia Git commita `0b98c3e`; kandydat 052–055 = bieżące drzewo.

## 1. Odpowiedź: co po zmianie wyglądu zniknęło lub przestało działać, co przywróciłem i gdzie to teraz znaleźć?

Z 81 numerowanych funkcji (i 152 podpunktów listy właściciela + 5 funkcji znalezionych w kodzie) **żadna nie została usunięta** — wszystkie mają wiersz w rejestrze i drogę od ekranu Start. Pięć podpunktów było po 055 **niedostępnych lub działało błędnie** w normalnym uruchomieniu; wszystkie naprawiono do dotychczasowych kontrolerów i potwierdzono testem drzewa widoków:

| Luka | Co się działo po 055 | Naprawa | Gdzie to teraz jest | Dowód |
|---|---|---|---|---|
| GAP-1 (N-05c) | Zatrzymanie trwającego nagrywania było tylko na ekranie Nagrywanie; po przejściu na Start/Bibliotekę nagrywanie szło bez widocznego Stopu | chip stanu i „Zatrzymaj” na pasku nawigacji | każdy ekran → pasek u góry → „Zatrzymaj” | `the_nav_bar_shows_a_running_recording_and_its_stop_from_every_screen` (kod), `recording_screen_with_fictional_windows` |
| GAP-2 (P-03c) | Odtwarzanie klipu trwało na ukrytej Bibliotece po zmianie ekranu | przejście z Biblioteki pauzuje wideo | Biblioteka → Podgląd → Odtwarzaj; po zmianie ekranu pauza | `player_open_reveal_controls_and_leaving_the_library` (pauza); sam dźwięk NOT RUN |
| GAP-3 (O-10b) | Ctrl+A / Esc na Starcie zaznaczały ukryte klipy Biblioteki | skróty tylko na ekranie Biblioteka | Biblioteka → Ctrl+A / Esc, przycisk „Zaznacz załadowane” | `organization_views_collections_tags_selection_notes` |
| GAP-4 (E-01c, X-11b) | W czasie edycji karty były martwe, a zapis w toku przypinał ekran | tylko otwarcie edytora wymusza Bibliotekę; chip „Edycja klipu — wróć” / „Zapis edycji w toku” | pasek nawigacji → chip | `editor_entry_and_leaving_it_for_other_screens`, `the_nav_bar_leads_back_to_an_edit_that_is_open_or_saving` |
| GAP-5 (R-03a) | Tarcza Start miała jedno pole — brakowało drugiego, niezależnego czasu (długość zapisanego klipu) | dwa opisane pola: historia / długość klipu; tarcza pokazuje dostępną historię, przycisk — żądaną długość | Start → tarcza → „Historia” i „Zapis”; Instant Replay → Szczegóły | `instant_replay_lengths_on_start_and_in_details`, `instant_replay_simulated_buffer_two_lengths_on_the_start_button` |

Dodatkowo (usterki znalezione przez dowód, nie wiersze listy): menu „Tag…” i „Kolekcja…” zamykały się po kliknięciu w pole nazwy, więc nowego tagu/kolekcji nie dało się utworzyć myszą (GAP-6, usterka **sprzed** 052; naprawione `CloseOnClickOutside`); lista okien/monitorów na ekranie Nagrywanie miała ok. 64 pt wysokości (naprawione); znak „▶” na kartach bez miniatury był pustym kwadratem (rysowany trójkąt).

**Funkcje o nieznanym wyniku (NOT RUN, wprost):** edytor poza wejściem i testami kodu (E-03a, E-06a, E-08a, E-10a, E-13a — wymagają `mf-mediahelper.exe` i dekodowalnego klipu, których test w pamięci nie ma); eksport i kolejka (X-02a…X-12a — jw., plus FFmpeg); odtwarzanie (P-03a, P-04a, P-06a, P-03c dźwięk); drzewo folderów (B-05a/b), obserwacja folderów (B-07a/b), widoki zapisane (O-03a/b), odtworzenie po restarcie (O-04b), niedostępny/uszkodzony klip (P-01d), pozostałe podpunkty z kolumną „Dowód = none”. Każdy ma w rejestrze powód i punkt wznowienia (§6).

**Odziedziczone ograniczenia i elementy makiety bez zachowania produktu** (osobno, nie są utratą funkcji): patrz §5 (L-352…L-355) i [KNOWN_ISSUES](../KNOWN_ISSUES.md).

## 2. Gdzie to teraz znaleźć (tabela dróg)

| Funkcja | Droga od ekranu Start |
|---|---|
| Czas historii (bufor Instant Replay) i długość zapisywanego klipu — **dwa niezależne** | Start → tarcza (lub odczyt „Dostępna historia”) → pole „Historia” i pole „Zapis”; Instant Replay → Szczegóły (presety i własna wartość) |
| Wyszukiwanie (nazwa i notatki) | Biblioteka → pasek: „Szukaj” + „szukaj w notatkach” |
| Grupowanie (gra, miesiąc, folder) | Biblioteka → pasek: „Grupuj” |
| Kolekcje ręczne i inteligentne, tagi, widoki zapisane | Biblioteka → lewy panel (rozwijany): Kolekcje ręczne, Zapisane widoki i inteligentne kolekcje, Tagi; prawy przycisk lub „Zmień nazwę / usuń wybraną…” |
| Operacje zbiorczo | Biblioteka → zaznaczenie (kafelki, Ctrl+A, „Zaznacz załadowane”) → pasek zaznaczenia: ulubione, tag, kolekcja, gra |
| Edycja (zakresy, audio, zapis) | Biblioteka → klip → „Edytuj zakresy…”; wejście też z chipu „Edycja klipu — wróć” |
| Odzyskiwanie przerwanej edycji / zapisu | Biblioteka → klip z nieukończoną edycją (widok „Nieukończone edycje”) |
| Ścieżki audio | Biblioteka → Podgląd → Ścieżki audio; Edytor → Ścieżki audio |
| Eksport z limitem rozmiaru | Edytor → Eksport → maksymalny rozmiar (blokada ponad limit) |
| Skróty klawiszowe | Ustawienia → Skróty klawiszowe |
| Język, O programie, dane aplikacji | Ustawienia → Język / O MomentForge; Biblioteka → Foldery → „Dodaj folder i dane aplikacji” |
| Nagrywanie ręczne: źródło, podgląd, Stop | karta „Nagrywanie”; Stop z każdego ekranu — pasek nawigacji |

## 3. Liczby (157 wierszy rejestru; wynik osobno od losu)

| Miara | Liczba |
|---|---|
| Wiersze rejestru (152 z listy właściciela + 5 Z-) | 157 |
| PASS — prawdziwy UI (drzewo widoków z danych fikcyjnych) | 87 |
| PASS — symulacja (zasymulowany bufor Instant Replay) | 2 |
| PASS — test kodu | 33 |
| FAIL | 0 |
| NOT RUN (brak testu: 33; test kodu #[ignore] kosztowny: 2) | 35 |
| Luki znalezione po 055 i naprawione (GAP-1…5) | 5 |
| Los: zachowano / przeniesiono / przywrócono / dodano | 139 / 7 / 6 / 5 |
| Brakujących (usuniętych bez decyzji) | 0 |

Test czułości (3 kontrolowane uszkodzenia, nie błąd kompilacji, każde przywrócone bajt w bajt, SHA256 zgodny): (1) usunięcie jedynego wejścia do edytora przy zachowanym kodzie → `editor_entry_and_leaving_it_for_other_screens` FAIL; (2) odłączenie kliknięcia „Pokaż w Eksploratorze” od polecenia → `player_open_reveal_controls_and_leaving_the_library` FAIL; (3) dwa niezależne czasy Replay zastąpione jednym → `instant_replay_lengths_on_start_and_in_details` FAIL („only the clip length changed”). Dziennik: `perf-results/task056/breakage/` (lokalnie).

## 4. Wygląd, kontrast, prywatność

* Wzorzec stylu: Start; jeden motyw (`theme.rs`), natywne Rust/egui, bez równoległego starego UI. Kontrast (test `the_theme_meets_the_contrast_goals_on_every_surface`, `perf-results/task056/results/contrast.psv`): tekst główny 14,45–17,64 (cel ≥ 7), tekst wtórny ≥ 8,52, akcent ≥ 7,76, sukces/ostrzeżenie/info ≥ 7,86, błąd ≥ 5,29 (cel ≥ 4,5); obrys kontrolki `BORDER_CONTROL` 3,76–4,28 (cel ≥ 3). **Wynik z pomiaru: obrys kontrolek w spoczynku miał 1,62:1 (FAIL celu 3:1)** — dodano `BORDER_CONTROL` i asercję; dekoracyjne separatory (`BORDER`) zostają jako element nieprzenoszący informacji.
* REQ-UX-THEME-01 wyklucza animacje: zachowano wariant statyczny; przejścia 120–180 ms **niewdrożone** (rozbieżność z poleceniem zapisana jako L-355; zmiana wymagałaby zmiany wymagania).
* Obrazy: własny rasteryzator CPU (`softrender.rs`) z siatek egui — bez okna, GPU i wywołań systemowych; źródła okien/monitorów/skrótów/Eksploratora/okna wyboru folderu są zastąpione fikcyjnymi **w czasie kompilacji testów** (`cfg(test)`); kompilacja produktowa ich nie zawiera. Bramka pochodzenia blokuje zapis obrazu z obcym identyfikatorem (test negatywny `an_image_of_a_screen_with_a_foreign_window_title_is_never_written`: PASS, plik nie powstał). Arkusz porównawczy: `D:\Miki\Programowanie\MomentForge\perf-results\task056\visual\sheet.html` (13 obrazów; lokalnie, poza Git). Panel „Szczegóły” pokazuje ścieżkę kontrolowanego folderu danych w katalogu projektu (bez profilu użytkownika).
* **Obrazy „przed”** (niezależna kopia 0b98c3e): NOT RUN (budżet; zapis w L-354). Widoki edytora i eksportu: NOT RUN (brak helpera/dekodowalnego klipu w teście w pamięci).
* Obraz symulowanego bufora jest oznaczony „SIMULATED”; obraz egui nie dowodzi widoczności osobnej warstwy DWM.
* Rozmiary 1000×640 i 1360×820, skala 100 % i 150 %, PL i EN: test `actions_stay_reachable_at_both_window_sizes_scales_and_languages` (PASS; zakres: drzwi do funkcji osiągalne, bez przycięć pod paskami). Znane: przy 1000×640 @150 % panel podglądu Biblioteki zagęszcza siatkę (L-353).

## 5. Zakres niewykonany i ograniczenia (rejestry)

* L-351 (czasowe testy P0 bramek) — OTWARTE; patrz §7. L-352 (zmiany po 055 — rejestr luk), L-353 (ograniczenia układu), L-354 (NOT RUN), L-355 (animacje) — [KNOWN_ISSUES](../KNOWN_ISSUES.md).
* Wyniki pomiarów Instant Replay (1 % low 47,1 → 41,3, spadki przy zapisie, dwa niespełnione cele 300 s) **nie zmieniły się** i pozostają otwarte; poprawa interfejsu nie jest poprawą wydajności; nie porównano kosztu z OBS/Moments.
* `INSTANT_REPLAY_RELEASED` i `LIVE_MONITOR_CAPTURE_RELEASED` = `false`.

## 6. Punkt wznowienia dla pozostałych wierszy NOT RUN

Następne zadanie (na polecenie): dostarczyć do testu drzewa widoków `mf-mediahelper.exe` obok pliku testowego i jeden mały, dekodowalny klip z generatora własnego (syntetyczny), by objąć edytor (E-03…E-13), zapis i eksport (X-02…X-12) oraz odtwarzanie (P-03…P-06); do tego obrazy „przed” z niezależnej kopii 0b98c3e (budowa osobnego drzewa).

## 7. L-351 (bramki) — stan

Bez ponawiania, bez poluzowania i bez wyciszania; oba FAIL P0 z Task 052–055 zachowane. W tej sesji:

* **Autosave** (`autosave::tests::continuous_changes_are_still_written_within_the_maximum_period`, próg `MAX_UNSAVED + 600 ms` bez zmian): wydzielono czystą funkcję `due_at(first, last)` używaną przez wątek zapisu i dodano deterministyczny test reguły bez zegara `the_due_time_never_passes_the_maximum_period_whatever_the_offers` (wchodzi do Q-07/Q-10). Test czasowy zapisuje osobno: oferta→decyzja, oferta→koniec zapisu, oferta→odczyt i odstęp koniec zapisu→odczyt (`MF_PHASE_LOG`). Przebieg bez obciążenia: 3000 / 3002 / 3015 / **13 ms** — hipoteza „czas pierwszej obserwacji zależy od wybudzenia wątku czytającego” **niezweryfikowana pod obciążeniem** (NOT RUN: nie uruchamiano sztucznego obciążenia). PASS w izolacji nie tłumaczy wcześniejszego FAIL.
* **recording-core** — trzy testy: `a_live_source_can_end_the_recording_early_and_the_file_has_exactly_that_length`, `a_source_at_the_output_rate_never_gets_a_warm_up_picture_in_slot_1`, `a_stamped_source_at_the_output_rate_loses_no_picture_in_spite_of_jitter_and_repeated_deliveries`. Klasyfikacja asercji: **poprawność** (bez zależności od zegara ściany) — `assert_clean`, liczba zapisanych obrazów 90, bilans dostaw (`every delivery is accounted for`), kolejność indeksów, brak pominięć poza policzonymi (`missing ≤ superseded`), brak obrazów po końcu źródła; **zależne od czasu** — okno `20..=75` obrazów w teście wczesnego końca, `ready + 50 ms ≥ arm_ms`, `end ≥ ready + 1500 ms`, `warmup_discarded > 0` / `warmup_carried == 0` (zależą od chwili nadejścia obrazów względem otwarcia kodera), `frames_identical_merged > 0` i brak przerzedzeń przy jitterze (zależą od przerw wątku rejestratora). Deterministyczny odpowiednik harmonogramu trzeciego testu istnieje w `pipeline::tests` (dowód 0 przerzedzonych obrazów bez przerwy wątku). **Nie zmieniono** żadnej asercji ani limitu; podział pliku testowego i przeniesienie części czasowej do Q-22 (te same progi i profile) — NIEWYKONANE w tej sesji (budżet), zapisane w L-351 jako następny krok.

## 8. Rejestr (wynik osobno od losu)

Legenda dróg: [README rejestru](../feature-access/README.md). „Los” i „wynik” to dwie osobne rzeczy; wynik pochodzi z przebiegu testów 2026-12-21 (`cargo test -p library-app`, 190 PASS / 7 `#[ignore]`; `cargo test -p library --test scanner`).

| ID | Funkcja | Warunek | Droga w bazie | Stan po 055 | Droga od Startu | Los | Dowód | Wynik |
|---|---|---|---|---|---|---|---|---|
| B-01a | Dodanie folderu oknem systemowym | zawsze | Biblioteka → Foldery → Dodaj | OK | LIB/F → Dodaj folder i dane aplikacji → Wybierz folder… | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-01b | Dodanie wpisanej ścieżki (Dodaj i skanuj) | zawsze | Biblioteka → Foldery → Dodaj | OK | LIB/F → Dodaj folder i dane aplikacji → pole ścieżki → Dodaj i skanuj | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-01c | Tryb z podfolderami | zawsze | Biblioteka → Foldery → Dodaj | OK | LIB/F → Dodaj… → Z podfolderami (włączone) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-01d | Tryb bez podfolderów (zmiana trybu zmienia zakres) | zawsze | Biblioteka → Foldery → Dodaj | OK | LIB/F → Dodaj… → Z podfolderami (wyłączone) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-01e | Anulowanie okna nic nie dodaje | zawsze | Biblioteka → Foldery → Dodaj | OK | LIB/F → Wybierz folder… → Anuluj | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-01f | Blokada kolizji z katalogiem bufora | gdy istnieje bufor Instant Replay | Biblioteka → Foldery → Dodaj | OK | LIB/F → Dodaj… (ścieżka bufora) | zachowano | code:the_controller_drives_the_real_engine_from_the_button_to_a_finished_clip | NOT RUN |
| B-02a | Skan konkretnego folderu (Skanuj), liczniki | zawsze | Biblioteka → Foldery → Skanuj | OK | LIB/F → Skanuj przy folderze | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-02b | Postęp, błąd i anulowanie skanu | w trakcie skanu | Biblioteka → Foldery → Skanuj | OK | LIB/F → Skanuj | zachowano | code:cancel_stops_early_saves_progress_and_a_later_scan_finishes | PASS |
| B-02c | Ponowne indeksowanie tych samych plików bez duplikatów | zawsze | Biblioteka → Foldery → Skanuj | OK | LIB/F → Skanuj (dwukrotnie) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-03a | Usunięcie z biblioteki wymaga potwierdzenia | zawsze | Biblioteka → Foldery → Usuń z biblioteki | OK | LIB/F → Usuń z biblioteki → potwierdź | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-03b | Pliki oryginalne zostają po usunięciu z indeksu | zawsze | Biblioteka → Foldery → Usuń z biblioteki | OK | LIB/F → Usuń z biblioteki | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-04a | Pokaż wszystkie foldery | zawsze | Biblioteka → Foldery | OK | LIB/F → Wszystkie foldery | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-04b | Jeden folder przyciskiem „tylko” | ≥ 2 foldery | Biblioteka → Foldery | OK | LIB/F → tylko | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-04c | Kilka folderów (pola wyboru) | ≥ 2 foldery | Biblioteka → Foldery | OK | LIB/F → pola wyboru | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-04d | Żaden folder daje pusty wynik | zawsze | Biblioteka → Foldery | OK | LIB/F → Wybrane foldery (bez zaznaczeń) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-04e | Zaznacz i odznacz wszystkie | zawsze | Biblioteka → Foldery | OK | LIB/F → Wszystkie foldery / Wybrane foldery | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-05a | Drzewo folderów: rozwinięcie zagnieżdżonego katalogu | folder z podkatalogami | Biblioteka → Drzewo folderów | OK | LIB/F → strzałka przy folderze | zachowano | none | NOT RUN |
| B-05b | Wybór podkatalogu | folder z podkatalogami | Biblioteka → Drzewo folderów | OK | LIB/F → podkatalog | zachowano | none | NOT RUN |
| B-05c | Liczniki klipów w drzewie | folder z podkatalogami | Biblioteka → Drzewo folderów | OK | LIB/F | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-05d | Z podfolderami lub tylko poziom bieżący | folder z podkatalogami | Biblioteka → Drzewo folderów | OK | LIB/F → Z podfolderami | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-06a | Odśwież wszystkie foldery (Cmd::ScanAll) | zawsze | Biblioteka → Odśwież | OK | LIB/TOP → Odśwież (mf.nav.refresh) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-07a | Włączenie i wyłączenie obserwacji folderów | obserwator uruchomiony (nie --no-watch) | Biblioteka → Obserwacja folderów | OK | LIB/TOP → pole „obserwuj” (mf.nav.watch) | zachowano | none | NOT RUN |
| B-07b | Nowy plik w obserwowanym folderze aktualizuje listę | obserwator uruchomiony | Biblioteka → Obserwacja folderów | OK | LIB/TOP → mf.nav.watch | zachowano | code:lib_watch_01 | NOT RUN |
| B-08a | Lokalizacja danych aplikacji widoczna | zawsze | Ustawienia → Dane aplikacji | OK | LIB/F → Dodaj folder i dane aplikacji → Dane aplikacji | przeniesiono | tree:library_folders_add_scan_remove | PASS |
| B-08b | Wyczyść miniatury z dysku, wpisy zostają | zawsze | Ustawienia → Dane aplikacji | OK | LIB/F → Wyczyść miniatury z dysku | przeniesiono | tree:library_folders_add_scan_remove | PASS |
| B-09a | Szukanie w nazwach klipów | zawsze | Biblioteka → Szukaj | OK | LIB/TOP → Szukaj (mf.nav.search) | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-09b | Przełącznik przeszukiwania notatek | zawsze | Biblioteka → Szukaj | OK | LIB/TOP → szukaj w notatkach | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-09c | Słowo występujące tylko w treści notatki | notatka istnieje | Biblioteka → Szukaj | OK | LIB/TOP → szukaj w notatkach + LIB/PV → Notatka | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| B-10a | Sortowanie: data nagrania | zawsze | Biblioteka → Sortowanie | OK | LIB/TOP → Sortuj | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-10b | Sortowanie: modyfikacja, nazwa, gra, rozmiar, długość, rozdzielczość, FPS, kodek | zawsze | Biblioteka → Sortowanie | OK | LIB/TOP → Sortuj (lista kluczy) | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-10c | Oba kierunki sortowania | zawsze | Biblioteka → Sortowanie | OK | LIB/TOP → malejąco | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-11a | Grupowanie: brak | zawsze | Biblioteka → Grupowanie | OK | LIB/TOP → Grupuj: brak | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-11b | Grupowanie: gra, miesiąc, folder | zawsze | Biblioteka → Grupowanie | OK | LIB/TOP → Grupuj | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-11c | Zwijanie i rozwijanie grupy, liczba elementów | zawsze | Biblioteka → Grupowanie | OK | LIB → nagłówek grupy | zachowano | code:group_layout_counts_every_clip_once_and_skips_collapsed_rows | PASS |
| B-11d | Nieznana gra i data | zawsze | Biblioteka → Grupowanie | OK | LIB/TOP → Grupuj: gra | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-12a | Układ: siatka | zawsze | Biblioteka → Układ | OK | LIB/TOP → Siatka | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-12b | Układ: lista | zawsze | Biblioteka → Układ | OK | LIB/TOP → Lista | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-12c | Przewijanie dalszych stron i ładowanie widocznych kart (limity pamięci) | duża biblioteka | Biblioteka → Układ | OK | LIB → przewijanie | zachowano | none | NOT RUN |
| B-13a | Filtr gry, w tym „Bez gry” | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry → Gra | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-13b | Minimalny rozmiar | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry → Min. rozmiar | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-13c | Data: dowolna, 7 dni, 30 dni, rok | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry → Data | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-13d | Tylko dostępne | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry → dostępne | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-13e | Tylko ulubione | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry → ulubione | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-13f | Połączenie filtrów, licznik i czyszczenie | zawsze | Biblioteka → Filtry | OK | LIB/TOP → Filtry (licznik w przycisku) → Wyczyść | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-14a | Pusta baza mówi dlaczego | biblioteka bez folderów | Biblioteka → Brak wyników | OK | LIB (bez folderów) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-14b | Niespełnione filtry/wyszukiwanie: powrót bez utraty danych | zawsze | Biblioteka → Brak wyników | OK | LIB → Wyczyść wyszukiwanie i filtry | zachowano | tree:library_top_bar_search_sort_group_layout_filters | PASS |
| B-14c | Brak wybranych folderów | zawsze | Biblioteka → Brak wyników | OK | LIB/F → Wybrane foldery (bez zaznaczeń) | zachowano | tree:library_folders_add_scan_remove | PASS |
| B-14d | Pusta kolekcja i błędna reguła | kolekcja / reguła | Biblioteka → Brak wyników | OK | LIB/V, LIB/F kolekcje | zachowano | none | NOT RUN |
| O-01a | Widoki: wszystkie klipy, ulubione | zawsze | Biblioteka → Widoki | OK | LIB/V → Wszystkie klipy, Ulubione | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-01b | Widoki: ostatnio dodane, ostatnie 7 dni, duże pliki, w limicie, nieukończone edycje | zawsze | Biblioteka → Widoki | OK | LIB/V | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-01c | Data dodania inna niż data nagrania | zawsze | Biblioteka → Widoki | OK | LIB/V → Ostatnio dodane | zachowano | none | NOT RUN |
| O-02a | Próg dużych plików (MiB) | zawsze | Biblioteka → Progi rozmiaru | OK | LIB/V → Duże od | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-02b | Maksymalny rozmiar (MiB) | zawsze | Biblioteka → Progi rozmiaru | OK | LIB/V → Limit rozmiaru | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-03a | Zapis bieżącego widoku | zawsze | Biblioteka → Zapisane widoki | OK | LIB/V → Zapisane widoki → Zapisz bieżący widok | zachowano | none | NOT RUN |
| O-03b | Zastosowanie, przemianowanie, nadpisanie, usunięcie z potwierdzeniem | zapisany widok | Biblioteka → Zapisane widoki | OK | LIB/V → Zapisane widoki | zachowano | none | NOT RUN |
| O-04a | Powrót do ostatniego widoku po przejściu na Start | zawsze | Biblioteka → Powrót | OK | LIB → Start → LIB | przeniesiono | tree:screens_keep_state_and_nothing_starts_by_switching | PASS |
| O-04b | Odtworzenie konfiguracji po restarcie | zapisane w bazie | Biblioteka → Powrót | OK | restart → LIB | zachowano | none | NOT RUN |
| O-05a | Kolekcje ręczne: utworzenie | zawsze | Biblioteka → Kolekcje ręczne | OK | LIB/F → Kolekcje ręczne → pole nazwy → Utwórz | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-05b | Otwarcie, przemianowanie, usunięcie po potwierdzeniu | kolekcja istnieje | Biblioteka → Kolekcje ręczne | OK | LIB/F → Kolekcje ręczne | zachowano | none | NOT RUN |
| O-05c | Dostęp z menu kontekstowego | kolekcja istnieje | Biblioteka → Kolekcje ręczne | OK | prawy przycisk na kolekcji | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-06a | Tagi: utworzenie i wybór | zawsze | Biblioteka → Tagi | OK | LIB/PV → Szczegóły → tag; LIB/F → Tagi | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-06b | Przemianowanie i usunięcie po potwierdzeniu, ostrzeżenie o widokach | tag istnieje | Biblioteka → Tagi | OK | LIB/F → Tagi → prawy przycisk | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-07a | Inteligentne kolekcje: otwarcie edytora reguł | zawsze | Biblioteka → Inteligentne kolekcje | OK | LIB/V → + Nowa inteligentna kolekcja… | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-07b | Liczenie przed zapisem, zapis, edycja, usunięcie reguły | zawsze | Biblioteka → Inteligentne kolekcje | OK | okno reguł | zachowano | code:a_draft_round_trips_through_the_typed_rule | PASS |
| O-08a | Pola i operatory warunków, walidacja | zawsze | Inteligentne kolekcje → Warunki | OK | okno reguł | zachowano | code:missing_values_are_reported_in_words_and_the_limits_apply | PASS |
| O-09a | Grupy I/LUB/NIE, usuwanie warunków i grup | zawsze | Inteligentne kolekcje → Grupy | OK | okno reguł | zachowano | code:a_rule_nested_deeper_than_the_editor_is_not_flattened | PASS |
| O-10a | Zaznaczanie klik, Ctrl+klik, Shift+klik | Biblioteka | Biblioteka → Zaznaczanie | OK | LIB → klik na karcie | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-10b | Ctrl+A i Esc tylko na Bibliotece (nie na ukrytych ekranach) | Biblioteka | Biblioteka → Zaznaczanie | GAP-3 (Ctrl+A na Starcie zaznaczał ukryte klipy) | LIB → Ctrl+A / Esc | przywrócono | tree:screens_keep_state_and_nothing_starts_by_switching | PASS |
| O-10c | Limit 5000, grupy zwinięte, fokus w polu tekstowym | zawsze | Biblioteka → Zaznaczanie | OK | LIB | zachowano | none | NOT RUN |
| O-11a | Pasek zaznaczenia: ulubione i tagi | zaznaczone klipy | Biblioteka → Pasek zaznaczenia | OK | LIB → zaznacz → pasek | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-11b | Kolekcje, przypisanie gry grupie, wyczyszczenie zaznaczenia | zaznaczone klipy | Biblioteka → Pasek zaznaczenia | OK | LIB → zaznacz → pasek | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-12a | Szczegóły klipu: tagi, kolekcje, ulubione, gra | klip wybrany | Klip → Szczegóły | OK | LIB/PV → szczegóły | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-13a | Notatka: zapis automatyczny i właściwy klip po zmianie wyboru | klip wybrany | Klip → Notatka | OK | LIB/PV → Notatka | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| O-13b | Notatka po restarcie | zapisana | Klip → Notatka | OK | restart | zachowano | code:a_note_is_flushed_for_the_old_clip_before_the_new_one_is_selected | PASS |
| P-01a | Otwarcie klipu przyciskiem „Otwórz klip” | klip wybrany | Biblioteka → Klip | OK | LIB → klip → Otwórz klip | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-01b | Otwarcie dwuklikiem | klip dostępny | Biblioteka → Klip | OK | LIB → dwuklik na karcie | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-01c | Otwarcie z ostatnich klipów na Starcie | klip w bibliotece | Biblioteka → Klip | OK (nowa droga) | Start → karta „Ostatnie klipy” | dodano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-01d | Pusty stan, niedostępny plik, uszkodzony klip | zawsze | Biblioteka → Klip | OK | LIB/PV | zachowano | none | NOT RUN |
| P-02a | Pokaż w Eksploratorze (konkretny plik, bez zmian) | klip wybrany | Klip → Pokaż w Eksploratorze | OK | LIB/PV → Pokaż w Eksploratorze | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-02b | Pokaż w Eksploratorze z karty na Starcie | klip w bibliotece | — | OK (nowa droga) | Start → karta → menu | dodano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-03a | Odtwarzaj, wstrzymaj, wznów | klip otwarty | Odtwarzacz → Sterowanie | OK | LIB/PV → Odtwarzaj/Wstrzymaj | zachowano | none | NOT RUN |
| P-03b | Stop i Zamknij (osobne zachowania) | klip otwarty | Odtwarzacz → Sterowanie | OK | LIB/PV → Stop, Zamknij | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-03c | Zmiana ekranu nie zostawia dźwięku bez sterowania | odtwarzanie trwa | — | GAP-2 (odtwarzanie trwało na ukrytej Bibliotece) | LIB → Start | przywrócono | none | NOT RUN |
| P-04a | Pasek czasu: przeciągnięcie, dokładny skok, czas i długość | klip otwarty | Odtwarzacz → Pasek czasu | OK | LIB/PV → pasek | zachowano | none | NOT RUN |
| P-05a | Warunkowy tryb HEVC (FFmpeg) | katalog FFmpeg wskazany | Odtwarzacz → Dekoder | OK | LIB/PV → Tryb eksperymentalny FFmpeg (HEVC) | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-06a | Głośność i wyciszenie globalne i na ścieżkę | klip z dźwiękiem | Odtwarzacz → Dźwięk | OK | LIB/PV → Dźwięk | zachowano | none | NOT RUN |
| P-07a | Informacje o klipie (ścieżka, rozmiar, kodek, FPS, daty, stan) | klip wybrany | Klip → Informacje | OK | LIB/PV → informacje | zachowano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |
| P-08a | Zmiana klipu przy niezapisanych zmianach: Zostań, Esc, odrzuć | edytor z zmianami | Zmiana klipu podczas edycji | OK | LIB/PV → inny klip; Start → karta | zachowano | none | NOT RUN |
| E-01a | Otwarcie edytora zakresów | katalog FFmpeg wskazany, klip dostępny | Klip → Edytuj zakresy | OK | LIB/PV → Edytuj zakresy… | zachowano | tree:editor_entry_and_leaving_it_for_other_screens | PASS |
| E-01b | Komunikat o brakującej zależności | brak katalogu FFmpeg | Klip → Edytuj zakresy | OK | LIB/PV → Edytuj zakresy… (nieaktywne z powodem) | zachowano | tree:editor_entry_and_leaving_it_for_other_screens | PASS |
| E-01c | Wyjście z edytora na inny ekran nie przerywa edycji | edytor otwarty | — | GAP-4 (zakładki były martwe podczas edycji) | Edytor → Start/Nagrywanie → chip „Edycja klipu — wróć” | przywrócono | code:the_nav_bar_leads_back_to_an_edit_that_is_open_or_saving | PASS |
| E-02a | Transport: spacja, krok o klatkę, sekunda | edytor otwarty | Edytor → Transport | OK | Edytor | zachowano | code:the_view_never_leaves_the_clip_and_zoom_keeps_the_anchor | PASS |
| E-03a | Oś czasu: miniatury, przebiegi | edytor otwarty | Edytor → Oś czasu | OK | Edytor | zachowano | none | NOT RUN |
| E-04a | Gesty: kliknięcie, zaznaczenie, rysowanie, krawędzie, anulowanie | edytor otwarty | Edytor → Gesty | OK | Edytor | zachowano | code:a_new_range_drag_is_ordered_clamped_to_the_free_gap_and_ignores_tiny_drags | PASS |
| E-05a | Skala osi: kółko, zoom, przesuwanie, PageUp/Down, Home | edytor otwarty | Edytor → Skala osi | OK | Edytor | zachowano | code:the_view_never_leaves_the_clip_and_zoom_keeps_the_anchor | PASS |
| E-06a | Wiele zakresów, A, I/O, Delete, usuń wszystkie, łączny czas | edytor otwarty | Edytor → Zakresy | OK | Edytor | zachowano | none | NOT RUN |
| E-07a | Dokładne granice: sekundy i zegar z ms | edytor otwarty | Edytor → Dokładne granice | OK | Edytor | zachowano | code:exact_time_entry_parses_every_documented_form_without_rounding | PASS |
| E-08a | Cofnij/ponów: przyciski, Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z | edytor otwarty | Edytor → Historia zmian | OK | Edytor | zachowano | none | NOT RUN |
| E-09a | Odsłuch: mute, solo, głośność | edytor otwarty | Edytor → Odsłuch | OK | Edytor | zachowano | code:solo_silences_every_other_track_in_the_preview_only | PASS |
| E-10a | Audio wyniku: dołącz, głośność, ostrzeżenie o ponownym kodowaniu | edytor otwarty | Edytor → Audio wyniku | OK | Edytor | zachowano | none | NOT RUN |
| E-11a | Wznowienie projektu po ponownym otwarciu | zapisany projekt | Edytor → Wznowienie | OK | Edytor | zachowano | code:a_burst_of_offers_becomes_one_write_with_the_newest_content | PASS |
| E-12a | Nieukończone edycje: wznów, odłóż, odrzuć po potwierdzeniu | zapisany projekt | Biblioteka → Nieukończone edycje | OK | LIB/V → Nieukończone edycje; LIB/PV → lista | zachowano | tree:editor_entry_and_leaving_it_for_other_screens | PASS |
| E-13a | Przerwany zapis: pozostaw/ukryj albo usuń własne pliki | pliki po przerwanym zapisie | Biblioteka → Przerwany zapis | OK | LIB/PV → Przerwany zapis | zachowano | none | NOT RUN |
| X-01a | Zapis: jeden połączony klip lub osobno numerowane | edytor z zakresami | Edytor → Zapis | OK | Edytor → Zapis | zachowano | code:output_names_are_distinct_and_numbered | PASS |
| X-02a | Zapis szybki: granice w zakresie / w środku, różnice przed zgodą | edytor z zakresami | Zapis szybki → Granice | OK | Edytor → Zapis | zachowano | none | NOT RUN |
| X-03a | Zapis dokładny: NVIDIA lub Media Foundation, jakość 12–32 | edytor z zakresami | Zapis dokładny | OK | Edytor → Zapis dokładny | zachowano | none | NOT RUN |
| X-04a | Nazwa i cel zapisu, bez nadpisywania | edytor z zakresami | Zapis → Nazwa i cel | OK | Edytor → Zapis | zachowano | code:output_names_are_distinct_and_numbered | PASS |
| X-05a | Eksport: presety, parametry własne, MP4/MKV, H.264/HEVC | edytor z zakresami | Eksport → Ustawienia | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| X-06a | Eksport: rozdzielczość i FPS bez zwiększania | edytor z zakresami | Eksport → Obraz | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| X-07a | Eksport: profile jakości i bitrate | edytor z zakresami | Eksport → Jakość | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| X-08a | Eksport: maksymalny rozmiar, blokada publikacji ponad limit | edytor z zakresami | Eksport → Maksymalny rozmiar | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| X-09a | Eksport: ścieżki audio, miks, brak, bitrate AAC | edytor z zakresami | Eksport → Audio | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| X-10a | Potwierdzenie zapisu: lista plików, anulowanie, kolejka | edytor z zakresami | Zapis → Potwierdzenie | OK | Edytor → Zapis | zachowano | none | NOT RUN |
| X-11a | Postęp, anulowanie, weryfikacja, wynik | zapis trwa | Zapis → Postęp i wynik | OK | Edytor | zachowano | none | NOT RUN |
| X-11b | Zapis trwa przy zmianie ekranu: poll działa, chip wraca do edytora | zapis trwa | — | GAP-4 | chip „Zapis edycji w toku — wróć” | przywrócono | code:the_nav_bar_leads_back_to_an_edit_that_is_open_or_saving | PASS |
| X-12a | Kolejka eksportu: dodaj, anuluj, wyczyść, zmiana źródła | kolejka | Eksport → Kolejka | OK | Edytor → Eksport | zachowano | none | NOT RUN |
| N-01a | Wejście na ekran Nagrywanie z nawigacji bez samoczynnego startu | zawsze | Nagrywanie → Źródło | przeniesiono (okno → ekran) | Start → Nagrywanie | przeniesiono | tree:recording_screen_with_fictional_windows | PASS |
| N-01b | Przełączenie okno / monitor i odświeżenie właściwej listy | zawsze | Nagrywanie → Źródło | OK | REC → Okno, Monitor, Odśwież | zachowano | tree:recording_screen_with_fictional_windows | PASS |
| N-02a | Lista okien: podobne nazwy, powody niedostępności, odróżnienie procesu | źródło fikcyjne | Nagrywanie → Okno | OK | REC → lista okien | zachowano | tree:recording_screen_with_fictional_windows | PASS |
| N-02b | Pusta lista i utrata tożsamości | zawsze | Nagrywanie → Okno | OK | REC | zachowano | code:a_source_that_returns_during_the_preparation_does_not_make_the_session_recording | PASS |
| N-03a | Miniatura wybranego okna (mf.rec.preview), ukrycie pod menu | okno wybrane | Nagrywanie → Podgląd | OK | REC → wybór okna | zachowano | code:an_open_popup_hides_it | PASS |
| N-04a | Monitory: lista metadanych, odświeżenie, powód blokady | symulowana topologia | Nagrywanie → Monitor | OK | REC → Monitor | zachowano | tree:recording_screen_with_fictional_windows | PASS |
| N-05a | Start tylko po wyborze źródła; przycisk i skrót tą samą kontrolą | zawsze | Nagrywanie → Start i Stop | OK | REC → Start nagrywania | zachowano | tree:recording_screen_with_fictional_windows | PASS |
| N-05b | Odmowa przy braku lub zmianie źródła, bez przełączania na inne | zawsze | Nagrywanie → Start i Stop | OK | REC → Start (źródło zniknęło) | zachowano | code:the_hotkey_uses_the_button_contract_refuses_without_a_choice_and_ignores_bursts | PASS |
| N-05c | Zatrzymanie z każdego ekranu (chip „Zatrzymaj”) | nagrywanie trwa | Nagrywanie → Stop | GAP-1 (Stop tylko na ekranie Nagrywanie) | dowolny ekran → pasek → Zatrzymaj | przywrócono | code:the_nav_bar_shows_a_running_recording_and_its_stop_from_every_screen | PASS |
| N-06a | Anulowanie przed gotowością, utrata i powrót źródła, błąd kodera | nagrywanie trwa | Nagrywanie → Stany i błędy | OK | REC | zachowano | code:a_stop_before_the_time_axis_is_a_cancelled_start_not_a_finished_recording | PASS |
| N-07a | Szczegóły: zakres audio, wyjaśnienia stanu, komunikaty workera | zawsze | Nagrywanie → Szczegóły | OK | REC → Szczegóły | zachowano | tree:recording_screen_with_fictional_windows | PASS |
| R-01a | Szczegóły Instant Replay ze Startu także przy blokadzie | zawsze | Start → Instant Replay → Szczegóły | OK | Start → chip / Ustawienia → Instant Replay | zachowano | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-01b | Zwykła wersja zachowuje komunikat o niedostępności i blokadę akcji | build bez Instant Replay | Start → Instant Replay | OK | Start | zachowano | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-02a | Długość historii: 11 presetów 15 s–60 min | zawsze | Instant Replay → Długość historii | OK | Start → tarcza → Historia; Szczegóły | zachowano | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-02b | Własna liczba sekund, Zastosuj, walidacja | zawsze | Instant Replay → Długość historii | OK | Szczegóły → własna wartość | zachowano | tree:instant_replay_simulated_buffer_two_lengths_on_the_start_button | PASS |
| R-03a | Długość klipu oddzielnie od historii (preset) | zawsze | Instant Replay → Długość klipu | OK (nowa droga Start) | Start → tarcza → Zapis; Szczegóły | przywrócono | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-03b | Własna długość klipu (47 s), przycisk odzwierciedla długość | zawsze | Instant Replay → Długość klipu | OK | Szczegóły → własna wartość klipu | zachowano | tree:instant_replay_simulated_buffer_two_lengths_on_the_start_button | PASS |
| R-04a | Zmiana historii poniżej długości zapisu ogranicza zapis i mówi o tym | zawsze | Instant Replay → Trwałość | OK | Start → tarcza | zachowano | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-04b | Trwałość po ponownym uruchomieniu | zapisane ustawienia | Instant Replay → Trwałość | OK | restart | zachowano | code:settings_are_written_atomically_a_newer_file_is_kept_and_a_damaged_one_is_replaced | PASS |
| R-05a | Ostrzeżenia: ustawienia uszkodzone, nieobsługiwane, nieczytelne | zawsze | Instant Replay → Ostrzeżenia | OK | Szczegóły | zachowano | code:settings_are_written_atomically_a_newer_file_is_kept_and_a_damaged_one_is_replaced | PASS |
| R-06a | Stan: źródło, historia, bufor, ścieżki, liczba zapisów | zawsze | Instant Replay → Stan | OK | Szczegóły | zachowano | code:every_state_is_shown_with_stable_ids_in_both_languages | PASS |
| R-07a | Włącz, wyłącz, zapisz: przycisk i skrót, kontrolowany cel | kontrolowany backend | Instant Replay → Włącz i zapisz | OK | Start → przycisk główny | zachowano | code:the_button_and_the_hotkey_share_one_contract_through_the_panel | PASS |
| R-07b | W zwykłej wersji: blokada akcji | build bez Instant Replay | Instant Replay → Włącz i zapisz | OK | Start | zachowano | tree:instant_replay_lengths_on_start_and_in_details | PASS |
| R-08a | Wynik: pełny i krótszy klip, anulowanie, błąd, rzeczywisty czas | po zapisie | Instant Replay → Wynik | OK | Start → ostatni zapis | zachowano | code:the_last_save_is_said_plainly_a_shorter_clip_is_never_shown_as_full | PASS |
| U-01a | Włącznik wszystkich skrótów | zawsze | Ustawienia → Skróty | OK | Ustawienia → Skróty klawiszowe → mf.hk.master | przeniesiono | tree:from_start_every_screen_and_every_window_has_its_door | PASS |
| U-01b | Osobny włącznik dla każdej akcji, stan po restarcie | zawsze | Ustawienia → Skróty | OK | Ustawienia → Skróty | zachowano | code:the_master_switch_keeps_assignments_and_individual_switches | PASS |
| U-02a | Zmiana kombinacji, błędy i konflikty, anulowanie | zawsze | Skróty → Zmień | OK | Ustawienia → Skróty → Zmień | zachowano | code:a_refused_change_keeps_the_previous_combination_and_says_so | PASS |
| U-03a | Status: rejestracja, konflikty, usługa, przywrócenie domyślnych | zawsze | Skróty → Status | OK | Ustawienia → Skróty | zachowano | code:registration_releases_and_reports_real_failures | PASS |
| U-04a | Dostępność akcji: nagrywanie, bufor, zapis klipu, mikrofon | zawsze | Skróty → Dostępność akcji | OK | Ustawienia → Skróty | zachowano | code:instant_replay_actions_join_the_configuration_only_when_released | PASS |
| U-05a | Język: automatyczny, polski, angielski, bieżący | zawsze | Ustawienia → Język | OK | Ustawienia → Język | przeniesiono | tree:from_start_every_screen_and_every_window_has_its_door | PASS |
| U-05b | Zmiana języka nie resetuje stanu ani ekranu | zawsze | Ustawienia → Język | OK | Ustawienia → Język → wybór | zachowano | tree:screens_keep_state_and_nothing_starts_by_switching | PASS |
| U-05c | Drzwi aplikacji osiągalne w 1000×640 i 1360×820, skala 100% i 150%, PL i EN | zawsze | Okno 1000×640 / 1360×820 | brak sprawdzenia | Start, Biblioteka, Nagrywanie, Ustawienia + sterowanie ekranów | zachowano | tree:actions_stay_reachable_at_both_window_sizes_scales_and_languages | PASS |
| U-05d | Widoki wymagane przez zadanie 056 renderują się z danych fikcyjnych (Start, Biblioteka, wybór źródła, ustawienia, szczegóły Instant Replay) | zawsze | — | brak obrazu | arkusz perf-results/task056/visual/sheet.html | dodano | tree:render_the_required_views_from_fictional_data | PASS |
| U-06a | Pomoc → O MomentForge przez menu | zawsze | Pomoc → O MomentForge | przeniesiono | Ustawienia → O MomentForge | przeniesiono | tree:from_start_every_screen_and_every_window_has_its_door | PASS |
| U-06b | F1 otwiera, Esc zamyka bez innej akcji | zawsze | Pomoc → O MomentForge | OK | F1, Esc | zachowano | tree:from_start_every_screen_and_every_window_has_its_door | PASS |
| U-06c | Kopiowanie adresu, zwalnianie tekstury | zawsze | Pomoc → O MomentForge | OK | O MomentForge | zachowano | code:toggle_opens_and_closes_and_reports_the_state | PASS |
| Z-01a | Zaznacz załadowane (przycisk obok licznika, Ctrl+A) | klipy na liście | Biblioteka → pasek stanu | OK | LIB → Zaznacz załadowane | zachowano | tree:organization_views_collections_tags_selection_notes | PASS |
| Z-02a | Anuluj skanowanie (przycisk przy trwającym skanie) | skan trwa | Biblioteka → pasek stanu | OK | LIB → Anuluj skanowanie | zachowano | code:cancel_stops_early_saves_progress_and_a_later_scan_finishes | PASS |
| Z-03a | Informacja o dekoderze (backend) pod przyciskami podglądu | klip otwarty | Biblioteka → Podgląd | OK | LIB/PV | zachowano | none | NOT RUN |
| Z-04a | Chip nawigacji: stan nagrywania, Zatrzymaj, powrót do edycji | nagrywanie/edycja trwa | brak (nowa funkcja) | dodano w 056 | pasek nawigacji na każdym ekranie | dodano | code:the_nav_bar_shows_a_running_recording_and_its_stop_from_every_screen | PASS |
| Z-05a | Menu karty ostatniego klipu na Starcie (Otwórz w Bibliotece, Pokaż w folderze) | klip w bibliotece | brak (nowa funkcja) | OK | Start → karta → ⋯ | dodano | tree:player_open_reveal_controls_and_leaving_the_library | PASS |

## 9. Bramki i koszt

Jeden łańcuch końcowy na zamkniętym drzewie (bez ponowień; dowody lokalne `perf-results/task056/final/`):

| Krok | Wynik |
|---|---|
| Prywatność zakresu (`check-publication.ps1 -Action Check -Phase PreCommit`, P11) | PASS (82 pliki); P04 (cudzy folder `assets/projekt wyglądu/` poza zakresem, nie mój), P13/P14/P15 — FAIL/oczekiwane przed publikacją (dowód Strict i autoryzacja nie istnieją) |
| `quality.ps1 -Mode quick` | **PASS** 14 / 0 (Q-07 1419 testów, Q-22 4 testy czasowe); wcześniejszy przebieg: Q-06 FAIL (clippy, 5 uwag w nowym kodzie testowym) → poprawione, przebieg powyżej na poprawionym drzewie |
| `check-docs -Mode All` (CommitDelta 0 — commit nie powstał, deklarowane 46) | PASS |
| `test-publication.ps1` | **PASS** 101 przypadków, 0 niezgodnych |
| `test-gates.ps1` (jedna próba) | **FAIL** 166/167. P0 (bramka quick na nietkniętej kopii) = FAIL z **dwóch nowych przyczyn**: (a) Q-07: mój test `recording_screen_with_fictional_windows` wymagał `tools/ffmpeg-lgpl` (ignorowanego przez Git, nieobecnego w czystej kopii) → defekt testu, **poprawiony** (ścieżki wskazują istniejący plik/folder programu testowego; w czystej kopii NIE sprawdzone ponownie); (b) Q-22: `view_changes_on_50000_records_meet_the_time_limit` — sortowanie „Resolution” 1171,6 ms przy limicie 400 ms (obciążenie maszyny średnio 11 %, max 26 %, 2 przestoje) — **limit przekroczony, FAIL zachowany** (L-357); test niezmieniony w tym zadaniu. Przypadki L-351 (autosave, recording-core) tym razem przeszły w P0 Q-07 |
| `quality.ps1 -Mode full -Strict` | **NOT RUN** (wymaga PASS test-gates) |
| Publikacja | **NOT RUN** — commit 47 nieutworzony, nic nie wypchnięte |

Poprawka testu (a) została wykonana **po** łańcuchu; dalszych prób nie wykonywano (limit: jeden łańcuch). Drzewo po tej poprawce i po dokumentacji końcowej nie ma dowodu Strict.

Koszt (księga `perf-results/task056/budget/`): księga `work` pokazuje 8 505,7 s, bo do niej trafił także czas przebiegów bramek (pierwszy quick ok. 600 s, łańcuch końcowy: quick 579 s, test-publication 249 s, test-gates 1 377 s = ok. 2 205 s), który z natury należy do puli `final` (w `final` nic nie zaksięgowano; księga nie przenosi między kategoriami). Czas aktywnej pracy bez przebiegów bramek ≈ 5 700 s (pula 7 200 s); **suma zapisana w `work` przekracza limit — wymaga zgody właściciela jako sprawa klasyfikacji** (żadnych kolejnych kosztownych operacji nie uruchomiono). Uruchomienia FFmpeg/ffprobe: 0 bezpośrednich w 056 (bramki uruchomiły własne testy). Eksperyment opcjonalny (BGRA vs NV12): NOT RUN (budżet; po rozstrzygnięciu UI i L-351 — niespełnione).

## 10. Task 056B (2026-12-22) — dokończenie weryfikacji dostępu do funkcji i porównanie wyglądu

**Status: częściowy.** Publikacja i akceptacja pozostają otwarte (bez commita 47, bez pusha, bez wydania; `INSTANT_REPLAY_RELEASED=false`, `LIVE_MONITOR_CAPTURE_RELEASED=false`). Tabela §8 przedstawia stan PO 055 (wyniki sprzed 056B); aktualny dowód każdego wiersza jest w `docs/feature-access/register.psv` (kolumna „Dowód”) i w [TASK056B-przejscia.md](../feature-access/TASK056B-przejscia.md).

**Wznowienie i czas.** HEAD `0b98c3e`, 0 w indeksie; `mf-store Verify chk-task056-end-20261221` PASS (797 plików), `DiffLive` identyczne; migawka wznowienia `chk-task056b-resume-20261222`. 82 pliki (kontrola prywatności) a 80 wpisów Git: 76 plików + 4 zwinięte katalogi nieśledzone (8 plików), po odjęciu 2 obcych plików `assets/projekt wyglądu/` = 82 = plik zakresu. Reklasyfikacja czasu: S = 2829,9 s (cztery rozłączne przedziały bramek 056: quick 622,9 + quick 579,5 + test-publication 249,1 + test-gates 1378,5; bez przedziałów bez zdarzeń granicznych), work 8505,7 → 5675,8, final 0 → 2829,9, suma bez zmian; dwa rekordy korekty (wzorzec D-289a), księga sprzed zmiany w `perf-results/task056/budget/ledger-before-056B.*`. Uruchomienia FFmpeg/ffprobe w 056B: 0 (limit 60 nowych / 160 łącznie).

**L-354 (dostęp użytkownika).** Zamrożone 157 wierszy bez zmian listy. Start: UI 87 + symulacja 2 + kod 33 + NOT RUN 35. Teraz: UI 100, kod 33, NOT RUN 24. Nowe dowody (testy w `tree_tests.rs`, dane fikcyjne): B-05a/b (rozwinięcie i wybór zagnieżdżonego katalogu, liczniki wyniku), O-03a/b (zapis, zastosowanie, zmiana nazwy, nadpisanie, usunięcie z potwierdzeniem widoku), O-04b (restart na tych samych danych przywraca ostatni widok i układ; zapis „ostatniego widoku” jest odroczony o 500 ms — test czeka tak jak zamknięcie okna), B-07a (obserwacja: nowy plik pojawia się bez „Odśwież”, po wyłączeniu nie pojawia się), B-12c (700 klipów, przewijanie, pamięć podręczna stron ≤ 24), B-14d (pusta kolekcja; „błędna reguła” NIE objęta), O-05b, O-01c (dwie daty: „Ostatnio dodane” a „Ostatnie 7 dni”), P-01d (brakujący plik: znacznik w indeksie, komunikat; uszkodzony plik: wpis na liście i odmowa z powodem). Podczas pracy wykryto i poprawiono dwie własne słabości testów (asercja warunkowa i oczekiwanie już spełnione przed zmianą), obie przechodziły pozornie. Nie zbudowano scenariusza T2 (klip dekodowalny, helper z projektu, FFmpeg): E-*, X-*, P-03a/c, P-04a, P-06a, P-08a, Z-03a, E-13a zostają NOT RUN z konkretną przeszkodą w pliku przejść. Dwa testy `#[ignore]`: B-07b — uruchomiony celowo (`watch_r`, syntetyczna próbka 798 B w katalogu dowodów): R01–R06 PASS, kontrola R00 FAIL w pełnym przebiegu (indeks 0 plików na starcie) i PASS w osobnym przebiegu — przyczyna niewyjaśniona, wiersz zostaje NOT RUN; B-01f (rzeczywisty FFmpeg/NVENC, kompilacja release) — nie uruchomiony.
Pięć luk a sześć wierszy „przywrócono”: GAP-1→N-05c, GAP-2→P-03c, GAP-3→O-10b, GAP-4→E-01c i X-11b, GAP-5→R-03a (GAP-4 dotyczy dwóch wierszy). Dowód: N-05c, E-01c, X-11b — kod; P-03c — NOT RUN; O-10b, R-03a — UI (bez zmian z 056). Czy lekka kontrola UI wykryje zgubioną ścieżkę, gdy kontroler zostaje na miejscu: NIE sprawdzono doświadczalnie (brak budżetu); z konstrukcji obejmuje tylko wiersze z dowodem `tree:`, a 33 wiersze „kod” nie mają takiej kontroli (stąd lista wymaganych ścieżek w pliku przejść). Bazowa lista ID nie została wygenerowana z bieżącego UI ani zmieniona.

**Wygląd.** Pakiet: `perf-results/task056/visual/MomentForge_056_porownanie.pdf` (lokalnie, poza Git; 13 obrazów wygenerowanych ponownie z bieżącego kodu, mapa „funkcja → gdzie kliknąć → dowód”; sprawdzono tytuł/metadane, brak skryptów i adresów sieciowych w źródle HTML, otwiera się z kopii poza katalogiem dowodów). Brak obrazów „starej wersji”: 0b98c3e nie ma ekranu Start ani izolacji danych (fikcyjnych dostawców, folderu, schowka, bramki pochodzenia), więc uruchomienie do obrazów wymagałoby zmian w bazie lub prywatnych danych; opis z kodu w PDF. Znaleziono: ścieżka dysku z katalogu użytkownika w panelu szczegółów obrazu biblioteki (L-359, naprawione: `redact_absolute_paths` + test); obserwacje układu L-358 (przycięty panel Podglądu przy 1000×640/150%, lista Historia/Zapis zasłania zakładkę, dwa przyciski „Utwórz”, rozbieżność „ciepły/chłodny grafit”). Brak obrazów odtwarzacza, miksera, edytora, eksportu i kolejki (NOT RUN).

**L-356.** Świeża kopia bez `.git`, `tools/`, `perf-results/`, `target/`, bez ffmpeg w PATH: `recording_screen_with_fictional_windows` PASS (exit 0, 1 passed); rekord `claim` z ostatniej instrukcji testu istnieje w kopii. Pełny test z helperem: NOT RUN. **L-357.** Zob. KNOWN_ISSUES: 1171,6 ms nie odtworzono (p95 111–117 ms przy 50 000 rekordów), przyczyna nieustalona, otwarte; plany SQLite; test `page_order` (mutacja → FAIL); utrata dowodów P0 potwierdzona i naprawiona w skryptach (EV-1/EV-2; EV-2 odtworzony ręcznie PASS; `test-gates` w całości nie uruchomiony). **L-351.** Fazy: decyzja 3000 ms, zapis +3…24 ms, obserwacja 3–10 ms (bez obciążenia) i 34–86 ms (pod obciążeniem własnych procesów); test nie przeniesiony do Q-22.

**Bramki.** Uruchomione: `cargo clippy -p library -p library-app --all-targets --locked -- -D warnings` PASS, `cargo fmt`, testy drzewa i rejestru (`app::tree_tests`, `feature_access`), `check-docs -Mode All` PASS, `check-ps-scripts` PASS dla zmienionych skryptów. NIE uruchomiono: pełnego łańcucha (privacy, quick, test-publication, test-gates, Strict) — warunek „L-354 rozstrzygnięte” niespełniony (24 NOT RUN), więc łańcuch wstrzymano zgodnie z poleceniem; brak ponowień. Plik zakresu publikacji (`perf-results/publication/task052-056.scope.json`) nie został uzupełniony o nowe pliki (`page_order.rs`, `TASK056B-przejscia.md`; `l357_diag.rs` świadomie poza zakresem 057, L-363) — uzupełnione przy zamknięciu kandydata w Tasku 057.

**Recenzja niezależna (tylko do odczytu; ścieżki użytkownika, prywatność obrazów, kopia czysta, zmiany bramek) — wnioski i co z nimi zrobiono:** (1) B-12c: asercja limitu stron nie może zawieść (700 klipów = 6 stron) — wiersz opisano w rejestrze jako dowód przewijania i ładowania, a NIE limitu pamięci. (2) B-07a: obserwacja jest domyślnie włączona — test najpierw wyłącza, potem włącza polem (oba kierunki). (3) O-03b/O-04b: stan przed restartem różni się teraz od każdego zapisanego widoku (katalog `sub`), a zastosowanie nadpisanego widoku zmienia 3→4 klipy. (4) N-04a/N-01b: asercja „monitor” była zawsze prawdziwa (przełącznik trybu) — teraz wymaga pozycji `mf.rec.monitor-item.*`. (5) P-01d: dokładna liczba wpisów i niepusty komunikat. (6) Mapa w PDF oznacza wiersze częściowe („CZĘŚCIOWO”). (7) Poprawiono `finally` przypadku EV-2 (przywraca poprzednią wartość zmiennej). Po poprawkach: `app::tree_tests` + `feature_access` = 21 PASS. **Niepoprawione/otwarte:** kopia czysta L-356 została wykonana przed ostatnimi zmianami plików (treść testu L-356 w kopii jest identyczna z bieżącą; bieżące pliki nie były testowane w czystej kopii); przypadki EV-1/EV-2 nie były uruchomione w pełnym `test-gates` (EV-2 tylko ręcznie); `perf-results/gate-evidence-p0/<znacznik>` nie jest czyszczony; `feature_access` sprawdza obecność literału id w pliku testów, nie powiązanie z nazwą testu z rejestru; redakcja ścieżek nie obejmuje ścieżek UNC; nie zweryfikowano ruchu sieciowego headless Edge przy tworzeniu PDF (źródło HTML bez skryptów i adresów).

## 11. Task 056C (2026-12-22) — galeria interfejsu i sprawdzenie pełnej obsługi klipu (D-318, L-358/L-359/L-360)

**Galeria.** `docs/ui-review/README.md` + 19 obrazów PNG z własnego renderu interfejsu na danych fikcyjnych (generatory `gallery_views_from_fictional_data` i `t2_gallery_player_mixer_and_editor_views`; zmniejszone bezstratnie do ≤ 400 KB). Publikowana osobno, jako dokumentacja, z czystej kopii `origin/main` (kod 052–056 nie jest w zakresie) wg [UI_CHANGE_REVIEW](../procedures/UI_CHANGE_REVIEW.md#galeria-interfejsu-na-githubie-056c-obowiązuje-przy-każdej-zmianie-wyglądu). Niezależny przegląd prywatności i zgodności obrazów (zapisane pliki, pełny rozmiar): brak blokad; poprawiono opisy, które obiecywały więcej niż widać (lista okien Nagrywania, wynik zapisu, mikser, Esc), i uzupełniono „Znane braki”.

**T2 z prawdziwym `mf-mediahelper.exe` i wygenerowanym klipem** (testy `#[ignore]`, uruchamiane `perf-results/task056/c/run-t2.ps1`, bez zmiennych FAIL): (1) odtwarzacz — odtwarzanie, przewijanie, pauza, wyciszenie całości i jednej ścieżki, głośność ścieżki, pauza po opuszczeniu Biblioteki (P-03a, P-03c, P-04a, Z-03a PASS; P-06a CZĘŚCIOWO: brak kontrolowanego odbiornika dźwięku, głośność globalna suwakiem nie objęta); (2) edytor — dwa zakresy 0–2 s i 4–6 s, wyłączenie ścieżki 3, powrót przez chip, zapis szybki, plik zweryfikowany ffprobe (ok. 4 s, 2 ścieżki audio, 1 wideo, oryginał nietknięty) (E-01c, E-06a, E-07a, E-10a; E-06a i E-10a CZĘŚCIOWO wg wiersza rejestru); (3) zapis w toku → Start → chip → powrót → zakończenie, drugi zapis anulowany bez pliku częściowego (X-11b). **Usterka produktu znaleziona i naprawiona:** wpisany czas zakresu był gubiony (L-360).

**Układ (L-358).** Rozmiar fizyczny ≠ punkty egui (1000×640 @150 % = 667×427 pkt). Naprawione: tarcza (zmniejszana), podgląd Biblioteki (składany pasek), lista Historia/Zapis (chipy, Esc), nazwy „Utwórz kolekcję/tag”, ekran Nagrywania w stylu Startu. Otwarte: poniżej 520 pkt tarcza znika; wersja EN Biblioteki w większości po polsku.

**Prywatność (L-359).** Bramka pochodzenia przebudowana (malowane teksty, tekstury, foldery, tytuły okien), neutralna etykieta ścieżek, testy negatywne (litera dysku, UNC, ścieżka rozszerzona, `file:`, profil, e-mail, tytuł spoza zbioru, obca tekstura i folder).

**Bilans rejestru (157 unikalnych identyfikatorów, bez podwójnego liczenia; z `register.psv`):** `tree:` 110 (w tym 2 SYMULOWANE: R-02b, R-03b; 4 z oznaczeniem CZĘŚCIOWO: P-04a, P-06a, E-06a, E-10a), `code:` 32, `none` (NOT RUN) 15: O-10c, P-08a, E-03a, E-08a, E-13a, X-02a, X-03a, X-05a, X-06a, X-07a, X-08a, X-09a, X-10a, X-11a, X-12a. Bilans 056B: 87 UI + 11 nowych = 98 UI, 2 symulowane, 33 kod, 24 NOT RUN → teraz 108 UI (w tym 4 częściowe) + 2 symulowane + 32 kod + 15 NOT RUN = 157. O-10b i R-03a: dowody z testów drzewa (historia 5 min i zapis 1 min na przycisku Startu; osobne czasy historii i zapisu) — zob. uruchomienie pełnego zestawu `app::`.

**Nie wykonano w 056C (z powodu budżetu, bez zmiany statusu):** próbne odłączenie wejścia w UI (NOT RUN), B-14d „błędna reguła”, B-12c >24 stron i limit pamięci (częściowe dowody 056B bez zmiany), B-07b (R00 FAIL zachowany; przyczyna nieustalona), B-01f w release, N-05c z prawdziwą sesją (zostaje `code:`), eksport z limitem rozmiaru i kolejka w T2, wiersze 15 NOT RUN wyżej.

**Publikacja galerii (L-361) i L-356.** Czysta kopia `origin/main`: quick PASS, check-docs PASS, test-publication PASS (101/0), test-gates próba 1 FAIL (mój błąd wywołania: bez `-CommitDelta 1`), próba 2 155/157 (N21, N56 NOT RUN — brak binariów release w świeżej kopii); Strict, Authorize, commit i push NOT RUN (pula końcowa 1215 s). Brak pushu, adres `main` galerii nie jest dowodem nowej wersji. L-356: czysta kopia bez `tools/` — PASS. Clippy `-D warnings` PASS; zestaw `library-app` 196 passed / 11 ignored / 0 failed (z pominięciem generatora galerii).

**Retrospektywa 056C (≤ 10 linii).** (1) Pierwszy kandydat na bramkę testową dostał zły parametr — przed uruchomieniem drogiego kroku czytać jego listę parametrów. (2) Czysta kopia nie ma `target/release`: kolejność łańcucha w czystej kopii to budowa release → test-gates → Strict; zapisać w PUBLICATION. (3) Budżet puli końcowej planować na dwa przebiegi test-gates. (4) Test z prawdziwym pomocnikiem znalazł usterkę produktu (utrata wpisanego czasu), której test z drzewa widoku nie wykrył. (5) Opisy w galerii trzeba porównywać z obrazem — niezależny przegląd znalazł siedem obietnic bez pokrycia. (6) Generator galerii kasuje poprzednie pliki: uruchamiać razem z T2.

## 12. Task 056D (2026-12-22) — dostarczenie galerii

Galeria opublikowana jako commit 47 (`398460aa51c5165c2d9925e1e2738ca646245375`, dokumentacja; zob. L-361 i D-319). Podpisy README skorygowane przed zamrożeniem (symulacja Instant Replay, menu ustawień nie jest pełnym widokiem, szybki zapis nie potwierdza eksportu z limitem ani kolejki). Wyniki: `test-gates` 167/167 PASS (1258,9 s), Strict 19 PASS + 2 N/A (644,9 s), hash drzewa = CommitHash, push zwykły, 20 plików zdalnych zgodnych. Wnioski: (1) w czystej kopii przed `test-gates` trzeba mieć release (5 binariów), próbkę `samples.csv` > 20 000 B, ffmpeg/ffprobe na PATH procesu i narzędzia Strict; (2) `gallery_links.py` wymaga zamiany odczytu binarnego `gh` (tryb raw) na JSON/base64.
