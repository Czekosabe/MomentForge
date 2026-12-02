# Phase 02-B — niezawodność biblioteki, optymalizacja pamięci miniatur i zgodność z rzeczywistymi danymi (Task 010)

> **Status dokumentu:** w toku (Task 010, lokalnie, **niepublikowane**; commit/publikacja wyłącznie po przeglądzie koordynatora i zgodzie właściciela — zgoda na publikację Task 009 tego nie obejmuje).
> Sekcja „Kryteria LIB (zarejestrowane)” poniżej została **zapisana przed finalnymi pomiarami**; jej skrót SHA-256 zapisuje runner `scripts/run-task010-measurements.ps1` przed pomiarem i sprawdza po nim. Reszta dokumentu (diagnoza, wyniki, wnioski) powstała po pomiarach.

## 1. Kryteria LIB (zarejestrowane)

Zasady: progi pochodzą z zadania właściciela (szczyt pamięci prywatnej < 800 MiB, powrót do ≤ stan początkowy + 128 MiB, brak niekontrolowanego wzrostu) albo są ustalone tu z góry; **nie zmieniamy ich po pomiarze** i nie zamieniamy historycznych FAIL (LIB-12, LIB-14 z Task 009) w PASS — LIB-12R i LIB-14R to nowe scenariusze. Przed rejestracją wykonano próby rozpoznawcze (diagnoza kosztu; wyniki w §3); progi dotyczące uchwytów i dryfu pamięci (64 MiB / 32 uchwyty) wybrano jako zaokrąglone wartości „plateau”, nie dopasowywano ich do wyników finalnych. Statusy: wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A. Zestaw 1000 wpisów = `mf-libtool make-real-library --n 1000` (twarde dowiązania do rzeczywistych plików korpusu Task 009); miniatury generowane dla wszystkich wierszy H.264 o stanie Complete, których plik istnieje (w zestawie testowym ok. 560 z 1000 wierszy; resztę stanowią placeholdery: HEVC/VP9, uszkodzone, nieobsługiwane; dokładna liczba zapisana w wyniku).

