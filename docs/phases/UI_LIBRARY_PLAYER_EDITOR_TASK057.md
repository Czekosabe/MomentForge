# Task 057 — Biblioteka, odtwarzacz i edytor w stylu Startu

Raport fazy. Stan projektu jest wyłącznie w [PROJECT_STATE.md](../PROJECT_STATE.md). Zakres: wspólny język wizualny Startu w Bibliotece, odtwarzaczu, edytorze i Nagrywaniu, bez utraty funkcji (rejestr [feature-access](../feature-access/README.md), 157 identyfikatorów). Decyzje: D-320. Ograniczenia: L-362…L-367.

## 1. Zabezpieczenie i uzgodnienie dwóch drzew

- Drzewo główne zostało na `0b98c3e` z 88 zmienionymi i nieśledzonymi wpisami (kandydat 052–056); **nie było zmieniane** (poza `perf-results/task057/**`).
- Czysty klon `origin/main` (`398460a`, commit 47 — sama galeria): `perf-results/task057/integration/MomentForge`. **To jest jedyna aktywna kopia robocza i jedyna ścieżka startu następnej sesji.**
- Uzgodnienie z plikiem zakresu: 94 rozwinięte wpisy git = 3 materiały właściciela (`assets/projekt wyglądu/`, poza zakresem, nieskopiowane) + `l357_diag.rs` (poza zakresem, L-363) + 90 plików zakresu. 88 plików skopiowano bajt w bajt (porównanie skrótami blobów git, bo klon ma CRLF), `CHANGELOG.md` i `docs/PROJECT_STATE.md` scalono ręcznie. Wynik: `perf-results/task057/evidence/tree-diff-root-vs-integration.txt`.
- Migawki `mf-store`: `chk-task057-start-20261222` (800 plików), `chk-task056d-end-20261222` (Verify PASS).

## 2. Co zmieniono (D-320)

**Wspólny język (D-318 z 056C, rozszerzony):** tło `#101115`, powierzchnia `#1A1B21`, akcent `#FFA332` z ciemnym tekstem; margines strony `clamp(0,04·szerokość; 20; 56)` pt, wysokość nagłówka 50–76 pt; bez nowych czcionek, bez drugiego silnika UI, bez ciągłej animacji, bez drugiej sesji WGC.

**Biblioteka:** tryb przeglądania z nagłówkiem (tytuł, „Szukaj klipów…”, Filtry, krótkie sortowanie, Siatka/Lista, „Więcej”) i drugim wierszem (tytuł widoku, „Wyniki: n”, Odśwież, Zaznacz, Grupuj); trzy karty 16:9 po ok. 320 pt (małe okno: ok. 210 pt); stany miniatur rozróżnione; brak prawej kolumny, gdy nic nie zaznaczono; małe okno 667 × 427 pt: widoki w nazwanym panelu „Widoki i foldery”. Dawne opcje: „Wyniki w odwrotnej kolejności”, notatki w wyszukiwaniu i obserwowanie folderów są w menu „Więcej”; grupowanie w „Grupuj”; zaznaczanie w „Zaznacz”.

**Odtwarzacz:** pasek czasu i transport bezpośrednio pod obrazem; prawy panel ok. 348 pt z zakładkami Dźwięk / Notatki i tagi / Informacje; „Edytuj klip” i „← Biblioteka” w nagłówku; osobno Stop i Zamknij; zmiana strony pauzuje odtwarzanie; na małym oknie panel „Narzędzia” otwierany na żądanie.

**Edytor:** jeden podgląd i jeden transport; narzędzia po prawej (ok. 342 pt) w zakładkach **Zakresy / Odsłuch / Do pliku**; oś czasu na pełnej szerokości u dołu (nazwana „Oś czasu (przewijanie)”, `mf.ed.timeline`); „Zapis i eksport…” w nagłówku. **Odsłuch**: wyciszenie i solo nie zmieniają pliku (sprawdzone na prawdziwym pliku); głośność z Odsłuchu trafia do pliku **tylko** przy zaznaczeniu „zapisz głośność na stałe” w „Do pliku” (ten wariant nie ma testu T2; teksty zakładek mówią to wprost). **Do pliku** wybiera ścieżki. Nazwy ścieżek w interfejsie to „ścieżka N”; identyfikatory techniczne tylko w „Szczegółach technicznych”. Wynik: „Zapisano n plik(i/ów) w X s. Oryginał pozostał bez zmian.”

**Nagrywanie:** lista okien ok. 390 pt po lewej (270 w małym oknie), podgląd i akcja po prawej; stan początkowy „Wybierz okno”; „Tylko obraz” widoczne; bez automatycznego wyboru.

**Start:** zostawiono logo, tarczę i trzy karty; jedno oznaczenie „Niedostępne w tej wersji” i „Nic nie jest przechwytywane ani buforowane”; osobny chip „Historia 5 min · Klip 1 min”; niższy nagłówek na małym oknie; okno szczegółów Instant Replay wyśrodkowane. `INSTANT_REPLAY_RELEASED` i `LIVE_MONITOR_CAPTURE_RELEASED` pozostają `false`; silnika przechwytywania nie zmieniano.

## 3. Dowody

| Kontrola | Wynik |
|---|---|
| Zestaw domyślny `cargo test -p library-app --locked --bin mf-library` | **PASS** — 198 przeszło, 0 nie przeszło, 17 ignorowanych (10 z nich to testy T2 z prawdziwym pomocnikiem, uruchamiane osobno; pozostałe 7 to testy NVENC/WGC/obserwowania, w 057 nieuruchamiane) |
| T2 z prawdziwym `mf-mediahelper.exe` i trzyścieżkowym klipem 440/660/880 Hz | **PASS**: odtwarzanie i przewijanie; dwa zakresy i szybki zapis; zapis w toku przy zmianie ekranu i anulowanie; Odsłuch nie zmienia pliku; wybór ścieżek 1+3 daje 2 strumienie 440 i 880 Hz; limit rozmiaru; kolejka; Cofnij/Ponów; odmowa odrzucenia edycji |
| Tożsamość ścieżek | wyciszenie/solo w Odsłuchu: wszystkie trzy ścieżki w pliku nadal 440/660/880 Hz w kolejności; wybór 1+3: 440 i 880 Hz |
| Limit rozmiaru (twardy) | 10 MB → `limit-10mb.mp4` **1 219 723 B** (zmierzone, w limicie); 0,01 MB i 0,07 MB → odmowa **na etapie planu** (pierwszy: limit poniżej każdego wideo, komunikat z `export_core` po angielsku — L-364; drugi: same ścieżki audio potrzebują 193 862 B), nic nie opublikowano, oryginał bez zmian. **Ścieżka „zakodowano, zmierzono, plik ponad limitem, nie opublikowano” nie została wywołana (NOT RUN).** |
| Kolejka | 3 zapisy: pierwszy rusza, drugi i trzeci w kolejce; anulowanie trzeciego; powstały `q1.mp4` i `q2.mp4` (po 3 852 230 B, w limicie 10 MB), brak `q3`, brak plików `.part`/`.tmp`, oryginał bez zmian, biblioteka po powrocie widzi wyniki |
| Mutacja „odłącz wejście” w izolowanej kopii (`perf-results/task057/mutation/`) | **KILLED**: po odłączeniu „Edytuj klip” i „Zaznacz” padły testy `editor_entry_and_leaving_it_for_other_screens` i `organization_views_collections_tags_selection_notes`; log `mutation-run.log` |
| Rejestr 157 identyfikatorów | wszystkie obecne; dowód: UI (`tree:`) 115, kod (`code:`) 32, NOT RUN 10 (było 15); częściowe 6 (P-04a, P-06a, E-06a, E-10a, X-10a, X-12a) |
| Build `cargo build --workspace --release --locked` w klonie (własny katalog `target`) | **PASS** (kod 0; zbudowany przed końcowymi poprawkami tekstów i testów, które nie zmieniają kodu produktu poza tekstem zakładki i szerokością suwaka) |
| `quality.ps1 -Mode quick -CommitDelta 1` (próba 1) | **FAIL**: clippy (`chunks_exact(2)` w teście T2); pozostałe kontrole PASS (1429 testów). Poprawione; `cargo clippy --workspace --all-targets --locked -- -D warnings` PASS. Drugi quick nie powtarzany (obejmuje go pełny Strict, D-320 pkt 10) |
| `check-docs -Mode All -CommitDelta 1` | **PASS** |
| `test-publication.ps1` | **PASS** — 101 przypadków, 0 niezgodnych |
| `test-gates.ps1 -CommitDelta 1` (próba 1, 02:12–02:33, 1235 s) | **FAIL**: 169 przypadków, 2 niezgodne: P0 (test obserwowania z L-365 — asercja czekała stałą liczbę klatek na wątek zapytań) i TIM-14 (wstrzyknięcie z końcami LF jest no-opem w kopii CRLF). Przyczyny udowodnione, poprawione (czekanie na warunek; normalizacja kopii do LF), D-320 pkt 12 |
| `test-gates.ps1 -CommitDelta 1` (próba 2, jedyna dodatkowa, 1219 s) | **PASS** — 169 przypadków, 0 niezgodnych |

**NOT RUN (10):** O-10c, E-03a, E-13a, X-02a, X-03a, X-05a, X-06a, X-07a, X-09a, X-11a. Przyczyna wspólna: brak przygotowanego scenariusza z prawdziwym kodowaniem parametrów eksportu (presety, rozdzielczość/FPS, profile jakości, bitrate AAC), przebiegu wideo kodera „dokładnego” i rysunku fal/miniatur na osi; nie są oznaczone jako PASS. Zachowane zastrzeżenia: B-14d, B-12c, B-07b, B-01f i historyczny FAIL R00.

**Jeden raz zaobserwowana niestabilność:** `watching_adds_a_new_file…` (700 klipów) nie przeszedł w jednym równoległym przebiegu (strona 0 nie była załadowana po przewinięciu) i przeszedł w następnych; zależy od obciążenia, nie zbadany dalej (L-365).

## 4. Koszt interfejsu (pomiar własnego okna 1360 × 820, `scripts/measure-app-cost.ps1`)