<!-- LIB-CRITERIA-BEGIN -->
| ID | Scenariusz | Kryterium zaliczenia |
|---|---|---|
| LIB-12R | ≥ 100 cykli otwarcia i zamknięcia klipu po rozgrzewce | `mf-library --memprofile cycles --workers 1 --cycles 110 --warmup 10`: wykonano ≥ 110 cykli (z rozgrzewką 120), `frames_presented` ≥ liczba cykli (każdy cykl naprawdę zdekodował i wyświetlił klatki); pamięć prywatna w każdym punkcie `cycle` i w `after_cycles_5s` ≤ wartość w `warmup_end` + 64 MiB; uchwyty w ostatnim punkcie `cycle` ≤ uchwyty w `warmup_end` + 32 |
| LIB-14R | Kilka przejść przewijania podczas generowania miniatur, cold i warm | `mf-library --bench scroll --scroll-passes 4` na zestawie 1000 wpisów: cold (pusty katalog miniatur) i warm (miniatury na dysku); każdy przebieg: kod wyjścia 0, 4 przejścia zakończone (nie „N/A”), pamięć prywatna po 4. przejściu ≤ 110 % wartości po 2., maksimum pamięci prywatnej ze wszystkich punktów pamięci < 800 MiB, pamięć prywatna w `idle_end` ≤ wartość w `first_page_shown` + 128 MiB |
| LIB-16 | Całkowita pamięć systemu miniatur (wszystkie procesy MomentForge, zewnętrzny próbnik co 250 ms) | `--memprofile cold --workers 1 --thumbs 1000`: szczyt sumy pamięci prywatnej drzewa procesów < 800 MiB; 0 niepowodzeń dekodowania; maksimum pamięci prywatnej w ostatniej trzeciej części czasu generowania ≤ maksimum z pierwszych dwóch trzecich + 256 MiB (brak niekontrolowanego wzrostu; 256 MiB pozwala na jednorazowy skok przy pierwszym klipie większej rozdzielczości); `--memprofile warm` (miniatury z dysku): szczyt ≤ 150 MiB i brak urządzenia D3D11 po stronie miniatur. Pamięć współdzielona nie jest sumowana do kolumny prywatnej (zob. skrypt); working set, uchwyty, wątki i VRAM raportowane bez progu |
| LIB-17 | Powrót do stanu początkowego po generowaniu | w przebiegu cold z LIB-16: pamięć prywatna po 10 s bezczynności przy żywych workerach (`settle_service_alive`, „+10 s”) oraz po zwolnieniu usługi (`after_drop_5s`) ≤ pamięć w `thumb_service_started` + 128 MiB; uchwyty i VRAM raportowane (bez progu; dryf uchwytów ocenia LIB-12R) |
| LIB-18 | Anulowanie / awaria / restart procesu pomocniczego | **N/A**, jeśli nie wprowadzono procesu pomocniczego (izolacja procesowa tylko gdy pomiary ją uzasadniają; decyzja i dane w §3). Awarie i anulowanie w procesie: testy `crates/library/tests/thumbs.rs` (pamięć błędów, anulowanie, ograniczona kolejka) muszą przejść |
| LIB-19 | Dane użytkownika przeżywają usunięcie/niedostępność folderu | testy `crates/library/tests/userdata.rs` (usunięcie i ponowne dodanie, niedostępny folder, nakładające się foldery, jawne czyszczenie osieroconych, brak pustych rekordów) wszystkie przechodzą |
| LIB-20 | Migracja schematu v1→v2, kopia WAL, przerwanie | testy `userdata.rs` i `storage.rs`: migracja z zachowaniem danych, migawka sprzed migracji, przerwana migracja (wycofana transakcja, następne otwarcie kończy), `SchemaTooNew`, kopia spójna z WAL, otwarcie po nagłym zakończeniu — wszystkie przechodzą |
| LIB-21 | Stabilna tożsamość klipu | testy `userdata.rs` i `identity.rs`: zmiana nazwy zachowuje dane, zastąpienie innym filmem pod tą samą ścieżką ich nie dziedziczy, kopia = ta sama treść, tymczasowa tożsamość pliku zapisywanego, odcisk czyta ≤ 128 KiB (nie cały plik), brak haszowania w wątku UI — wszystkie przechodzą |
| LIB-22 | Cache miniatur na dysku: limit 256 MiB, LRU, unieważnianie | testy `thumbs.rs` (limit bajtów, LRU, unieważnianie przy zmianie pliku, pozostałości po przerwanym zapisie) przechodzą; w przebiegu cold z LIB-16 `disk_cache_bytes` ≤ 256 MiB |
| LIB-23 | Cache: czyszczenie, błąd zapisu, zmniejszony limit | testy `thumbs.rs` (czyszczenie nie rusza danych użytkownika ani cudzych plików, nieudany zapis nie psuje stanu, zmniejszenie limitu przy otwarciu) przechodzą |
| LIB-24 | Rzeczywiste miniatury w oknie, czas do widocznych miniatur | w przebiegach LIB-14R: krok `seek_first_decodable` ustawił widok na klipie możliwym do zdekodowania (najnowsze wiersze zestawu to placeholdery, więc bez tego pomiar byłby pusty), krok `visible_thumbnails` zakończony bez przekroczenia czasu przy `visible_decodable_cards` > 0; czas do ustalenia widocznych miniatur: cold ≤ 10 s, warm ≤ 3 s; w cold zdekodowano > 0 miniatur (`thumbnail_work.generated`), w warm > 0 trafień z dysku (`disk_cache_hits`), 0 niepowodzeń. **Ocena wizualna (wygląd) — NOT RUN** (zrzut ekranu wymaga osobnej zgody) |
| LIB-25 | Pliki uszkodzone / zablokowane / mylące | testy `crates/library/tests/corrupt.rs` przechodzą (skan kończy się, każdy plik ma jawny stan i powód, uszkodzone nie są sondowane ponownie, zablokowany jest ponawiany, plik 3 GiB nie jest czytany w całości); jeden parser (`media_core::probe`) dla skanera, miniatur i odtwarzacza |
| LIB-26 | Integralność oryginałów | SHA-256 każdego pliku korpusu przed i po przebiegu identyczny; rozmiar i data modyfikacji 5 plików analizy LIB-27 niezmienione względem listingu sprzed analizy |
| LIB-27 | Analiza metadanych 5 klipów z biblioteki GG (tylko odczyt) | wynik sondy dla 5 klipów zapisany lokalnie (poza Git); publiczna dokumentacja zawiera wyłącznie zanonimizowane wyniki (kontrola: w śledzonych plikach brak prywatnych nazw plików i ścieżki biblioteki) |
<!-- LIB-CRITERIA-END -->

Skrót SHA-256 bloku kryteriów (zapisany przez runner przed pomiarem i po nim, identyczny): `40BF416EB7A43CDE984C53D9B55C20B2106D3EA6D37BE28700A4875603F46B21`.

## 2. Zakres, zgody i granice

Zadanie: Task 010 (Phase 02-B). Zgody właściciela (okno zgód): publikacja checkpointu Task 009 (wykonana, §3); lokalne syntetyczne media, okna interfejsu i kontrolowane procesy pomocnicze wraz z testami awarii; do 40 min aktywnych pomiarów, odczyt `LocalAppData` w kodzie (testy wyłącznie na izolowanych katalogach), migracje v1→v2 na własnych bazach testowych, natywne okno folderu przez istniejący crate `windows`; analiza metadanych klipów GG (do 10 min); później: wylistowanie i odczyt metadanych 5 klipów z własnej biblioteki GG (tylko odczyt). **Nie wykonano** (brak zgody lub poza zakresem): zrzutu ekranu okna (wymaga osobnej zgody; ocena wizualna **NOT RUN**), dekodowania obrazu i odtwarzania dźwięku klipów GG, indeksowania całej biblioteki GG, żadnych zmian w katalogach użytkownika, FFmpeg, odtwarzacza produkcyjnego, edytora wielofragmentowego, Export Engine, modułu nagrywania, Instant Replay, GitHub Actions.

**Zatrzymanie (stan w chwili zakończenia Task 010):** zmiany były lokalne i niezacommitowane do przeglądu koordynatora. **Aktualizacja (Task 011, część A):** koordynator zaakceptował Task 010 jako checkpoint rozwojowy (LIB-14R zachowuje FAIL); właściciel zatwierdził commit i push wyłącznie zakresu Task 010 (commit `feat(library): improve resource lifecycle and preserve user metadata`).

## 3. Część A — publikacja Task 009

Commit `ef7c812` (`feat(library): establish initial media library development checkpoint`) jest na `origin/main`; `git ls-remote origin` zwraca ten sam skrót dla `HEAD` i `refs/heads/main` (zdalny = lokalny). Author i committer: `Czekosabe` z adresem GitHub noreply właściciela; **bez** trailerów współautorstwa; w drzewie brak `.github/workflows` (Q-20 PASS). Opublikowano wyłącznie `main`, bez tagów i innych gałęzi.

## 4. Część B — diagnoza pamięci miniatur

### 4.1. Metoda

Nagłówkowy (bez okna) `mf-library --memprofile cold|warm|cycles` zapisuje licznik procesu w 10 etapach (start procesu, init Media Foundation, SQLite, wiersze, usługa miniatur, generowanie co 25 wyników, koniec generowania, urządzenie odtwarzacza, zamknięcie klipu, bezczynność +0/+5/+10 s przy żywych workerach, zwolnienie usługi +5 s); zewnętrzny próbnik `scripts/profile-library-memory.ps1` co 250 ms próbkuje **wszystkie procesy drzewa** (pamięć prywatna, working set, uchwyty, wątki, CPU, I/O) bez sumowania pamięci współdzielonej do kolumny prywatnej. Próby rozpoznawcze (cold 100/40/200/400, shared-GPU, software, cycles, ponowne sprawdzenie) poprzedziły rejestrację kryteriów; ich czas wlicza się do budżetu (§9).

### 4.2. Model kosztu (z pomiarów, nie z założeń)

| Obserwacja | Dane |
|---|---|
| Koszt jest **stały na workera**, nie rośnie z liczbą miniatur | 1 worker, 1080p: pamięć prywatna skacze o ≈ +228 MiB w pierwszych 25 wynikach (4,1 → 232 MiB: urządzenie D3D11 + sprzętowy dekoder MFT) i trzyma się plateau 232–247 MiB przez kolejne setki miniatur |
| Wyższa rozdzielczość = dodatkowy skok | pojawienie się klipów 1440p lub większych podnosi plateau o ≈ +200 MiB (w przebiegu końcowym: maks. 443 MiB w pierwszych dwóch trzecich, 592 MiB w ostatniej trzeciej; szczyt drzewa 595–604 MiB dla 562 miniatur) |
| Pamięć wracała dopiero po zniszczeniu usługi | przed zmianą (build Task 009, 2 workery, 400 miniatur): po 10 s bezczynności przy żywych workerach nadal 532 MiB (279 MiB przy 1 workerze), 15 MiB dopiero po zniszczeniu usługi; po zmianie: 10,3 / 10,6 MiB już po 10 s |
| To nie wyciek | 110 cykli otwarcia i zamknięcia klipu po rozgrzewce: 123,7 → 135,4 MiB (+11,7 MiB), uchwyty 622 → 625 (plateau) |
| Wspólne urządzenie D3D11 dla workerów | **odrzucone**: rywalizacja o blokadę, ≈ 2,2× dłuższy czas (58,9 s wobec 26,7 s dla 2 workerów, 400 miniatur w próbie) |
| Dekodowanie programowe | **odrzucone**: 135,7 s (2 workery) i 169,9 s (1 worker) wobec 26,7 s / 33,0 s dla dekodowania sprzętowego; w próbie nie dawało miniatur |