Dwa binarne release (przed: drzewo główne `0b98c3e` 21 459 968 B; po: klon 21 625 856 B, +0,8 %), biblioteka syntetyczna 1000 rekordów (2 powtórzenia) i pusta (1), 30 s bezczynności, 30 s zminimalizowane. **Mierzony jest tylko ekran Start w bezczynności** (okno startuje na Starcie): CPU 0,00 % jednego rdzenia w obu wersjach (jednorazowy odczyt 0,05 % i GPU 3D 11 % w jednej próbce bazy), pamięć prywatna 483–490 MB przed i 483–485 MB po, 481,5 → 482,9 MB przy pustej bibliotece; różnice w granicach szumu (zestaw roboczy zmienia się między powtórzeniami o ponad 100 MB w obu wersjach). Koszt rysowania Biblioteki, odtwarzacza i edytora oraz kosztu przy odtwarzaniu **nie był mierzony** (NOT RUN). Dowody: `perf-results/task057/app-cost/`.

## 5. Budżet

Księga `task057`: praca ≤ 10 800 s (zaksięgowano ok. 6 870 s do chwili tego raportu), final ≤ 5 000 s. FFmpeg/ffprobe: **policzone 17 uruchomień** (13 z testów — `launch-log.txt` — i 4 ręcznie przy generacji klipu); uruchomienia wewnątrz produktu (sesja edytora: 1 ffprobe, w trybie eksportu dodatkowo kilka prób kodera) nie są liczone pojedynczo — **dokładna suma NIE jest zmierzona**; oszacowanie górne ok. 100–120, bez przekroczenia 160, ale to oszacowanie, nie pomiar.

## 6. Odstępstwa i luki

Zakładka „Do pliku” przy trzech ścieżkach nie mieści się bez przewijania kolumny narzędzi przy 1360 × 820 (L-362); fale na osi czasu nie są widoczne w renderze; lewa kolumna Biblioteki przylega do krawędzi okna; wersja angielska Biblioteki jest częściowo po polsku. Galeria: [ui-review](../ui-review/README.md) (29 widoków).

## 7. Publikacja — NIE wykonana w 057 (stan z końca 057; dalszy ciąg w §8)

**Status: NIEOPUBLIKOWANE.** `origin/main` pozostaje na commicie 47 (`398460a`, galeria 056D); nie powstał commit 48 ani push. Powód: nie spełniono wszystkich warunków publikacji na **końcowym** drzewie.

- Pełny Strict (03:00–03:10) dał FAIL w Q-10 (test release z wyścigiem 10 klatek z wątkiem biblioteki); poprawka testu (czekanie na warunek) sprawdzona osobno w release (1 test PASS), drugi pełny Strict na drzewie z tą poprawką (`-CommitDelta 0`, `perf-results/task057/final/strict2.log`, 03:13–03:26) dał **FAIL** w Q-10 (release): `library_folders_add_scan_remove` — ten sam rodzaj wyścigu (stała liczba klatek kontra wątek tła; punkt poza oknem przy ustawianiu fokusu), nienaprawiony (L-365). Pozostałe 18 kontroli PASS, 2 N/A. Diagnostyka poza bramką: zestaw domyślny w release w izolacji 198/0. Dwie dodatkowe próby bramek wg D-302 i rezerwa budżetu są wyczerpane, więc bramek nie ponawiano do skutku.
- `test-gates` (PASS 169/0) i `test-publication` (PASS 101/0) dotyczą drzewa sprzed tej jednej poprawki testu; ich ponowienie przekraczałoby budżet „final” (rezerwa D-302 pkt 4 użyta do 6 500 s).
- Do publikacji brakuje: `test-gates.ps1 -CommitDelta 1` i `quality.ps1 -Mode full -Strict -CommitDelta 1` na końcowym drzewie klona, deklaracji liczby commitów 48 w PROJECT_STATE (obecnie 47), potem Prepare/Authorize/PreCommit/commit/PrePush/push (wiadomość: `perf-results/task057/final/commit-message.txt`, bez trailerów). Kandydat jest zabezpieczony wyłącznie lokalnie w klonie (`perf-results/task057/integration/MomentForge`); galeria `docs/ui-review/` w klonie opisuje etap „kandydat”; adresy publiczne galerii z 056D nie zmieniły się i nie zawierają widoków 057.

## 8. 057B — domknięcie interfejsu (2026-12-23, D-321)

**Wynik: NIEOPUBLIKOWANE** (§8.7). Dowody łańcucha: `perf-results/task057/b/final/`.

### 8.1 Dodawanie folderu

Pole ścieżki **było osiągalne** we wszystkich sprawdzonych rozmiarach (1360 × 820, 1000 × 640, 907 × 547 przy 150 %, 667 × 427 przy 150 %, panel krótki i długi, dane opóźnione). FAIL Q-10 był defektem testu: test przewijał do **napisu** nad polem, a nie do pola, a położenie przewinięcia zależy od wysokości listy folderów. Test szuka teraz pola po stałym identyfikatorze, sprawdza fokus, czeka na konkretny wynik żądania; dwa nowe testy odtwarzają dawny błąd i odrzucają pole nieosiągalne. L-365 (700 klipów) też był defektem testu: sprawdzał początek listy zamiast końca. TIM-14 nie zależy już od końców linii skryptu (LF i CRLF: 4 kombinacje PASS).

### 8.2 Dźwięk, oś czasu, limit, kolejka (T2, prawdziwy `mf-mediahelper.exe`, klip 440/660/880 Hz)

| Sprawdzenie | Wynik |
|---|---|
| Wybór 1+2, trzecia poza plikiem | **PASS**: 2 strumienie AAC, 440 i 660 Hz; 1+3 (440 i 880 Hz) potwierdzone w 057 |
| Trwała głośność | **PASS**: przy 40 % stosunek plik/opcja wyłączona 0,3999 (ścieżka 1) i 1,0000 (ścieżka 2); opcja wyłączona/źródło 1,0000; przy 50 % plik/źródło 0,4999 i 1,0000 (tolerancja 0,05 przyjęta przed próbą) |
| Późniejsza zmiana odsłuchu | nie zmieniła planu czekającego w kolejce |
| Oryginał | identyczny bajt w bajt |
| Oś czasu | przebiegi trzech ścieżek narysowane, ciszy w innych miejscach, powiększenie i „Dopasuj”, klip bez dźwięku bez linii. Puste linie w galerii 057 = render przed wczytaniem danych |
| Limit: plik o N+1 B po kodowaniu | **CZĘŚCIOWO**: prawdziwa kontrola końcowa odrzuciła („Plik ma 10000001 B, o 1 B więcej…”), nic nie opublikowano, brak własnych `.part`, cudzy plik i cudzy `.part` nietknięte; plik o N B przyjęty. Nadmiar wywołał **tymczasowy hak diagnostyczny** (usunięty przed zamrożeniem; kopie w `perf-results/task057/b/mf-diag/`), nie koder |
| Restart aplikacji i ponowny skan | 4 klipy, każdy raz; nic nie wznowiło się samo |

Poprawione wady produktu: (1) przyciski powiększenia osi czasu były pustymi ramkami (brak glifów „＋/－”), teraz „+” i „−”; (2) skutek zapisu dla każdej ścieżki („50% na stałe” / „bez zmiany” / „nie trafi do pliku”) i ostrzeżenie o ponownym kodowaniu są w „Do pliku” i w potwierdzeniu; (3) wiersz „Ścieżki audio” w planie nazywa ścieżki „ścieżka N”, nie `track:2`; (4) odmowa po pomiarze rozmiaru jest po polsku.

Uwaga o świeżości: przebieg testu ścieżek poprzedza usunięcie haka i poprawkę nazw ścieżek w planie (test nie sprawdza zmienionego wiersza; poprawkę sprawdza test jednostkowy). Nie powtórzono go: limit prób FFmpeg wyczerpany. Scenariusz limitu N/N+1 nie pozostał w repozytorium jako test (wymagał haka); granicę w kontrolerze pilnuje test `the_limit_accepts_exactly_the_limit_and_refuses_one_byte_more`.

### 8.3 Rejestr 157 (policzone z `register.psv`, `perf-results/task057/b/balance.sh`)

| Stan | Liczba | Pozycje |
|---|---|---|
| Pełne | 137 | 107 z dowodem UI, 30 z dowodem kodu |
| Częściowe | 14 | B-01f, B-12c, B-14d, O-10c, P-04a, P-06a, E-03a, E-06a, X-08a, X-09a, X-10a, X-11a, X-12a, U-05d |
| NOT RUN | 6 | B-07b (historyczny FAIL R00), X-02a, X-03a, X-05a, X-06a, X-07a |
| FAIL | 0 | |

Pozycje z dowodem `code:` są regułami lub usługami sprawdzanymi bez interfejsu; „pełne” nie oznacza dla nich przejścia od Startu. R-02b i R-03b są oznaczone **SYMULACJA**. Nowe dowody: E-10a, E-13a (pełne), E-03a, O-10c, X-09a, X-11a (częściowe). Dla X-02a…X-07a potrzeba przebiegów z FFmpeg.

### 8.4 Pozostałe

* Zestaw domyślny `library-app`: **204 PASS, 0 FAIL, 18 ignorowanych** (debug, równoległy); przed dopisaniem dwóch testów 202 PASS w debug i release.
* FFmpeg/ffprobe: **118 ze 120** prób; 41 to górne oszacowanie z kodu dla trzech pierwszych serii i generacji materiału, 77 policzone licznikiem (tymczasowym, w jedynym punkcie uruchamiania procesów; usunięty). Procesy obowiązkowych bramek liczone osobno i nie tutaj.
* Koszt interfejsu Biblioteki z miniaturami, odtwarzacza i edytora: **NOT RUN** (skrypt pomiaru nie nawiguje po widokach). Zostaje wynik 057 dla Startu, który nie mówi nic o pozostałych widokach.
* Galeria: 30 widoków; sześć starszych widoków edytora różni się od kandydata w opisany w indeksie sposób.
* Przegląd niezależny (tylko odczyt), 5 uwag: (1) wiersze skutku ignorowały tryby „bez dźwięku” i „jeden miks” — poprawione, test jednostkowy, bez nowego przebiegu T2; (2) nagłówek „Ścieżki do pliku: 3” liczył wszystkie ścieżki — teraz „Ścieżki dźwięku w klipie”; (3) test przerwanego zapisu nie mógł wykryć losu zachowanego pliku — asercje dodane, ujawniły i opisały zachowanie „Zostaw i ukryj” (do końca uruchomienia); (4) E-03a zawyżone — obniżone do częściowego; (5) dowód N/N+1 nieodtwarzalny z repozytorium — ujawnione w §8.2 i L-370. Galeria `editor-file-pl` pochodzi sprzed poprawek (1) i (2): pokazuje stary nagłówek.