### 4.3. Izolacja procesowa — decyzja: **nie wprowadzono** procesu pomocniczego

Kryterium zadania: izolacja tylko wtedy, gdy pomiary ją uzasadniają. Pomiary pokazują: (1) suma pamięci wszystkich procesów w szczycie jest ta sama bez względu na to, czy dekoder żyje w oknie, czy w procesie pomocniczym (próg < 800 MiB dotyczy sumy); (2) powrót pamięci do ≈ 10 MiB w 10 s osiągnięto zwalnianiem urządzeń workerów w bezczynności — bez drugiego procesu. Pozostały argument za procesem pomocniczym — izolacja awarii dekodera i anulowanie przez zakończenie procesu — jest argumentem niezawodności, nie pamięci; **nie ma pomiaru, który by go uzasadniał, więc LIB-18 (restart procesu pomocniczego) pozostaje N/A**. Decyzja do przeglądu koordynatora: [D-054](../DECISIONS.md).

## 5. Architektura przed i po

| Element | Przed (Phase 02-A) | Po (Task 010) |
|---|---|---|
| Workery miniatur | 2 (domyślnie) | **1** (domyślnie; 2 opcjonalnie: ≈ 1,5× szybciej, ≈ 1,5× więcej pamięci — 903,7 MiB w szczycie dla 562 miniatur, bez kryterium) |
| Urządzenie GPU workera | żyje do końca usługi | `ThumbGenerator::idle()`: po 3 s bez pracy (`ThumbConfig.idle_release`) worker zwalnia urządzenie i dekoder (po `flush_and_clear`), wywołanie poza blokadą kolejki, nigdy w trakcie pracy |
| Pomiar kosztu | tylko punkty w benchmarku okna | `--memprofile` + próbnik drzewa procesów |
| Dane użytkownika | `clip_user(clip_id)` — kasowane razem z wierszem klipu | `user_data(identity)` bez klucza obcego; tożsamość klipu = odcisk treści; schemat v2, [ADR 0018](../adr/0018-clip-identity-user-data-and-migrations.md) |
| Lokalizacja danych | `./library-data` | `%LOCALAPPDATA%\MomentForge` (Known Folder) + `--data-dir` / `--portable` / `--library-dir`, [ADR 0017](../adr/0017-data-location-and-native-folder-dialog.md) |
| Dodawanie folderu | pole ścieżki | natywne okno wyboru (`IFileOpenDialog`, własny wątek) + opcja „Z podfolderami” + pole ścieżki |
| Cache miniatur | limit LRU 256 MiB | j.w. + `clear()` (przycisk w UI), test błędu zapisu i zmniejszonego limitu |
| Benchmark okna | `--bench full` | + `--bench scroll --scroll-passes N`, krok `seek_first_decodable`, warunek ustalenia wymaga widocznych kart do zdekodowania |

Dodatkowo: `mf-libtool probe-files` (odczyt metadanych wskazanych plików, wyjście anonimizowane), `ThumbCache::clear`, `Library::backup_to`, `purge_orphaned_user_data`, migawka przed migracją.

## 6. Wyniki (przebieg końcowy `run-final`, zamrożony build, manifest `manifest-task010.json`)

Status ogólny: **LIB-12R, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27 — PASS (z zastrzeżeniami niżej); LIB-14R — FAIL.** Historyczne FAIL z Task 009 (LIB-12, LIB-14) **nie zostały zmienione**; LIB-12R i LIB-14R to nowe scenariusze o osobnych kryteriach.

| ID | Status | Zmierzone wartości (limit zarejestrowany w §1) |
|---|---|---|
| LIB-12R | **PASS** | 110 cykli po rozgrzewce (14 400 prezentowanych klatek); pamięć 123,7 MiB po rozgrzewce → maks. 140,2 MiB (limit 187,7) → 90,5 MiB po +5 s; uchwyty 622 → 625 (limit 654) |
| LIB-14R cold | **FAIL** | 4 przejścia ukończone; po 4. przejściu 958,6 MiB ≤ 110 % wartości po 2. (948,9) — spełnione; `idle_end` 494,4 MiB ≤ pierwsza strona 472,2 + 128 — spełnione; **maksimum procesu okna 958,6 MiB, limit < 800 — niespełnione** |
| LIB-14R warm | **FAIL** | po 4. przejściu 493,2 MiB (po 2.: 552,2) — spełnione; `idle_end` 493,1 MiB — spełnione; **maksimum 903,0 MiB (pierwsze przejście: 23 dekodowania i 590 trafień z dysku), limit < 800 — niespełnione** |
| LIB-16 cold (×2) | **PASS** | szczyt drzewa 594,9 / 604,3 MiB (< 800); 562 z 562 miniatur, 0 niepowodzeń, 22,1 / 21,7 s; ostatnia trzecia maks. 592,1 / 590,9 MiB wobec 443,0 / 426,6 + 256 |
| LIB-16 warm | **PASS** | szczyt 4,1 MiB, brak urządzenia D3D11 po stronie miniatur |
| LIB-17 | **PASS** | po +10 s bezczynności przy żywych workerach 10,3 / 10,6 MiB, 5 s po zwolnieniu usługi 10,2 / 11,5 MiB (limit 132,1) |
| LIB-18 | **N/A** (proces pomocniczy) + **PASS** testy w procesie | brak procesu pomocniczego (§4.3); anulowanie, pamięć błędów, ograniczona kolejka i hook bezczynności: 4 testy `thumbs.rs` przechodzą |
| LIB-19 | **PASS** | 5 testów `userdata.rs` |
| LIB-20 | **PASS** | 5 testów `userdata.rs` + 2 `storage.rs` |
| LIB-21 | **PASS** | 3 testy `userdata.rs` + 5 `identity.rs` |
| LIB-22 | **PASS** | 2 testy cache + `disk_cache_bytes` 24,29 MB po 562 miniaturach (limit 256 MiB = 268 435 456 B) |
| LIB-23 | **PASS** | 3 testy |
| LIB-24 | **PASS** (mechaniczne) / ocena wizualna **NOT RUN** | cold: czas do ustalenia 15 widocznych kart do zdekodowania **0,575 s** (15 wygenerowanych, 0 błędów); warm **0,022 s** (11 trafień z dysku) |
| LIB-25 | **PASS** | 4 testy `corrupt.rs` |
| LIB-26 | **PASS** | 18 plików korpusu: SHA-256 identyczne przed i po; 5 klipów GG: rozmiar i data modyfikacji niezmienione |
| LIB-27 | **PASS** | sonda 5 klipów zapisana lokalnie; publiczne wyniki w [RESEARCH](../RESEARCH.md) są zanonimizowane; skan śledzonych plików na nazwy i ścieżkę biblioteki: bez trafień (jedyna ścieżka — domyślna wartość nieużywanego parametru skryptu — usunięta, zob. §9) |

Ocena mechaniczna: `scripts/eval-task010.ps1` (`run-final/evaluation.json`, lokalnie). Log testów: `run-final/tests.log` (`cargo test --workspace --locked --no-fail-fast`: 0 niepowodzeń).

### 6.1. Dlaczego LIB-14R jest FAIL (analiza, nie usprawiedliwienie)

Kryterium „maksimum pamięci prywatnej procesu okna < 800 MiB” obejmuje cały proces, a **sam renderer (egui + wgpu) zajmuje ≈ 452 MiB pamięci prywatnej już przy starcie** (`renderer_ready`: 452,3 MiB, `first_page_shown`: 472,2 MiB — przed jakąkolwiek miniaturą). Koszt miniatur dochodzi do niego: cold +486 MiB w szczycie (958,6), warm +431 MiB (903,0). Po zakończeniu pracy i 10 s bezczynności pamięć wraca do ≈ 494 MiB (cold) i 493 MiB (warm), czyli do poziomu strony startowej + 22 MiB. Kryterium zostało zarejestrowane **przed** pomiarem i nie jest zmieniane; wynik **FAIL** oznacza, że okno z rendererem i dekoderem w tym samym procesie przekracza 800 MiB mimo poprawy kosztu miniatur (sam koszt miniatur, bez renderera, spełnia próg w LIB-16). Dwa niezależne składniki wymagają dalszych prac: **(a)** bazowe ≈ 452 MiB renderera wgpu (przyczyny nie badano; poza zakresem Task 010), **(b)** ≈ 200–590 MiB dekodera zależnych od rozdzielczości klipów. Zaliczenie byłoby możliwe po zmniejszeniu któregokolwiek; izolacja procesowa dekodera **sama** nie zmniejszy sumy (§4.3).

### 6.2. Dodatkowe dane (bez progu)