### 8.5 Retrospektywa 057 i 057B

1. Test przewijający do napisu zamiast do kontrolki udawał błąd produktu i kosztował jedną próbę Strict.
2. Stała liczba klatek zamiast oczekiwania na wynik: to samo źródło trzech FAIL; czekać na stan konkretnego żądania.
3. Obrazy galerii trzeba robić po gotowości danych i oglądać w pełnym rozmiarze (puste fale, puste przyciski przeszły w 057).
4. Licznik uruchomień musi istnieć przed pierwszą serią, inaczej limit rozliczają szacunki i brakuje prób na końcu.

### 8.6 Punkt wznowienia (płynność gry)

Nie rozpoczęto. Do zbadania osobnym zadaniem: płynność gry podczas buforowania i czas zapisu 300 s; `INSTANT_REPLAY_RELEASED = false`.

### 8.7 Łańcuch bramek i publikacja

Zamrożony ContentHash `F4E667B883F8A046A28423A1BC48F0A072B8E8BBE2B2294EBA60BD54654676BE` (127 plików zakresu `task057b`; przed bramkami P01–P13 PASS).

| Etap | Wynik |
|---|---|
| `quality.ps1 -Mode quick -CommitDelta 1` | **FAIL** (381 s, hash bez zmian): 13 PASS, Q-07 FAIL |
| `check-docs -Mode All` w łańcuchu, `test-publication`, `test-gates`, pełny Strict | **NOT RUN** (łańcuch zatrzymany) |
| Authorize, commit 48, push | **NOT RUN** |

Q-07: jeden test `a_source_at_the_output_rate_never_gets_a_warm_up_picture_in_slot_1` (`recording-core`): źródło oddało 88 z 90 obrazów (2 pominięte, 2 powtórzone), do slotu 1 przeniesiono obraz z rozgrzewki. Ustalone: `recording-core` nie różni się od `398460a`; zmiana `proc-job` względem niego dodaje tylko odczyt liczników zadania. **Hipoteza, niepotwierdzona:** opóźnienie wątku źródła przy zimnym starcie lub obciążeniu w buildzie debug (rodzina L-304, L-317). Przebiegu celowanego nie wykonano: uruchamia FFmpeg, a z limitu zadania zostały 2 próby. Testu nie zmieniano.

## 9. 057C — galeria na GitHubie i L-371 (2026-12-23, D-322)

* **Galeria:** 35 obrazów w `docs/ui-review/` (31 wyrenderowanych z obecnego kodu, 4 widoki odtwarzacza z 057); nowe: eksport z limitem, kolejka, plan „bez dźwięku”, plan „jeden miks”, dodawanie folderu. Sprawdzenie skryptem: 35 odnośników = 35 plików, tylko IHDR/IDAT/IEND, każdy ≤ 1 000 000 B, rozmiary 1360 × 820 lub 1000 × 640; obrazy z 057C obejrzane w pełnym rozmiarze. Niezależnego przeglądu przez drugą osobę lub agenta **NOT RUN** (budżet). Paczka lokalna: `perf-results/task057/057c/MomentForge_057C_UI.zip` (po rozpakowaniu 35/35 skrótów zgodnych).
* **Zmiany w kodzie kandydata po 057B:** ograniczenie szerokości pól w kolumnie edytora (L-372); bramka pochodzenia galerii usuwa też przedrostek ścieżki rozszerzonej razem z podmienianą ścieżką; dwa testy `#[ignore]` renderujące galerię i jeden nowy widok w teście galerii. Zestaw domyślny po tych zmianach **nie był ponownie uruchomiony w całości** (ostatni pełny: 204 PASS, 1 FAIL bramki galerii, potem ten test PASS osobno), clippy **NOT RUN**.
* **L-371:** bez potwierdzonej przyczyny (KNOWN_ISSUES). Łańcucha kandydata nie uruchomiono; kod 052–057 pozostaje nieopublikowany.
* **Funkcje częściowe (14) — dostępne w interfejsie, brakuje dowodu wariantu:** B-01f (wybór folderu przy aktywnym buforze), B-12c (limit pamięci stron), B-14d (błędna reguła), O-10c (limit 5000 nieosiągalny z UI), P-04a (przeciąganie paska), P-06a (słyszalne wyjście), E-03a (asercja miniatur), E-06a (I/O, Delete, usuń wszystkie), X-08a (nadmiar z prawdziwego kodera), X-09a (miks, brak dźwięku i bitrate w pliku wynikowym), X-10a (anulowanie samego planu), X-11a (osobna asercja paska postępu), X-12a („Wyczyść zakończone”, zmiana źródła), U-05d (w rejestrze stary opis: edytor i eksport mają teraz obrazy, rejestr nie został przeliczony).
* **NOT RUN (6):** X-02a, X-03a, X-05a, X-06a, X-07a — kontrolki są w „Do pliku” (część widać na obrazach), skutków w plikach nie sprawdzono; B-07b — obserwowanie folderu działa w teście drzewa, historyczny FAIL R00 pozostaje.
* 137 pozycji „pełnych” to 107 z dowodem przez interfejs i 30 z dowodem kodu; nie jest to 137 przejść od Startu.

## 10. Task 057D — poprawki po przeglądzie widoków (D-323, 2026-12-23)

| Obszar | Wynik |
|---|---|
| Mały odtwarzacz z narzędziami | PASS: test nakładania i trafienia wskaźnikiem (mutant z jednym wierszem sterowania wywraca test) |
| Opis dźwięku eksportu | PASS na własnym klipie 440/660/880 Hz: bez dźwięku 0 strumieni, miks 1, ścieżki 1+3 → 2 właściwe; oryginał bez zmian |
| Biblioteka, edytor, eksport, Start, Nagrywanie | zmienione układy; `library-app` 207 + `export-core` 69 + `localization` 20, clippy 0 |
| Rejestr funkcji | 24 drogi zaktualizowane; identyfikatory bez zmian; częściowe i NOT RUN bez zmian statusu |
| Pomiar (release, ten sam materiał, przed → po) | Biblioteka mediana 0,24 → 0,20 ms; zaznaczony klip 0,26 → 0,23; odtwarzacz wstrzymany 0,13 → 0,14 ms. Bez miniatur; edytor NOT RUN (limit uruchomień) |
| L-371 | otwarte; kod NIEOPUBLIKOWANY; pełny łańcuch bramek na kandydacie NOT RUN |
| FFmpeg/ffprobe | 120 ze 120 (w tym ≤ 12 sondy L-371, oszacowanie górne) |

**Publikacja galerii (commit 49) — nie doszła do skutku.** Czyste drzewo `origin/main` + sama galeria (`perf-results/task057d/pub`): kontrola dokumentów FAIL (moje wpisy odwoływały się do nieopublikowanych decyzji; poprawione, PASS); `test-gates` FAIL (brak nieśledzonego pliku próbek dla N24; dołożony, potem PASS 167/0); `quality -Strict` raz przerwane przez system z braku pamięci, potem **FAIL Q-22**: `organisation_queries_on_50000_records`, „grouped by month”, p95 2033 ms > 400 ms (typowo ok. 77 ms; dwa zastoje 3850 i 2033 ms przy 10–18 % jednego rdzenia procesu testu, czyli oczekiwanie na dysk). 18 kontroli PASS, 1 FAIL. FAIL progu wydajności nie jest ponawiany (AUTONOMY.md). Nic nie wypchnięto.

## 11. Task 057E — L-371, Q-22, angielskie etykiety, niższa oś czasu (D-324, 2026-12-23)

Kandydat: `perf-results/task057d/MomentForge` (baza `22be5bc`). Migawka startowa `start-task057e-20261223`. **Nieopublikowany; łańcucha bramek nie uruchomiono** (Q-22 nierozliczone).

| Obszar | Wynik |
|---|---|
| L-371 | mechanizm PASS (odtworzony); przyczyna historycznego przestoju to wniosek; poprawki silnika brak (L-371) |
| Q-22 | przyczyna **nierozstrzygnięta** (L-374); jedna próba diagnostyczna bez przestoju |
| Etykiety EN | edytor, ustawienia eksportu, odzyskiwanie edycji, tagi i notatka przez katalog `ed.*`; komunikaty `editor`/`export-core` zostają po polsku |
| Oś czasu | przycisk „Zmniejsz oś” / „Powiększ oś”; test T2 w oknie 1000×640 @150 %: położenie, zakres i zakładki ścieżek zostają |
| Testy | `library-app` 207 PASS (25 `#[ignore]`), `localization` 20 PASS; clippy obu crate 0; wybrane T2 PASS; `quality quick`, `test-gates`, Strict **NOT RUN** |
| Galeria | 68 obrazów; 2 nieodświeżone (oznaczone) |
| NOT RUN | porównanie kosztu UI/CPU/pamięci; przejście klawiaturą Start/Nagrywanie/Stop z każdego widoku; B-07b, X-02a/03a/05a/06a/07a i 14 częściowych (rejestr bez zmian: 137 / 14 / 6); niezależny przegląd obrazów |

Testy zmienione: dwa testy `track_effect` ustawiają język PL jawnie (asercje bez zmian); dwa testy galerii edytora szukają kliknięciem poziomu 50 % zamiast stałej współrzędnej suwaka (po układzie 057D dawała 40 %); nowe `t2_057e_*`.

FFmpeg/ffprobe: 80 z 80 zaksięgowane, w tym **68 to górne oszacowanie** (tymczasowy licznik procesów produktu z 057D nie istnieje w kodzie).

## 12. Task 057F — pierwsza świeża klatka, domknięcie interfejsu, wspólny kandydat (D-325, 2026-12-23/24)

Kandydat: `perf-results/task057d/MomentForge` (baza `22be5bc`). Migawka startowa `start-task057f-20261223`. Kryteria zapisano przed implementacją (`perf-results/task057f/PLAN.md`, poza Git).

### 12.1 L-371