| Wielkość | Dane |
|---|---|
| CPU | 1,97 s CPU procesu na 22 s generowania 562 miniatur (1 worker; dekodowanie sprzętowe) — wykorzystanie silników GPU **NOT RUN** (próbnik nie zbiera PDH) |
| VRAM | ostatnia próbka urządzenia miniatur: 88,8 / 369,1 MiB (dwa przebiegi cold; próbka z wątku z urządzeniem, nie suma); okno: 202 → 361 MiB w trakcie przewijania cold |
| Uchwyty | start 215; szczyt headless 1109; **po zwolnieniu usługi 672–673 (+457 względem startu — nie wracają do poziomu początkowego)**; plateau w LIB-12R (622 → 625); okno: 1142 → 1533 (cold), 1322 (warm) |
| I/O | odczyt 11,4 GiB (licznik drzewa procesów) dla 562 miniatur z zestawu ≈ 79 MB plików (≈ 20 MiB na miniaturę — wielokrotne odczyty tych samych małych plików przez Media Foundation, z pamięci podręcznej systemu); zapis 23,2 MiB (cache miniatur 24,3 MB) |
| Kolejki | 1 worker, `max_in_flight_ever` = 1, kolejka ≤ 256, wyniki ≤ 64 (testy ograniczeń przechodzą); w przewijaniu cold anulowano w kolejce 830 / 331 / 138 / 79 zadań w przejściach 1–4 (stare żądania nie rosną) |
| Płynność | p99 interwału klatki w przejściach cold: 13,4 / 9,3 / 8,1 / 8,0 ms, 0 interwałów > 33 ms; warm ≈ 7,8–8,0 ms; bezczynność 2,1 klatki/s (≈ 2/s wymuszane przez skrypt) |
| Pierwsza strona | 1110 ms (cold) / 874 ms (warm) od startu procesu do narysowania wierszy (okno + renderer wliczone) |

### 6.3. Porównanie przed / po (warunki nie są identyczne)

„Przed” to build Task 009 (400 miniatur), „po” to build końcowy (562 miniatury, bo tyle wierszy zestawu da się zdekodować). Przebieg 400-miniaturowy po zmianie istnieje jako próba: 1 worker, szczyt 391,6 MiB, ale z jednym odstającym czasem generowania 75,5 s (zatrzymanie między 10. a 69. s); ponowne sprawdzenie 200 miniatur = 6,1 s. Przyczyny zatrzymania nie ustalono (zakłócenie tła? nieudowodnione); nie powtórzyło się w żadnym z dwóch przebiegów końcowych (22,1 / 21,7 s).

| Konfiguracja | Szczyt drzewa | Po +10 s (workery żywe) | Po zwolnieniu usługi |
|---|---|---|---|
| Przed, 2 workery, 400 miniatur | 855,2 MiB | 532,3 MiB | 15,0 MiB |
| Przed, 1 worker, 400 miniatur | 533,3 MiB | 279,0 MiB | 190,9 MiB |
| Po, **1 worker (domyślnie)**, 562 miniatury, 2 przebiegi | 594,9 / 604,3 MiB | 10,3 / 10,6 MiB | 10,2 / 11,5 MiB |
| Po, 2 workery, 562 miniatury (informacyjnie) | 903,7 MiB | 13,0 MiB | 13,0 MiB |

## 7. Część C — dane użytkownika, tożsamość, migracje (L-55)

Zmiany: [ADR 0018](../adr/0018-clip-identity-user-data-and-migrations.md). Testy (wszystkie PASS): usunięcie folderu zachowuje ulubione i grę, a ponowne dodanie je przywraca na nowych wierszach (bez duplikatów); niedostępny folder nie kasuje wierszy ani danych; nakładające się foldery nie duplikują; osierocone dane usuwa wyłącznie jawny `purge_orphaned_user_data`; zmiana nazwy zachowuje dane, zastąpienie innym filmem pod tą samą ścieżką ich **nie** dziedziczy (stają się osierocone, nie są kasowane), kopia widzi te same dane; plik w trakcie zapisu dostaje tożsamość tymczasową, zamienianą na odcisk po ustabilizowaniu; migracja v1→v2 zachowuje dane, tworzy migawkę `VACUUM INTO`, a pierwszy skan zamienia tożsamości `legacy-` na odciski **tylko** gdy plik się nie zmienił; plik zmieniony po zapisie v1 nie dziedziczy danych; przerwana migracja (transakcja bez `COMMIT`) zostawia bazę v1 nietkniętą, a następne otwarcie ją kończy; kopia `backup_to` jest spójna z danymi znajdującymi się tylko w pliku WAL i odmawia nadpisania; otwarcie po nagłym zakończeniu zachowuje zatwierdzone dane. Odcisk czyta ≤ 128 KiB na plik i nie jest liczony w wątku UI.