Reguła: przy przepełnieniu kolejki, zanim slot 1 jest rozstrzygnięty, **jedyny** obraz ze znacznikiem `t0 <= at < D1` (gdy następny w kolejce i przychodzący są `>= D1`) jest odkładany w miejsce zbędnego bufora rozgrzewki, który wraca do puli. `MAX_PENDING` zostaje 3; decyzja zapada raz; nic nie trafia wcześniej do kodera.

Dane kontrolne (sloty od 1; przed → po):

| Pauza wątku | Przed | Po | Utracone obrazy po |
|---|---|---|---|
| brak | 16,17,18,19 | 16,17,18,19 | 0 |
| 90 ms | 16,17,18,19 | 16,17,18,19 | 0 |
| 100 ms | 15,17,18,19 (stary obraz rozgrzewki w slocie 1) | 16,17,18,19 | 0 |
| 175 ms | 15,15,15,19,20 | 16,16,16,19,20 | 2 (17 i 18; policzone jako `superseded`) |

Poprawka **nie** daje odporności na przestój: ratuje tylko slot 1. Testy przed poprawką nie przechodziły; skan 317 100 przypadków (30 i 60 kl./s) przeciw bazie: 0 naruszeń; dwa celowe defekty wykryte. Prawdziwy potok, po jednej próbie: bez pauzy `warmup_discarded=76 carried=0 superseded=0 offered=90 written=90`; z pauzą 175 ms `warmup_discarded=7 carried=0 superseded=2 duplicated=2 skipped=2 offered=88 written=90`. Regresje nagrywania 17/17. Miejsce historycznego przestoju pozostaje nieustalone.

### 12.2 Interfejs

* Niska oś czasu pokazuje miniatury i przebiegi; „Length” i wiersz folderu bez łamania.
* Komunikaty `editor` i `export-core` (plan, odmowy, kolejka) mają wersję angielską.
* Okna (skróty, język, Instant Replay, o programie, nagrywanie, potwierdzenie) nie zasłaniają paska nawigacji; test Stop z każdego ekranu własnej sesji i przejście Start/Nagrywanie samą klawiaturą.
* Kolumna odsłuchu w oknie 1000×640 @150 % nie wypycha już panelu pod podgląd (wada obecna też w obrazie z 057E); test układu czerwony przed poprawką.
* Po niezależnym przeglądzie: przełącznik HEVC dostępny bez otwartego klipu (menu „Więcej”); głośność i wyciszenie całości w edytorze (przywrócone); przyciski potwierdzenia mieszczą się w małym oknie (test czerwony przed poprawką).
* Dwa testy drzewa czekają na koniec skanowania przed pomiarem i kliknięciem (wyścig, który dał dwa jednorazowe FAIL w zestawie jednostkowym 057F); asercje bez zmian.

Testy jednostkowe po ostatniej zmianie: `editor` 49 (1 ignorowany), `export-core` 70, `library-app` 213 (25 ignorowanych T2) i 5, `localization` 20; `recording-core` (lib) 164; clippy i format 0 uwag. Testy T2 z FFmpeg **nie były powtórzone** po poprawkach z przeglądu.

### 12.3 Przegląd niezależny (tylko odczyt)

Sprawdził logikę L-371 i bilans buforów (bez znalezisk), prywatność i 62 obrazy (bez obcych danych). Poprawiono: HEVC, głośność w edytorze, okno potwierdzenia, galerię (usunięte obrazy nieaktualne lub mylące). Nie poprawiono (drobne): polskie napisy w mikserze odtwarzacza i części widoków przy języku angielskim, „available/Complete” przy polskim, przyciski pod podglądem częściowo przykryte w `editor-ranges-en-small-150`, test potoku z pauzą 175 ms nie sprawdza `superseded` asercją (regułę pilnują testy deterministyczne).

### 12.4 Rejestr 157, koszty, limity

* Rejestr: **137 pełnych / 14 częściowych / 6 NOT RUN** (B-07b, X-02a, X-03a, X-05a, X-06a, X-07a), bez zmian; drogi P-05a i P-06a uzupełnione. R-02b i R-03b to symulacje.
* Porównanie kosztu interfejsu (Biblioteka, odtwarzacz, edytor): **NOT RUN** (limit FFmpeg).
* **Limit FFmpeg/ffprobe przekroczony: 161 z 160.** Obserwator zakończył ostatni przebieg przy siódmym uruchomieniu przy rezerwie 6. Ten przebieg nie liczy się jako PASS. Potem obserwator dopuszczał wyłącznie polecenia bez żadnego uruchomienia (pierwsze kończyło zadanie); takich uruchomień nie było.
* Q-22 z 057D pozostaje **FAIL** w historii (L-374); osobnego pomiaru nie powtarzano.

### 12.5 Galeria i publikacja

Galeria: 59 obrazów; ZIP `perf-results/task057f/MomentForge_057F_UI.zip` (poza Git). Brakuje bieżących widoków odsłuchu edytora, angielskich ustawień eksportu i planu oraz potwierdzenia w małym oknie (spis w `docs/ui-review/README.md`).

**Łańcuch bramek (jedyna próba) przerwany; publikacji nie wykonano.** Zamrożone drzewo `A79668B0…`: `quick` PASS (14 / 0 / 7 N/A; 1454 testy; Q-22 **debug** PASS, 4 testy, obciążenie średnie 9 %), `check-docs -Mode All -CommitDelta 1` PASS, `test-publication` 101 / 0. `test-gates` **BLOCKED**: zadanie w tle zakończyło narzędzie agenta z powodu krytycznie niskiej pamięci systemu, przed wynikiem kontroli pozytywnej P0. `quality -Mode full -Strict` (w tym Q-22 **release**) **NOT RUN**. Nie wznawiano (zlecenie: bez drugiego podejścia). Po przerwaniu pamięć wolna 19,6 GB, commit 15,5 z 55,4 GB; co ją wcześniej zajęło, nieustalone. Drugi, niezależny powód braku publikacji: galeria nie odświeża wszystkich zmienionych dróg, a bez przekroczenia limitu FFmpeg nie da się tego zrobić. Wynik łańcucha: `perf-results/task057f/CHAIN.md` (poza Git). Po tej próbie zmieniono tylko dokumentację.

**Uściślenie z 057G:** przebieg przerwany przy przekroczeniu 161/160 i przerwany `test-gates` nie są PASS; Strict i Q-22 release z tej próby pozostają NOT RUN, a jej wyniki nie przechodzą na zmienione drzewo.

### 12.6 Retrospektywa

* **Błąd agenta:** łańcuch bramek uruchomiono w tle i zakończono turę. Host zabija wtedy polecenia w tle przy „niskiej pamięci” (opisane od Task 034, także przy ~19 GB wolnych). Właściwie: utrzymać turę aktywną blokującymi oczekiwaniami. Jedyna próba przepadła.
* Limit FFmpeg przekroczony: obrazy i porównanie kosztu zaplanowano bez zapasu; rezerwę uruchomień trzeba sprawdzać przed przebiegiem, nie w jego trakcie.
* Test układu z czcionkami produktu wykrył wadę, której nie widział przegląd obrazów; warto go mieć dla każdej kolumny o stałej szerokości.

## 13. Task 057G — domknięcie kandydata i publikacja (D-326, 2026-12-24)

Kandydat: `perf-results/task057d/MomentForge`, baza `22be5bc` (= `origin/main` na starcie). Stan wejściowy zgodny z migawką `end-task057f-20261224-r2` (Verify PASS, DiffLive bez różnic); migawka startowa `start-task057g-20261224`.

### 13.1 Zmiany od 057F

* **Napisy:** teksty aplikacji widoczne po polsku w angielskich widokach pochodzą teraz z katalogów PL/EN: mikser odtwarzacza, stany pliku i metadanych, oznaczenia kart, odmowy otwarcia klipu, drzewo folderów. Polskie „available/Complete” usunięte. Nazwy plików, nazwy ścieżek zapisane w pliku i urządzenia nie są tłumaczone.
* **Układ:** w oknie węższym niż 520 punktów w edytorze przyciski „Oryginał / Wybrane zakresy” nie wchodzą już pod oś czasu.
* **Bez zmian:** nagrywanie (kod L-371 identyczny z 057F, dlatego skanu 317 100 przypadków nie powtarzano), eksport, silnik odtwarzacza, `Cargo.lock`, formaty danych.
* **Test drzewa folderów** dawał sporadyczny FAIL (raz w 057F, raz tutaj pod obciążeniem): po skanowaniu indeks zmienia się ponownie, drzewo jest czytane od nowa i wiersz znika na kilka klatek. Test czeka teraz na wiersz; asercje bez zmian.

### 13.2 Sprawdzenie na działającej aplikacji testowej

Prawdziwy interfejs w pamięci, izolowany profil, własny klip 8 s (tony 440/660/880 Hz), prawdziwy `mf-mediahelper.exe` i FFmpeg. Trzy różne rzeczy:

| Co | Jak sprawdzono | Wynik |
|---|---|---|
| Stan modelu | suwak głośności całości w Odsłuchu, potem odczyt migawki **silnika odtwarzacza** (nie suwaka) | wzmocnienie 1,00 → 0,32; wyciszenie całości ustawione; dokument edycji bez zmian |
| Zapisany plik | szybki zapis przy wyciszonym podglądzie, dekodowanie strumieni 1 i 3 | tony 440 i 880 Hz, poziom względem źródła 1,0000 i 1,0000; oryginał bajt w bajt bez zmian |
| Odsłuch słuchem | nikt nie słuchał, wyjście dźwięku w teście jest ciche | NOT RUN |
| HEVC | własny klip: odmowa przy wyłączonym trybie → przełącznik w „Więcej” bez otwartego klipu → otwarcie | ustawienie zmienione, klip pokazany przez FFmpeg (PL i EN) |

Plan eksportu na obrazach wyliczyła aplikacja z parametrów klipu; test nie podał żadnej wartości. Testy sprawdzają też, że przyciski potwierdzenia i przełącznik zakresu leżą w oknie 1000 × 640 (150 %) i reagują na kursor.

### 13.3 Galeria