**Ograniczenia (nie zamknięte):** klucz miniatury nadal zależy od `uid` klipu, więc po usunięciu i ponownym dodaniu folderu miniatury są generowane ponownie (dane użytkownika przeżywają); brak ekranu przeglądu danych osieroconych (jest tylko liczba w API); odcisk to dowód pośredni (kolizja: ten sam rozmiar, początek i koniec).

## 8. Część D — lokalizacja danych, okno folderu, cache

[ADR 0017](../adr/0017-data-location-and-native-folder-dialog.md). Testy: jawny katalog ma pierwszeństwo i nie pyta o `LocalAppData`; układ płaski Phase 02-A; tryb przenośny; Known Folder istnieje i kończy się `\Local`; powłoka zwraca ścieżki Unicode, ze spacjami i 120-znakowe nazwy bez zmian; rzeczywiste okno dialogu zamknięte automatycznie daje `Cancelled` (nie błąd). **Nie zweryfikowano** interakcji człowieka z oknem (wybór folderu klikiem) — wynik `Folder` sprawdzono tylko na poziomie konwersji ścieżki; okno, przycisk „Wyczyść miniatury z dysku” i układ panelu nie były oglądane (brak zrzutu ekranu — NOT RUN). `unsafe` ograniczony do `winshell.rs` (komentarze SAFETY, wpis w [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md)); nie dodano pakietu do `Cargo.lock`.

Cache miniatur: limit 256 MiB (decyzja D-053), LRU, zapis atomowy, unieważnianie kluczem `uid + rozmiar + data`; testy: wypełnienie ponad limit nie przekracza limitu ani na dysku, ani w indeksie; czyszczenie usuwa tylko `*.mft` i `*.tmp` i nie dotyka bazy, ulubionych ani plików obcych; nieudany zapis (zajęta nazwa) zwraca błąd bez zmiany stanu i bez pliku `.tmp`; cache większy niż nowy limit kurczy się przy otwarciu.

## 9. Pliki uszkodzone (LIB-25), `probe_errors`, budżet, identyfikowalność

**Dlaczego Task 009 miał `probe_errors = 0`:** licznik `probe_errors` zlicza wyłącznie awarie niewiele mówiące o pliku (błędy I/O systemu i przekroczone limity bezpieczeństwa); pliki uszkodzone i nieobsługiwane mają **osobne** liczniki (`damaged`, `unsupported`). Korpus Task 009 nie zawierał plików nieczytelnych, więc 0 było poprawne — ale sama liczba nic nie mówiła o uszkodzonych plikach. Raporty podają teraz wszystkie trzy. **Jeden parser:** skaner, generator miniatur i odtwarzacz wywołują tę samą funkcję `media_core::probe::probe_file`; nie ma drugiego parsera z innymi gwarancjami. Testy `corrupt.rs`: skan 14 plików wrogich i zdrowych (pusty, 1 bajt, szum `.mp4`/`.mkv`/`.webm`, obcięty w trzech miejscach, zera, tekst, kontener MKV pod nazwą `.mp4` i odwrotnie) kończy się, każdy plik ma stan i powód, zdrowe sąsiednie są indeksowane, oryginały bez zmian (bajt w bajt), drugi skan nie sonduje ponownie ustalonych uszkodzeń; naprawiony plik jest sondowany ponownie; plik zablokowany (tryb udostępniania 0) jest awarią przejściową, ponawianą po zwolnieniu blokady, i nie blokuje skanu; plik 3 GiB (rzadki) nie jest czytany w całości.

**Budżet aktywnych pomiarów:** 972,5 s ≈ **16,2 min** z 40 min (26 wpisów w `perf-results/task010/budget-log.txt`: próby rozpoznawcze ≈ 11,2 min i przebieg końcowy 302,4 s ≈ 5,0 min; testy jednostkowe i bramki nie są wliczane).