68 obrazów w 057E a 59 w 057F: usunięto dziewięć nazw. Pięć widoków zmieniło się po renderze (`editor-listen-en`, `-pl`, `-en-small-150`) lub nie dało się ich odświeżyć w limicie (`editor-export-en`, `-en-small-150`), `library-thumb-error-pl` pokazywał tylko „analiza…”, `editor-plan-separate-pl` powtarzał `editor-save-plan-pl`, a `player-and-mixer-pl` i `player-info-pl` były nieaktualne. W 057G: 72 obrazy — 13 nowych, 14 zmienionych, 45 zachowanych. Uszkodzony plik w poprzednich próbach nie był analizowany, bo miał świeżą datę i uchodził za jeszcze zapisywany; teraz to ucięte nagranie ze starszą datą.

### 13.4 Rejestr, limity, bramki

* Rejestr 157: **137 pełnych / 14 częściowych / 6 NOT RUN**, bez zmian; R-02b i R-03b to symulacje. Q-22 z 057D pozostaje FAIL w historii (L-374).
* FFmpeg/ffprobe poza bramkami: **32 z 40** (9 + 9 + 14; dwa pierwsze przebiegi zakończyły się FAIL z powodu błędów samego testu). Limit sprawdzono wcześniej na sztucznym procesie i jego potomku: odmowa przed startem działa.
* Łańcuch bramek na zamrożonym drzewie: jedna próba. Wyniki, próbki Q-22 obu profili i skróty drzewa: `perf-results/task057g/final` (poza Git); commit 49 powstaje tylko po komplecie PASS.

### 13.5 Przegląd niezależny (tylko odczyt, świeży kontekst)

Bez ustaleń blokujących; obejrzano wszystkie 72 obrazy, prywatność bez uwag. Poprawiono: polski komunikat przy otwieraniu klipu w trakcie zapisu i kilka sąsiednich, przyczyny podawane przez silnik odtwarzacza w uwagach miksera, brak testu pilnującego zgodności słów silnika z tłumaczeniami (dodany), komentarz przy niewłaściwej funkcji. Zostaje: trzecia linia pod podglądem w wąskim oknie (np. błąd odtwarzacza) może nadal wejść pod oś czasu (L-376). Po tych poprawkach powtórzono testy jednostkowe; ścieżki mediów nie zmieniono, więc testów z FFmpeg nie powtarzano.

### 13.6 Wynik łańcucha bramek (jedna próba)

| Etap | Wynik | Czas |
|---|---|---|
| quality quick | PASS (14 PASS, 0 FAIL, 7 N/A; 1455 testów) | 678 s |
| check-docs -Mode All | PASS | 42 s |
| test-publication | PASS (101 przypadków) | 282 s |
| test-gates | PASS (169 przypadków, 0 niezgodnych) | 1499 s |
| quality full -Strict | **FAIL** (18 PASS, 1 FAIL, 2 N/A): Q-22 debug FAIL, Q-22 release PASS | 768 s |

Drzewo nie zmieniło się w żadnym etapie (`33ACD76B…`). Przyczyna FAIL: dwa kolejne powtórzenia „sort Resolution” na 50 000 rekordów (L-377). Nie powtórzono. Authorize, commit i push: NOT RUN. Galeria sprawdzona lokalnie; paczka: `perf-results/task057g/MomentForge_057G_UI.zip` (poza Git). Dokumentację zmieniono po łańcuchu, więc skrót drzewa jest już inny.

### 13.7 Retrospektywa

* Test interfejsu szukał przycisku po samej nazwie i trafił w nagłówek o tej samej treści: kosztowało to 9 uruchomień FFmpeg. Szukać po roli i nazwie.
* Warunek „tekst widoczny” zależy od przewinięcia; w małym oknie sprawdzać stan, nie wiersz.
* Podział scenariusza na część bez FFmpeg i część z FFmpeg pozwolił poprawiać obrazy bez kosztu.

## 14. Task 057H — wiarygodna diagnostyka Q-22, publikacja wstrzymana (D-327, 2026-12-24)

Drzewo na starcie identyczne z migawką `end-task057g-20261224`; migawka startowa `start-task057h-20261224`; baza `22be5bc` = `origin/main`. Interfejsu, L-371 i obrazów galerii nie zmieniano; po łańcuchu poprawiono jeden test interfejsu (14.7).

### 14.1 Wyniki 057G, które zostają

| Przebieg na jednym drzewie 057G, „sort Resolution”, 50 000 rekordów | p95 | Wynik (limit 400 ms) |
|---|---|---|
| quick, debug | 109,5 ms | PASS |
| kontrola P0, debug | 108,0 ms | PASS |
| Strict, debug | 1845,0 ms (maksimum 2137,0 ms) | **FAIL** |
| Strict, release | 65,1 ms | PASS |

L-357 i L-374 dotyczą wcześniejszych drzew, a L-374 innego zapytania. Wspólnej przyczyny nie zakładamy.

### 14.2 Luka w diagnostyce

Odtworzona na sztucznych danych starym kodem: prawdziwy postój, zgubiony proces i zmiana procesu dają identyczne „CPU 0 s (0%)”; przy dwóch procesach o pasującej nazwie brany był pierwszy. Dotyczyło to opisu przestoju, nie czasów mierzonych w teście ani werdyktu.

Surowe dane 057G: odstępy próbek 516–550 ms, komplet indeksów 0…19, próbnik bez błędów. Wewnątrz obu powolnych powtórzeń licznik CPU stoi na 9,94 s, bez zera i bez cofnięcia; zmiana procesu występuje raz, przy przejściu do drugiego pliku testów. Zapis licznika jest więc wiarygodny dla wnętrza (057K: nie dowodzi to jednak, że proces nie pracował, bo Windows potrafi zaliczyć mniej czasu CPU; L-382), lecz tożsamość procesu nie była zapisana, a podane wtedy 0,28 i 0,44 s należały do sąsiednich powtórzeń.

### 14.3 Zmiana

* Test wskazuje swój proces jednym wierszem przed budową danych; próbnik otwiera tylko ten proces. Opis reguł: [QUALITY_GATES §14](../QUALITY_GATES.md#14-task-024--bramka-testów-czasowych-q-22-i-wiązanie-dowodu-strict-z-drzewem).
* Bez zmian: mierzony fragment, dane, zapytania, kolejność, 20 powtórzeń, p95, limity, reguła cicha/zajęta maszyna, 9 kolumn, nadzór i terminy.
* Źródła (Microsoft Learn, 2026-12-24): `GetProcessTimes`, `GetProcessIoCounters`, `IO_COUNTERS`, `GetProcessMemoryInfo`, `PROCESS_MEMORY_COUNTERS`, „Process Handles and Identifiers”.

### 14.4 Dowody przed łańcuchem

* 11 nowych przypadków; 6 z 6 celowych uszkodzeń wykrytych, niezmieniona kopia przechodzi.
* Własny proces: 1 s pracy CPU i 40 MB odczytu widoczne w licznikach; drugi proces o tej samej nazwie nie miesza się z pomiarem.
* Prawdziwe pliki testów (warianty poprawności, 1000 rekordów): dwa znaczniki, oba procesy rozpoznane.
* Koszt próbnika: różnica między starą a nową wersją mieści się w rozrzucie (kilkadziesiąt ms CPU na sekundę w obu).
* Q-22 przed łańcuchem nie uruchamiano. FFmpeg poza bramkami: 0.

### 14.5 Przegląd niezależny (tylko odczyt, świeży kontekst)

Bez ustaleń blokujących; werdykt, limity, terminy i mierzony fragment bez zmian, nie znaleziono drogi do fałszywego zera. Poprawiono: dwa nowe przypadki zależne od szybkości startu próbnika (SMP-4, TG-8), wspólne okno pokazywane przed pojedynczymi opóźnieniami, podawanie najdłuższej przerwy między odczytami. Zostaje: kompilacja biblioteki liczników w procesie bramki nie ma własnego limitu czasu (działa przed pomiarem, błąd jest obsłużony).

### 14.6 Ograniczenia

Odczyt co ok. 0,5 s: krótkie opóźnienie może nie mieć dwóch odczytów w środku i wtedy przyrostu się nie podaje. Bajty wejścia-wyjścia nie wskazują pliku ani dysku, a błędy stron nie rozróżniają obsługi z dyskiem i bez. Zbiorczy licznik procesów systemowych w tle nadal pokazuje 0, gdy żadnego z nich nie było na początku pomiaru. Przyczyna przestojów Q-22 pozostaje nieustalona.

Wyniki łańcucha, próbki Q-22 i skróty drzewa: `perf-results/task057h/final` (poza Git).

### 14.7 Jedyna próba łańcucha: FAIL na Q-07 (L-379)

Jedno zamrożone drzewo, skrót `890EAD02…AC06`, bez zmian między etapami.

| Etap | Wynik | Czas |
|---|---|---|
| quick | PASS | 669 s |
| check-docs | PASS | 19 s |
| test-publication | PASS | 297 s |
| test-gates | PASS, 180 z 180 przypadków, lista zgodna z ustaloną wcześniej | 1560 s |
| Strict | **FAIL**: Q-07 debug, jeden test interfejsu | 565 s |

| Q-22, 50 000 rekordów (limit 400 ms) | „sort Resolution” p95 / maks. | Najwyższe p95 ze wszystkich wariantów | Wynik |
|---|---|---|---|
| quick, debug | 109,5 / 113,4 ms | 138,3 ms | PASS |
| kontrola P0, debug | 109,9 / 130,7 ms | 130,3 ms | PASS |
| Strict, debug | 107,8 / 112,6 ms | 131,0 ms | PASS |
| Strict, release | 75,4 / 88,8 ms | 82,4 ms | PASS |

Każdy przebieg: 50 wariantów po 20 powtórzeń, oba procesy testu rozpoznane, wszystkie odczyty ważne poza trzema po zakończeniu procesu (`gone`). Opóźnień nie było, więc pracę nowych liczników przy prawdziwym przestoju potwierdzają tylko przypadki sztuczne.

Przyczynę Q-07 opisuje L-379. Test poprawiono po łańcuchu, więc jego wyniki nie są dowodem dla bieżącego drzewa; drugiej próby nie było. Commit 49 nie powstał.

### 14.8 Retrospektywa

* Liczba bez informacji, czyja jest i czy w ogóle została odczytana, jest gorsza niż jej brak.
* Pierwsza wersja próbnika kosztowała więcej CPU; pomiar kosztu przed bramkami pozwolił to usunąć.
* Test, który odczytuje położenie przycisku i dopiero potem klika, musi najpierw poczekać, aż układ się ustali. Komunikat błędu powinien od razu podawać położenie i zawartość pola.

## 15. Task 057I — formularz dodawania folderu, publikacja wstrzymana (D-328, 2026-12-24)

Start: drzewo identyczne z migawką `end-task057h-20261224`, baza `22be5bc` = `origin/main`. Od zamrożenia 057H zmienił się tylko jeden test interfejsu i dokumenty. Wyniki 12/12 z 057H dotyczą kopii diagnostycznej, wyniki łańcucha 057H historycznego drzewa `890EAD02…AC06`; żaden nie jest dowodem dla tego kandydata.

### 15.1 Czy „Dodaj i skanuj” ucieka spod kursora

Tak. Test w pamięci: folder A jest skanowany, użytkownik wpisał ścieżkę pustego folderu B, przycisk jest aktywny i widoczny, kursor stoi na jego środku. W jednej klatce dochodzi prawdziwa odpowiedź biblioteki z końcem skanu A; punktu kliknięcia nie zmienia się.

| Kiedy kończy się skan | Przed poprawką (oba okna) | Po poprawce (oba okna) |
|---|---|---|
| nie w trakcie kliknięcia | folder B dodany | folder B dodany |
| przed wciśnięciem | przycisk ok. 29 punktów niżej, 0 poleceń | 1 polecenie, folder B dodany |
| między wciśnięciem a zwolnieniem | jak wyżej, 0 poleceń | 1 polecenie, folder B dodany |
| przed Enterem na przycisku | 0 poleceń | 1 polecenie, folder B dodany |

Okna: 1360 × 820 przy 100 % i 1000 × 640 przy 150 %. Sąsiednie akcje, zakres, okno wyboru i liczba klipów bez zmian. Przyczyny były dwie: opis wyniku pojawiał się pod folderem dopiero po skanie (zmieniał też wewnętrzne identyfikatory kontrolek, stąd martwy Enter), a wiersz postępu nad widokiem znikał.

### 15.2 Zmiana i dowody

* Zmiana w `crates/library-app/src/app.rs`: stałe miejsce na wynik, postęp w wierszu wyników (D-328). Opóźnienie sterowane jest wyłącznie w kompilacji testowej.
* Stałe testy: `the_end_of_a_scan_does_not_move_the_add_button_from_under_the_pointer`, `a_running_scan_and_any_result_keep_the_layout_and_stay_readable` (PL i EN, oba okna, wszystkie i wybrane foldery, bardzo długi wynik). Test z L-379 czeka na wynik konkretnego folderu; `library_folders_add_scan_remove` bez zmian.
* Przed łańcuchem: 34 testy interfejsu w debug i 5 dotkniętych w release przeszły.
* Galeria: ponowny render widoków Biblioteki różni się od obecnych obrazów tylko miniaturami w trakcie ładowania i danymi demonstracyjnymi, więc 72 obrazy zostają.
* Przegląd niezależny (tylko odczyt): bez ustaleń blokujących; poprawiono nachodzenie „Anuluj skanowanie” na tytuł listy w małym oknie (najpierw czerwony test) i usunięto ścieżkę z komunikatu testu. Pozostałe ograniczenia: L-379.

### 15.3 Jedyna próba łańcucha: FAIL w quick

Zamrożone drzewo `A15DFD75…BC93`, bez zmian w trakcie. Etap quick: 13 PASS, 1 FAIL (Q-07 debug, jeden test uchwytów obserwatora plików, L-380), 528 s. Q-22 debug: PASS, „sort Resolution” p95 263,8 ms, maksimum 270,2 ms, najwyższe p95 336,8 ms (limit 400 ms). check-docs, test-publication, test-gates i Strict: NOT RUN. Po próbie zmieniono tylko dokumenty. Commit 49 nie powstał. Dowody: `perf-results/task057i/final` (poza Git).

### 15.4 Retrospektywa

* Niestabilny test wskazał prawdziwy błąd użytkownika; samo dodanie oczekiwania w teście by go ukryło.
* Uruchomienie nowego testu razem z resztą, pod obciążeniem, wykryło pomiar w złym momencie jeszcze przed bramkami.

## 16. Task 057J — pomiar uchwytów w osobnym procesie (D-329, 2026-12-24)

Start: drzewo identyczne z migawką `end-task057i-20261224`, baza `22be5bc` = `origin/main`. Prostowanie nazwy z 057H: w Strict zawiódł test `the_add_folder_field_is_reached_in_small_and_usual_windows_also_when_the_data_is_late`; `library_folders_add_scan_remove` był wcześniejszym przypadkiem.

### 16.1 Zmiana

Test `stopping_with_a_pending_call_is_prompt_and_leaks_nothing` uruchamia raz tę samą binarkę testową tylko z tym testem. W tym procesie są oba odczyty i 200 cykli `FolderWatch::start`/`stop`. Limity bez zmian: przyrost mniejszy niż 100 uchwytów, każde zatrzymanie poniżej 2 s. Program, zależności i WATCH-R05 bez zmian; użytkownicy licznika przerywają test, gdy odczyt się nie uda.

### 16.2 Dowody w kopii diagnostycznej (debug)

| Przypadek | Odczyty przed → po | Wynik |
|---|---|---|
| stara metoda, 150 uchwytów innego wątku | 179 → 329 (typ „File” +150) | FAIL bez wycieku |
| nowa metoda, te same 150 uchwytów u rodzica (184 → 334) | dziecko 174 → 174 | PASS |
| 1 zatrzymany uchwyt na cykl | 174 → 374 | FAIL na przyroście |
| przyrost +99 / +100 | 273 / 274 | PASS / FAIL |
| błąd odczytu przed albo po cyklach | brak | FAIL z nazwą odczytu |
| zły filtr (kod 0, zero testów), brak zapisu, panika, przekroczony czas, tryb dziecka włączony z zewnątrz | brak | FAIL |

Po żadnym przypadku proces potomny nie został uruchomiony w tle. Kandydat w zwykłym równoległym zestawie testów obserwatora: debug 188 → 188, release 186 → 186, 200 cykli, najdłuższe zatrzymanie 0,3 ms. Limity, stary, niepełny i cudzy zapis sprawdza też na stałe `the_isolated_measurement_cannot_pass_by_accident`.

### 16.3 Sprzątanie po testach z 057I

Pięć powtórzeń w jednym procesie: liczba wątków stała, uchwyty rosły o ok. 72 i ok. 176 na przebieg; w starszym teście `library_folders_add_scan_remove` o ok. 24. Przyczyna jest wspólna i leży poza testami: L-381. Zmian w tych testach nie było. Przyrost w procesie programu jest prawdziwy, a w bazie taki sam, więc o publikacji z tym ograniczeniem decyduje koordynator.

### 16.4 Jedyna próba łańcucha: FAIL w `test-gates`

Zamrożone drzewo `BF7C556C…D786`, bez zmian w trakcie.

| Etap | Wynik | Czas |
|---|---|---|
| quick | PASS (14 z 14) | 424 s |
| check-docs | PASS | 22 s |
| test-publication | PASS | 260 s |
| test-gates | **FAIL**: 179 ze 180, zawiodło P0 (Q-07 debug, L-382) | 2159 s |
| Strict | NOT RUN | |

Test L-380 wykonał się i przeszedł w Q-07 w quick (186 → 186, 200 cykli, najdłuższe zatrzymanie 11,3 ms) oraz w Q-07 kontroli P0. W Q-10 nie został sprawdzony, bo Strict nie ruszył; w release potwierdza go tylko przebieg celowany. Q-22 debug PASS dwa razy: „sort Resolution” p95 118,9 ms i 218,9 ms, najwyższe p95 135,6 ms i 275,6 ms (limit 400 ms). Po próbie zmieniono tylko dokumenty. Commit 49 nie powstał. Dowody: `perf-results/task057j` (poza Git).

### 16.5 Retrospektywa

* Licznik całego procesu mierzy wszystko, co w nim działa; próg niczego tu nie naprawia.
* Kolejny test zależny od licznika systemowego zatrzymał publikację; przed następną próbą warto przejrzeć wszystkie takie testy naraz.
* Kontrola sprzątania „przy okazji” pokazała ograniczenie, którego opis w L-41 był zbyt optymistyczny.

## 17. Task 057K — czas CPU i uchwyty Media Foundation (D-330, 2026-12-25)

Nic nie opublikowano. Oba zlecone problemy są naprawione i sprawdzone testami celowanymi. Publikację wstrzymuje przyrost uchwytów po poprawnych plikach MKV (L-383), znaleziony przy tej pracy.

### 17.1 L-382: co mierzył test

`the_job_accounting_reports_cpu_io_and_processes_after_the_process_ended` ma sprawdzać, że licznik zadania jest poprawny i przeżywa koniec procesu. Nie jest kryterium produktu. Oryginał zakładał, że Windows zaliczy pętli trwającej 700 ms co najmniej 400 ms.

| Próba oryginału | `GetProcessTimes` jądro / użytkownik | `Job::accounting` | Cykle | Wynik |
|---|---|---|---|---|
| 1 | 31,250 / 656,250 ms | 31 / 656 ms | 3,31 mld | PASS |
| 2 | 15,625 / 703,125 ms | 15 / 703 ms | 3,35 mld | PASS |
| 3 | 15,625 / 671,875 ms | 15 / 671 ms | 3,36 mld | PASS |

Licznik czyta właściwy proces i dobrze przelicza jednostki. Zmienne jest to, ile czasu zalicza Windows. W dodatkowym pomiarze dwa wątki z krótkimi wywołaniami systemowymi dostały 171–328 ms czasu jądra na sekundę, a dwa wątki liczące 1860–2032 ms, przy prawie tej samej liczbie cykli. Wartości 559–800 ms z 057J były cyklami podzielonymi przez częstotliwość, więc wycofano je jako czas. Wynik 109 ms, seria 10/10 FAIL i werdykty Q-22 zostają. Przyczyna z 24 grudnia pozostaje nieznana; w części tamtej sesji mogły działać gra i skrypty właściciela.

Nowy test: arytmetyka na znanych wartościach osobno; w próbie rzeczywistej ilością pracy steruje bezpośredni `GetProcessTimes` (co najmniej 450 ms, limit 10 s, po nim jawny brak zaliczenia). Wymóg 400 ms bez zmian. Drugi własny proces jest kontrolą. W kopii wykryto sześć uszkodzeń licznika: brak czasu jądra, brak czasu użytkownika, zła jednostka, stałe zero, inna stała wartość (już na pustym zadaniu), zamiana składowych. Pierwsza wersja testu mieszała rodzaje pracy, trwała do 9 s i ocierała się o własny limit; poprawiono ją.

### 17.2 L-381: uchwyty po odrzuconych plikach MP4

Klipy z 057J pochodzą z tego samego generatora `media_core::synth::mp4`. Przyrost występuje w zwykłej drodze programu. Uchwyty po rozgrzaniu i po dwóch partiach po 20 plików:

| Droga (za każdym razem 20 rzeczywistych odmów MF w partii) | Przed | Po |
|---|---|---|
| miniatury, różne pliki | 589 → 670 → 750 | 279 → 279 → 279 |
| miniatury, pliki z 512 zerami w `mdat` | 596 → 677 → 757 | 279 → 279 → 279 |
| miniatury, ten sam plik | 590 → 677 → 757 | 279 → 279 → 279 |
| usługa miniatur | 591 → 678 → 758 | 280 → 280 → 280 |
| odtwarzacz | 611 → 693 → 783 | 319 → 319 → 319 |

Kontrole przed i po bez przyrostu: sama kontrola nagłówka i prawdziwy MP4. Przyczyna: po odmowie modułu MP4 system próbuje wszystkich pozostałych. Dwa z czterech uchwytów pochodzą z modułu MKV; źródła dwóch pozostałych (ALPC Port) nie wskazano, ale poprawka usuwa wszystkie cztery. `open_reader` wskazuje teraz jeden moduł według zawartości pliku. Dekoder nadal dostaje te pliki, więc nie jest to pominięcie wywołania.

Sprawdzone: 20 plików (MP4, MKV, MOV, pełny fMP4, `moov` na początku, zmienione rozszerzenia, nazwa Unicode, uszkodzone) daje przed i po te same miniatury lub te same błędy; plik naprawiony pod tą samą nazwą ma miniaturę i odtwarza się; testy uszkodzonych kontenerów PASS. Test regresji `clips_refused_by_media_foundation_leave_no_handles_behind`: 287 → 287 → 287, a po cofnięciu poprawki w kopii FAIL (kolejno 597 → 677 → 758). Pierwsza próba ujemna padła z innego powodu (postać ścieżki `\\?\`), więc ją odrzucono i powtórzono.

### 17.3 L-383: poprawne pliki MKV

| Droga | Przed | Po |
|---|---|---|
| miniatury MKV | 405 → 447 → 487 | 388 → 428 → 468 |
| odtwarzacz MKV | 649 → 771 → 894 | 629 → 749 → 872 |

Po `Shutdown` nie zostaje żadna nasza referencja do źródła ani strumienia, a mimo to przybywają 2 uchwyty na otwarcie. Tak samo jest przy strumieniu w pamięci i w pozostałych sprawdzonych wariantach. Żaden sprawdzony sposób zwalniania i zamykania tego nie usuwa. Położenie w module systemowym to wniosek z porównania wariantów (sam moduł bez otwarcia pliku: 0), a nie ze śladu stosu; sprawdzono na jednym komputerze.

### 17.4 Plan osobnego zadania dla MKV

1. Własny odczyt MKV (nagłówki są już czytane w `media-core`) podawany modułowi MP4 jako fMP4 przez własny `IMFByteStream`; bez nowego procesu i bez pliku tymczasowego. Wymaga ADR, wpisu w UNSAFE_INVENTORY i ograniczonej pamięci.
2. Kryteria: 0 przyrostu w partiach po 20, te same klatki, przewijanie i dźwięk co dziś, uszkodzone MKV odrzucane.
3. Tańszy krok pośredni: mniej otwarć na plik w odtwarzaczu (dziś trzy). Zmniejsza przyrost, ale go nie usuwa.

### 17.5 Kontrole i przegląd

Niezależny przegląd (jeden recenzent, tylko odczyt) znalazł cztery rzeczy do poprawy; wszystkie poprawiono. Najważniejsza: pierwsza wersja poprawki L-381 odmawiała otwarcia MP4, który inny program trzyma otwarty do zapisu, choć stary kod go otwierał. Potwierdzono to pomiarem, dodano flagę współdzielenia i test `a_clip_held_open_for_writing_is_still_opened`; po zmianie udostępnianie pliku jest takie jak dawniej. Pozostałe: ograniczone czasowo oczekiwania w teście L-382, ocena wyniku także w procesie potomnym testu L-381, dokładniejszy komentarz o pochodzeniu uchwytów.

Fmt, clippy całego workspace, testy `playback-poc`, `library`, `player-mf` i `proc-job` oraz testy miniatur: PASS. `proc-job` w debug i release: PASS. Pełny łańcuch (quick, check-docs jako etap, test-publication, test-gates, Strict), publikacja i próba 8 h: NOT RUN. FFmpeg i ffprobe poza bramkami: 0 z 24.

### 17.6 Retrospektywa

- Test ujemny musi paść z właściwego powodu: dwa razy padł z innego (limit czasu, postać ścieżki) i dopiero odczytanie komunikatu to pokazało.
- Cykli CPU nie wolno przeliczać na czas.
- Zamiana wywołania systemowego wymaga porównania także udostępniania pliku, nie tylko obrazu i błędów.
- „Poprawny klip” w kontroli powinien obejmować każdy obsługiwany kontener; samo MP4 ukryłoby L-383.

## 18. Task 057L — próba publikacji zakresu 052–057K jako commit 49 (D-331, 2026-12-25)

Nic nie opublikowano: jedyna próba łańcucha zatrzymała się w quick (§18.6, L-384).

Start: drzewo identyczne z migawką `end-task057k-20261225` (Verify i DiffLive), baza `22be5bc` = `origin/main` = zdalne `main`, pusty indeks. Program i testy bez zmian; zmieniono tylko dokumenty. Zgoda D-331 dopuszcza wzrost liczby uchwytów z L-383 wyłącznie w tym commicie. Werdyktów, progów i kontroli nie zmienia. Zdania „nieopublikowane” w opisach etapów 052–057K oznaczają stan z chwili ich pisania.

### 18.1 Czy dowody 057K dotyczą końcowego kodu

Końcowe pomiary (`logs/l381-last*`, `logs/l381-mkv-last.log` w `perf-results/task057k`) wykonano plikiem zbudowanym po ostatniej zmianie `media.rs`. Kopia diagnostyczna różni się od kandydata w tym pliku tylko licznikiem wywołań Media Foundation. Obejmują ostatnią poprawkę z przeglądu (plik otwarty do zapisu przez inny program).

### 18.2 Czy nowy interfejs mnoży otwarcia MKV

| Droga | Zmierzone w 057K | Wniosek z porównania kodu z `22be5bc` |
|---|---|---|
| miniatura | 1 otwarcie MF na wykonaną miniaturę (20 na 20 plików) | usługa miniatur i pamięć na dysku bez zmian |
| otwarcie klipu | 3 otwarcia MF na klip (60 na 20 klipów) | jedno polecenie `Open` na czynność, tak jak w bazie; `player-mf` bez zmian |
| ekran Start | nie mierzono | nowy odbiorca: najwyżej 3 najnowsze klipy, z tym samym kluczem i tą samą pamięcią co Biblioteka |
| odświeżenie widoku, zmiana ekranu, ponowne pytanie o listę | nie mierzono | samo pytanie do bazy; plik jest otwierany tylko wtedy, gdy miniatury nie ma ani w teksturach, ani na dysku |

Dany plik w tej samej wersji jest więc dekodowany do miniatury raz, dopóki jego wpis jest w pamięci na dysku. Ponowne dekodowanie następuje po wyczyszczeniu lub wyparciu wpisu, zmianie pliku albo nieudanym zapisie miniatury, tak jak w bazie. Nieudane pozycje nie są ponawiane (do 4096 na sesję). **Granica wniosku:** to czytanie kodu i pomiary samych dróg otwierania; liczby otwarć MKV w całym oknie programu podczas używania nie zmierzono.

### 18.3 Co pozostaje otwarte

L-383 blokuje przekazanie programu do normalnego używania. REQ-PLY-12 i REQ-NFR-03 nie są zamknięte. Przyczyna wyniku 109 ms (L-382) i przestojów Q-22 (L-374, L-377) jest nieznana. Wyniki łańcucha: `perf-results/task057l/final` (poza Git); commit 49 powstaje tylko po komplecie PASS.

### 18.4 Propozycja testu 058: poprawny MKV (nierozpoczęty)

Krótki test porównawczy w kopii, bez zmiany programu. Decyzja o wdrożeniu dopiero po wynikach i osobno dla miniatur i dla odtwarzacza.

| Wariant | Za | Do sprawdzenia lub przeciw |
|---|---|---|
| A. Punkt odniesienia: obecne Media Foundation | działa dziś | znany przyrost |
| B. Istniejący `player-ffmpeg` (ADR 0023) w procesie programu | czyta MKV, ma obraz i dźwięk w tej samej sesji odtwarzacza; biblioteki ładowane raz | program używa go dziś tylko dla HEVC; H.264 z D3D11VA, kodeki dźwięku z nagrań i dokładne przewijanie trzeba potwierdzić; miniatury nie mają tej drogi; biblioteki nie są dostarczane z programem (dystrybucja nierozstrzygnięta); błąd biblioteki kończy cały program |
| C. Obecny dekoder w procesie pomocniczym (ADR 0020 §4) | uchwyty znikają z końcem procesu; awaria nie zamyka okna | dla miniatur prosty: proces na ograniczoną partię; dla odtwarzacza potrzebne przekazywanie klatek i dźwięku między procesami; koszt uruchomienia i pamięci |

Różne rozwiązania dla obu dróg są dopuszczalne. Własny odczyt MKV (§17.4) wraca pod uwagę dopiero, gdy B i C nie spełnią kryteriów.

**Przebieg.** Najpierw kontrola możliwości (kodeki, przewijanie, dźwięk) na własnych plikach MKV; wariant bez wymaganej funkcji odpada bez dalszych pomiarów. Potem, po rozgrzaniu, co najmniej 50 rzeczywistych cykli na wariant i drogę w tej samej sesji, warianty naprzemiennie, z licznikiem rzeczywistych otwarć.

**Mierzone:** uchwyty programu i osobno procesów pomocniczych, także po ich zakończeniu; czas otwarcia do pierwszej klatki; pamięć; poprawność miniatur; przewijanie; dźwięk wszystkich ścieżek; brak zmian dla MP4 (dobrych, odrzuconych i zapisywanych przez inny program).

**Kryteria przed pomiarem:** brak trendu uchwytów w programie (także między pierwszą a drugą połową cykli), żaden proces pomocniczy nie zostaje, te same klatki co dziś; dopuszczalny koszt otwarcia i pamięci ustala koordynator w zleceniu.

**Powrót do Instant Replay:** jeżeli dla obu dróg wystarczy B albo C, jedno zadanie wdrożeniowe zamyka L-383 i kolejnym jest optymalizacja Instant Replay (L-332: czas przygotowania klipu, głównie dźwięk). L-383 dotyczy odczytu plików, a nie nagrywania, więc koordynator może też dopuścić pracę nad L-332 równolegle; wydanie programu nadal czeka na L-383.

### 18.5 Retrospektywa

- Odstępstwo dla jednej znanej usterki zapisuje się z zakresem i skutkiem, a nie przez zmianę progu.
- Pomiar drogi otwierania nie mówi, jak często używa jej okno; te dwie rzeczy opisano osobno.
- To kolejna próba zatrzymana przez inny test z ukrytym założeniem czasowym (L-379, L-380, L-382, L-384). Przegląd takich założeń przed następnym łańcuchem byłby tańszy niż kolejne próby.

### 18.6 Wynik łańcucha

Drzewo `095DB1B1…18D4`, bez zmian w trakcie; migawka `frozen-task057l-20261225`.

| Etap | Wynik | Czas |
|---|---|---|
| prywatność i zakres (194 pliki) | PASS | 27 s |
| quick | **FAIL**: 13 PASS, 1 FAIL (Q-07 debug), 7 N/A trybu quick | 732 s |
| check-docs, test-publication, test-gates, Strict | NOT RUN | — |

Q-22 debug: PASS. Test uchwytów obserwatora plików: 187 → 187. Nieudany test i przyczynę opisuje L-384:

| Znacznik | Od startu |
|---|---|
| pierwszy obraz ze źródła | 0,163 s |
| koder gotowy | 1,696 s |
| koniec sztucznego źródła (1,5 s po gotowości) | ok. 3,2 s |
| początek nagrania ogłoszony | 4,287 s |
| pierwszy obraz nagrania zapisany | brak |

`cargo test` kończy na pierwszym nieudanym zestawie, więc testy kolejnych pakietów po `recording-core` (między innymi `replay-engine`) w tej próbie się nie wykonały. Bramek nie powtórzono, a po próbie zmieniono tylko dokumenty.

## 19. Task 057M — początek nagrania (L-384) i zamknięcie zakresu 052–057M jako commit 49 (D-332, 2026-12-25)

Start: Verify i DiffLive migawki `end-task057l-20261225` PASS, migawka `resume-task057m-20261225`, baza `22be5bc` = `origin/main` = zdalny `main`. Oczekiwania i warunki zatrzymania zapisano przed próbami (`perf-results/task057m/PLAN.md`, poza Git).

### 19.1 Eksperyment

Próbny punkt `FrameFeed::start_step` spowalnia dysk albo zatrzymuje wątek nagrywarki w wybranym kroku. Źródło tworzy numerowane obrazy według własnego harmonogramu i ma kolejkę 3 obrazów, jak przechwytywanie okna. Oczekiwany początek jest liczony z harmonogramu źródła i osi, nie z pliku. Ten sam test uruchomiono na niezmienionym silniku i po poprawce.

| Sytuacja | Przed | Po |
|---|---|---|
| normalny start | oś → `Recording` 10,8 ms (w tym `sync_all` 10,0 ms); początek pełny | 0,002 ms; początek pełny |
| zmiana nazwy manifestu trwa 2 s | 2011 ms; źródło gubi 57 obrazów, z 15 pierwszych brakuje 11 i jest 11 sztucznych powtórek | 0,001 ms; źródło nie gubi nic, 15 z 15 na miejscu, dźwięk zgodny z obrazem |
| zapis manifestu trwa 2 s | nie mierzono osobno (ten sam odcinek) | 0,002 ms; 15 z 15 |
| okno nieruchomieje w trakcie 2 s zmiany nazwy | plik nie dochodzi do ostatniego obrazu | ostatni obraz od slotu 1 |
| wątek nagrywarki stoi 2 s, potem jeszcze 150 ms przed osią | nie mierzono | 15 z 15 |
| Stop w trakcie zmiany nazwy | `Recording` ogłoszone, oś opublikowana | brak osi, `Recording` i klipu |
| koniec źródła w trakcie zapisu lub tuż przed ogłoszeniem | `Recording` ogłoszone, oś opublikowana | brak osi, `Recording` i klipu |
| utrata źródła w trakcie zmiany nazwy | reguła utraty: „źródło zniknęło” | bez zmian |

- **Obserwacja z 057L:** 2,59 s między gotowością a ogłoszeniem, jeden obraz w pliku. **Wynik kontrolowany:** stary scenariusz z 2 s opóźnieniem zmiany nazwy daje dokładnie ten sam FAIL (`first_slot_written` bez znacznika). **Niepotwierdzone:** co opóźniło próbę 057L — dysk czy brak czasu procesora; bez obciążenia cały zapis trwał ok. 11 ms.
- Pierwsza wersja poprawki (oś w slocie otwartym „teraz”) nie przeszła własnego testu: slot 1 pokazał stary obraz 12 zamiast 69, bo początek tego slotu wypadł, gdy kolejka źródła była jeszcze pełna. Dlatego oś zaczyna się na następnej granicy, po opróżnieniu źródła.

### 19.2 Zmiana

Kolejność rozruchu, rozstrzygnięcie wyścigu i granice opisuje [ADR 0071](../adr/0071-recording-startup-readiness.md) (aktualizacja 057M). Pliki: `pipeline.rs`, `segments.rs` (`prepare_manifest` i `PreparedManifest::commit`; `save_manifest` = oba kroki), `feed.rs`, `startup.rs`. `sync_all` i atomowa podmiana zostały.

### 19.3 Testy

- Nowe: początek przy pięciu rodzajach startu (dwa z niezależnym źródłem dźwięku przez `run_live_with_audio`), Stop, koniec i utrata źródła, manifest zablokowany przez inny uchwyt, stan dysku tuż przed zmianą nazwy i tuż po niej, obcy plik `.writing`, zapis w dwóch krokach. Sędzia początku ma własny test ujemny, w tym `[0, 65, …, 104]` i pięć dodatkowych powtórek obrazu 60, które przepuszczały stare asercje.
- Kontrola ujemna: silnik sprzed zmiany nie przechodzi tych testów (tabela wyżej).
- Dwa testy modelu czasu wirtualnego dostały gotowość kodera o jeden slot wcześniej, bo oś zaczyna się na następnej granicy. Oś i wszystkie oczekiwane liczby są te same.
- Testy jednostkowe `recording-core`: 165 PASS w debug i w release. Testy celowane silnika: w debug komplet nowych i zmienionych, przed ostatnimi poprawkami z przeglądu; po nich w debug ponownie Stop w trakcie zmiany nazwy, a w release start po dwóch wstrzymaniach, koniec tuż przed ogłoszeniem, obcy plik i zapis w dwóch krokach. `fmt` i `clippy -D warnings` PASS. Pozostałe testy integracyjne wykonuje łańcuch.
- Niezależny przegląd zmiany (sam odczyt kodu): bez wady blokującej. Wdrożono: sprzątanie własnego `.writing` po nieudanym starcie, ostatni odczyt źródła zawsze po `t0`, sprawdzenie cofnięcia manifestu i ponownego wyboru osi, przywrócenie asercji gotowości.

### 19.4 Przegląd podobnych testów

| Test (`synthetic_recording.rs`) | Rodzaj | Wynik |
|---|---|---|
| `a_live_source_can_end_the_recording_early…` | aktywne nagranie | ten sam błąd; 1,5 s liczone od `Recording` |
| `a_live_source_that_ends_while_the_clock_is_armed…` (60 ms) | przygotowanie | bez zmian: koniec ma wypaść przed osią |
| `after_a_slow_encoder_start…` | aktywne nagranie | ten sam błąd; od `Recording` |
| `recording_is_announced_only_after…` (test z L-384) | aktywne nagranie | od `Recording`, progi bez zmian |
| `repeated_start_stop_cycles…` (cykle 2 i 3, 400 ms) | oba wyniki dozwolone | bez zmian |
| `a_failure_after_the_recording_began…` | aktywne nagranie | od `Recording`; wątek czekający na `.part` zastąpiony zdarzeniem `Recording` |

Gdy `Recording` nie nadejdzie w 15 s, źródło kończy się samo, a test zgłasza FAIL. Niezależny koniec źródła sprawdzają nowe testy Stop i końca oraz `a_live_source_that_ends_before_the_encoder_is_ready…`. W pozostałych pakietach nie ma scenariusza liczonego od gotowości kodera.

### 19.5 Koszt i ograniczenia

- FFmpeg i ffprobe poza bramkami: 118 ze 120. Dlatego pełnych testów integracyjnych nie wykonano przed łańcuchem.
- Bez pulpitu, cudzych okien, mikrofonu i gier. Prawdziwego przechwytywania okna z powolnym dyskiem nie sprawdzano.
- L-383 pozostaje otwarte; REQ-PLY-12 i REQ-NFR-03 nie są zamknięte.

### 19.6 Retrospektywa

- Test, który zatrzymał publikację, wskazał prawdziwą wadę programu, a nie tylko kruchy scenariusz.
- Oczekiwanie liczone z harmonogramu źródła wykryło też błąd w pierwszej wersji poprawki; sama ciągłość numerów w pliku by go nie pokazała.
- Limit wywołań FFmpeg rozplanować przed pierwszą serią: jeden test początku z dekodowaniem to 5–9 wywołań.
- Przy okazji odtworzono w `HANDOFF.md` wpisy 043–057G, wycięte przypadkiem w 057H; źródłem była migawka `frozen-task057g-20261224`.