**Identyfikowalność:** manifest `perf-results/task010/manifest-task010.json` (111 źródeł, 5 plików konfiguracji, 2 binaria `mf-libtool.exe` i `mf-library.exe`, 5 skryptów) utworzony po zamrożeniu kodu i weryfikacji bramek kodu; `Verify` = PASS przed i po przebiegu; skrót kryteriów niezmieniony; korpus i klipy GG niezmienione; brak procesów resztkowych. **Edycja po pomiarze:** ze skryptu runnera usunięto jeden wiersz (nieużywany parametr `$GgRoot` z domyślną prywatną ścieżką biblioteki GG), bo plik trafi do repozytorium; skróty SHA-256 skryptu: zmierzony `5713000D…7F67`, po edycji `A131C7AC…2847` (`perf-results/task010/run-final/post-run-script-edit.json`); żadna inna linia ani źródło/binarium nie zmieniły się, więc po edycji `Verify` zgłosi wyłącznie ten skrypt. **Rozliczenie niezgodności manifestu Task 010 (Task 011, część A):** oryginalny, zmierzony skrypt runnera został **odtworzony z zapisu sesji** i przechowywany lokalnie, poza Git (zawiera prywatną ścieżkę); jego SHA-256 (`5713000DE81720BDFBEAC06BD53F8DACED371D951C9E213A425B337F55E17F67`) jest **identyczny** z wpisem w `manifest-task010.json`, więc wykonany skrypt jest zidentyfikowany; wersja publikowana w repozytorium to osobny, zredagowany artefakt (SHA-256 `A131C7AC…2847`) różniący się jednym usuniętym wierszem (parametr z prywatną ścieżką) oraz zakończeniami linii (oryginał LF, plik w repozytorium CRLF); historyczny manifest **nie został zastąpiony ani zmieniony**, a `Verify` na bieżącym drzewie nadal zgłasza dokładnie tę jedną różnicę (skrypt). Rekord: `perf-results/task010/run-final/manifest-reconciliation.json` (lokalnie).

**Niestabilny test `pc2b_deterministic_race_proves_detection_power_and_the_fix`** (`poc/measurement-harness/tests/process_control.rs`): w jednym z trzech pełnych przebiegów bramki Task 010 (Q-07) zakończył się niepowodzeniem („PC2b legacy + 300 ms assignment delay: 0/5 repetitions had escapees”), w pozostałych przebiegach i w 4 uruchomieniach izolowanych przeszedł; `poc/` nie był zmieniany. Test nie został usunięty ani osłabiony; historia niepowodzenia jest zachowana tutaj i w L-62.

**Manifest Task 009 (`manifest-lib-3.json`):** wszystkie 16 binariów Task 009 w `target/release` są **identyczne** (kopia odniesienia nietknięta; Task 010 buduje w `perf-results/task010/target`); `Verify` źródeł nie może już przejść, bo Task 010 zmienia źródła (oczekiwane); jedyny wpis spoza Task 010 — `poc/playback-poc/src/media.rs` — różni się od zapisu **wyłącznie końcami linii** (zacommitowany blob ma CRLF, manifest zapisał skrót wersji LF; skrót po normalizacji do LF jest identyczny z zapisanym).

## 10. Ryzyka otwarte i rekomendacja kolejnego zadania

Rejestr: [KNOWN_ISSUES](../KNOWN_ISSUES.md) (L-56…L-61). Najważniejsze: (1) **okno jako całość przekracza 800 MiB** (LIB-14R FAIL): renderer ≈ 452 MiB + dekoder zależny od rozdzielczości; (2) uchwyty po zwolnieniu dekodera nie wracają do poziomu początkowego (+457), choć nie rosną w cyklach; (3) nie oglądano UI (wygląd, okno wyboru folderu) — NOT RUN; (4) tożsamość: odcisk to dowód pośredni, klucz miniatury zależy od `uid`; (5) `probe-files` i analiza GG obejmują tylko 5 klipów z jednej biblioteki.

**Rekomendacja kolejnego zadania (do decyzji koordynatora i właściciela; nie rozpoczynano):** zadanie badawcze „koszt renderera i dekodera w oknie”: (a) zbadać bazowe ≈ 452 MiB wgpu (backend, limity, bufory) i ewentualnie alternatywę dla egui + wgpu (ADR 0012), (b) ograniczyć koszt dekodera dla wysokich rozdzielczości (np. mniejsza powierzchnia wyjściowa, limit rozdzielczości dekodowanych miniatur), (c) dopiero potem rozważyć proces pomocniczy dla izolacji awarii (nie pamięci), (d) za zgodą właściciela — przegląd wzrokowy UI ze zrzutem ekranu. Nie zaczynać FFmpeg, odtwarzacza produkcyjnego ani edytora bez osobnego zadania.

## Dopisek (Task 011, 2026-12-02)

Powtórzenie LIB-14R po integracji odtwarzacza (LIB-14R2, te same progi): cold maks. 826,6 MiB (**FAIL**), warm 769,4 MiB (ok). Historyczny FAIL LIB-14R pozostaje; wynik i analiza renderera w [PHASE_03_A_MEDIA_PLAYER_AUDIO.md](PHASE_03_A_MEDIA_PLAYER_AUDIO.md) §7–9. Tożsamość klipu rozszerzona do `fp2` ([ADR 0021](../adr/0021-clip-identity-fp2.md)).
