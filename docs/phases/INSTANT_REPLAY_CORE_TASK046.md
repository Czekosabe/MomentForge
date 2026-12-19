# Task 046 — rdzeń Instant Replay: model bufora i kontrakt „Save Clip” (raport fazy)

Data: 2026-12-19. Polecenie koordynatora „Tasks 045–048”, D-302/D-303. Budżet `work` 10 000 s, `final` 6 000 s, księga `task046`. Decyzja: D-308. [ADR 0074](../adr/0074-instant-replay-buffer-storage.md) (PROPONOWANY). Crate: `crates/replay-buffer`.

## 1. Dostarczono

| Element | Co | Dowód |
|---|---|---|
| Model bufora | `replay-buffer`: czysty model (`forbid(unsafe_code)`, zero zależności, nie dotyka dysku ani kodera), oś czasu monotoniczna w µs, sesja = jedno źródło, segmenty `Open/Sealed/Damaged/Missing`, rotacja zwracająca listę plików do usunięcia, przypięcia, limity (`history`, `max_bytes`, `max_segments`, `max_saves`), jawne odrzucenie ponad limit | 28 testów reguł |
| Kontrakt Save Clip | `request_save(T, X)` → `resolve_save` → `release_save`: zakres `[T − X, T)`, nic po T, czas eksportu nie przesuwa zakresu, niepełny bufor = jawnie krótszy klip (`head_shortfall`, `tail_shortfall`, `complete`), luka = ciągły odcinek najbliższy T, zapisy nakładające się, przykład 18:25:00 / 18:25:10 jako test | `the_clip_is_exactly_the_last_x_before_the_command` i inne |
| Symulacja | generator deterministyczny (xorshift) i napęd modelu; niezmienniki po każdym kroku, kontrola każdego biletu, **model plików na dysku** (zbiór plików = zbiór segmentów po każdym kroku; wyciek pliku = naruszenie) | 5 testów (8 h symulowanych × 2, 6 ziaren × 2 h, ciasny limit, wydruk liczb) |
| Mutanty | 16 niezależnych mutantów głównych kryteriów | 16/16 wykryte (sekcja 4) |
| ADR 0074 | RAM / dysk / hybryda z tabelą kosztów (arytmetyka, nie pomiar), granice, odrzucone warianty | [ADR 0074](../adr/0074-instant-replay-buffer-storage.md) |
| Plan testu 8 h | plan, zabezpieczenia, instrumentacja — **bez uruchomienia** | [INSTANT_REPLAY_STABILITY_8H.md](../procedures/INSTANT_REPLAY_STABILITY_8H.md) |

**Funkcja nie jest dostępna dla użytkownika:** crate nie jest podłączony do aplikacji ani do rejestratora (to zakres Task 047/048); nie ma żadnego przechwytywania ani zapisu na dysk.

## 2. Macierz ograniczeń (analiza wstępna §4; nie stosuje automatycznie dawnych odstępstw)

Legenda kolumn: **M** blokuje model bufora · **I** blokuje integrację z rzeczywistym źródłem · **E** blokuje udostępnienie użytkownikowi · **S** blokuje twierdzenie o stabilności · **—** niezależne. „x” = blokuje; w nawiasie krótkie uzasadnienie. Żadne ograniczenie nie blokuje modelu M (czysta logika, bez źródła).

| ID | Treść w skrócie | M | I | E | S | Uwaga |
|---|---|---|---|---|---|---|
| L-205 | zmienność braków obrazów przy źródle o częstotliwości wyjścia (1080p60, okno) | | | x | x | jakość materiału w buforze = jakość nagrania; granica 0,5 % / cel 0,25 % bez zmian |
| L-250 | wrażliwość regresji 1080p60 na obciążenie | | | x | x | pomiary tylko na własnych źródłach |
| L-263 | REG-34-I 4 × FAIL (Window Picker, 1080p60) | | | x | x | nie dziedziczymy odstępstw D-266/D-279/D-281/D-284/D-290 |
| L-273 | regresja UI PL/EN — skrypty historyczne a język systemu | | | | | niezależne; wpływa na sposób testowania Task 048 (generacje PL/EN jawnie) |
| L-274 | głębszy bufor wygładzający — odrzucony | | | | | decyzja koordynatora: nie przywracać |
| L-282 | adaptacja fazy slotu niezweryfikowana w reżimie ciężkim | | | | x | |
| L-284 | czas startu kodera zmienny, dwumodalny | | x | x | | start IR = „Preparing” (REQ-REC gotowość kodera, ADR 0071); pierwszy klip dopiero po gotowości |
| L-286 | reżim ciężki WGC — porównanie nierozstrzygnięte | | | x | x | |
| L-287 | slot 0 = obraz rozgrzewający | | x | x | | rozliczyć przed udostępnieniem: pierwszy segment sesji zawiera obraz niepochodzący ze źródła — klip nie może go zawierać; ograniczenie przycięcia początku (Task 047) |
| L-288 | K7-CPU workera FAIL (+18 %) | | | | x | koszt IR mierzony osobno (Task 047 §5.4) |
| L-298 | FAIL synchronizacji audio w długim przebiegu | | x | x | x | dotyczy niezależnych ścieżek audio w IR; weryfikacja na syntetycznych sygnałach (Task 047 §5.3) |
| L-299 | kryterium nachylenia pamięci wrażliwe na skok alokacji | | | | x | kryterium 8 h IR musi to uwzględnić (regresja na oknie bez skoków jawnych, nie osłabianie progu) |
| L-300 | `.part/.pcm` usuwane także przy usterce | | x | x | | dla bufora: usuwanie segmentów tylko przez rotację/zwolnienie; usterka nie kasuje materiału przypiętego |
| L-301 | `startup_done` — odrzucony wiersz → „anulowany start” | | | x | | stan UI IR musi czytać rzeczywisty backend (Task 048) |
| L-302 | straż skrótu blokuje szybkie stop→start | | | x | | skróty IR: powiązać straż z generacją (Task 048) |
| L-303 | `MANIFEST_FORMAT` bez zmiany | | | | | indeks bufora z wersją formatu od początku |
| L-304 | test zimnego startu (1 z 5) | | | | | niezależne; test, nie produkt |
| L-306 | transport znaczników czasu niewykazany (NUT/libavformat) | | x | | | nie blokuje bufora (decyzja koordynatora); badanie cięcia na CFR + Slots w Task 047 |
| L-307 | K4/K7: granica audio i odzyskiwanie po zabiciu kodera | | x | x | | eksperyment granic klipu (warianty A–E) w Task 047 |
| L-308 | ukryty pre-roll (59 obrazów) i brak weryfikacji w odtwarzaczach | | x | x | | weryfikacja fizycznej obecności obrazów i dźwięku niezależnie od `elst`; odtwarzacze niedostępne = NOT RUN |
| L-309 | rozmiar CBR VFR; NOT RUN: 1080p60 > 120 s, wielogodzinne, B-klatki | | x | | x | limity bufora liczone z CBR; rozmiar pliku z VFR nieobjaśniony — bufor opiera się na CFR |

**Wnioski.** (1) Model bufora (Task 046) nie ma przeszkód i jest gotowy do niezależnej weryfikacji. (2) Integracja z rzeczywistym źródłem (Task 047) jest ograniczona przez L-284, L-287, L-298, L-300, L-306…L-309: wykonywana na źródłach syntetycznych i własnych oknach testowych. (3) **Udostępnienie użytkownikowi jest zablokowane** przez L-205, L-250, L-263, L-284, L-286, L-287, L-298, L-301, L-302, L-307, L-308 — nie wystawiamy funkcji (REQ-REP, D-109): UI Task 048 działa na kontrolowanym backendzie testowym, a przełącznik funkcji produkcyjnej pozostaje wyłączony (stała `INSTANT_REPLAY_RELEASED = false`, wprowadzana w Task 048). (4) Twierdzenie o stabilności (S) wymaga rzeczywistego testu 8 h (Phase 07) — plan i instrumentacja w Task 047, bez uruchamiania.

## 3. Przypadki niezawodności (§4): pokrycie

| Przypadek | W modelu | Dowód | Poza modelem (Task 047/048) |
|---|---|---|---|
| dysk pełny / brak pamięci | odmowa jawna `ResourceLimit` zamiast gubienia; przypięte segmenty nietknięte | `when_nothing_can_be_rotated_out…`, `when_a_limit_binds…`, symulacja ciasnego limitu | rzeczywisty brak miejsca / OOM: **NOT RUN** |
| awaria kodera | otwarty segment zamykany na tym, co zapisano (`seal`); nieczytelny → `Damaged` | `a_damaged_segment_is_a_gap…` | zabicie rzeczywistego kodera: **NOT RUN** (Task 047) |
| awaria procesu / restart | segmenty z dysku = sesja nieaktualna: nigdy klip, zwrot do usunięcia | `after_a_restart_found_segments…`, symulacja z restartami | zabicie rzeczywistego procesu: **NOT RUN** |
| uszkodzony / brakujący segment | luka; klip = ciągły odcinek najbliższy T | `a_damaged_segment…`, symulacja (uszkodzenia 1/400, braki 1/700) | |
| uszkodzony / zgubiony indeks | jak restart (`adopt_stale`) | j.w. | format indeksu na dysku: Task 047 (z wersją formatu, L-303) |
| błąd kopiowania | `mark_damaged` + `release_save(Failed)`; następny klip pomija segment | `a_copy_error_marks…` | |
| zmiana / utrata źródła | nowa sesja; stare segmenty nieaktualne, chronione tylko dla przyjętych zapisów | `a_source_change_never_mixes_history…`, `sessions_are_independent…` | wykrycie utraty źródła: Task 047 |
| zapis anulowany | zwolnienie przypięć, rotacja | `pinned_segments_survive…`, symulacja (10 % anulowań) | |
| zamknięcie aplikacji w trakcie zapisu | `end_session` zostawia tylko to, co trzyma zapis, do zwolnienia | `ending_the_session_keeps_only…` | rzeczywiste zamknięcie: **NOT RUN** |
| równoległe żądania | do `max_saves`, przypięcia z licznikiem; podwójne zwolnienie = błąd | `overlapping_saves…`, `the_number_of_saves_is_limited…` | |
| nieprawidłowa długość | `InvalidLength` (0 lub > historia) | `invalid_requests_are_refused` | |
| zmiana długości historii | krótsza zwalnia od razu, dłuższa nie przywraca | `history_changes_shorten…`, `lowering_the_limit_below…` | |
| brak uprawnień do katalogu | model nie zapisuje; błąd zapisu zgłasza potok jako awarię segmentu | — | **NOT RUN** (Task 047) |
| powtórzone polecenie / brak materiału | dwa niezależne zapisy; brak materiału = `NothingToSave`, nigdy pusty klip | `a_repeated_command_is_two_saves…` | odrzucanie powtórzeń klawisza: Task 048 |

## 4. Wyniki

| Kontrola | Wynik |
|---|---|
| `cargo test -p replay-buffer` | PASS: 28 testów reguł + 5 testów symulacji (8 h × 2, 6 ziaren × 2 h, ciasny limit, wydruk liczb) |
| clippy `-D warnings` (`--all-targets`) | czysto |
| Symulacja 8 h, scenariusz domyślny (5 min, 20 Mb/s, segment 1 s, zapis co ≈ 90 s; ziarno 1) | 28 800 segmentów, 291 zapisów (290 pełnych, 1 jawnie krótszy — pierwszy, przed zapełnieniem historii), 0 naruszeń; szczyt: 823 MB, 322 segmenty, 3 równoczesne zapisy (limit 8) |
| Symulacja 8 h z usterkami (uszkodzenia 1/400, braki 1/700, zmiana źródła co ≈ 30 min, restart co ≈ 90 min; ziarno 7) | 20 zmian źródła, 7 restartów, 714 zapisów (484 pełne, 230 jawnie krótsze), 0 naruszeń; szczyt: 937 MB, 366 segmentów, 5 zapisów |
| Mutanty (niezależne; skrypt `perf-results/task046/mutants.py`) | M1 rotacja ignoruje przypięcia; M2 oczekujący zapis nie chroni danych; M3 klip zaczyna się przed T−X; M4 zwolnienie zdejmuje wszystkie przypięcia; M5 stare sesje zostają; M6 luka nie kończy odcinka; M7 limit bajtów nieegzekwowany; M8 `head_shortfall` liczy ogon podwójnie; M9 segmenty po restarcie nie wracają do usunięcia; M10 limity nie działają po zwolnieniu; M11 długość ponad historię dozwolona; M12 przypięcia niepoliczone; M13 klip bez czekania na T; (z przeglądu) M14 odrzucony `append` gubi ewikcje, M15 zdublowany numer segmentu po restarcie liczony dwa razy, M16 `NothingToSave` zostawia zapis i jego slot — **16/16 wykryte** |

Dwa pierwsze mutanty „M3 klip wykracza poza T” i „M8 `complete` ignoruje ogon” **przeżyły**: po analizie okazały się równoważne semantycznie (koniec odcinka jest już ograniczony przez `run()`, a niezerowy ogon zawsze wymusza krótszy klip), więc nie są lukami testów; zastąpiono je mutantami niezależnymi (M3, M8 powyżej) i dodano asercję `head_shortfall == 0` w teście ogona. Pierwsze przebiegi zawierały też 3 testy niezgodne z moją implementacją (limit bajtów i zdarzenie źródła): poprawiono implementację (egzekwowanie limitów po zwolnieniu przypięć) i podzielono jeden test na dwa; asercji nie osłabiono.

## 4a. Niezależny przegląd kodu (skill `code-review`, poziom medium; 6 uwag)

| # | Uwaga | Ocena | Działanie |
|---|---|---|---|
| 1 | Segmenty usunięte przez odrzuconą operację (`append`/`open_segment` → `ResourceLimit`) nigdy nie trafiały do wywołującego: pliki zostawały na dysku, rozliczenie bajtów rozjeżdżało się z dyskiem | **zasadna, ważna** | kolejka odroczonych ewikcji (`take_evicted` + dołączanie do następnej operacji zwracającej ewikcje); test `evictions_made_by_a_refused_operation_are_still_reported`; symulacja ma teraz model plików na dysku; mutant M14 |
| 2 | `mark_damaged`/`mark_missing` na otwartym segmencie czyścił „otwarty”, wbrew komentarzowi | **zasadna, ważna** | zachowanie zostawione (plik otwartego segmentu może się zepsuć w trakcie zapisu), dokumentacja i komentarz poprawione: następny `append`/`seal` → `SegmentNotOpen`, pisarz otwiera nowy segment; test `the_open_segment_that_breaks_is_a_gap…` |
| 3 | `adopt_stale` przy zdublowanym numerze segmentu liczył bajty dwa razy | **zasadna, ważna** | duplikat nie wchodzi do modelu, ale wraca do usunięcia; test + mutant M15 |
| 4 | Klip na początku sesji (T < X) raportował `head_shortfall` jak utratę historii | zasadna (drobna) | nowe pole `before_session`: część braku sprzed początku sesji (nic nie rotowano); `complete` pozostaje fałszem (REQ-REP-12: krótszy klip nie jest pełnym X-minutowym); test |
| 5 | `NothingToSave` zostawiał zapis i slot do jawnego `release_save` | zasadna (drobna) | automatyczne zakończenie zapisu; test + mutant M16 |
| 6 | `enforce_limits` pomijając przypięte może usuwać środek historii (dziura) | zasadna (drobna) | licznik `history_split`; zachowanie (kontynuacja przechwytywania ponad dziurą) zachowane i udokumentowane; test |

## 5. Odstępstwa i uczciwe uwagi

- **Symulacja nie jest testem stabilności.** Model nie zawiera kodera, przechwytywania, dysku, GPU ani zegara ściennego; rzeczywisty test 8 h (Phase 07) pozostaje obowiązkowy i **NOT RUN** (plan gotowy).
- Wartości kosztów nośnika w ADR 0074 (RAM / dysk / hybryda) są **arytmetyką** z przepływności CBR, nie pomiarem; pomiar zapisu ciągłego i czasu dostępności klipu to Task 047.
- Model zakłada, że wywołujący zgłasza uszkodzenia i usuwa pliki wg zwracanych list; **brak** tego po stronie potoku (np. zignorowana lista `Evicted`) oznaczałby wyciek plików — wymóg dla Task 047 (test: liczba plików = liczba segmentów modelu).
- `history_shortened` liczy sytuacje, w których limit bajtów skrócił historię poniżej ustawionej; w obu symulacjach 0.
- Nie ma jeszcze indeksu na dysku ani formatu segmentu (Task 047).

## 6. Retrospektywa (≤ 10 linii)

1. Mutanty „równoważne” ujawniają redundantne zabezpieczenia w kodzie: `run()` i `resolve_save` ograniczały koniec klipu dwukrotnie; zostawiono (obrona w głąb), ale test zależy teraz od realnych mutacji.
2. Reguła „przyjęty, nierozwiązany zapis chroni dane” (a nie tylko przypięcie po rozwiązaniu) była potrzebna dopiero po scenariuszu zmiany źródła; testy scenariuszowe znalazły ją szybciej niż analiza.
3. Symulacje o stałym ziarnie dają powtarzalność; liczby szczytów (823/937 MB) zgadzają się z arytmetyką ADR (750 MB historii + zapas).
4. Pierwsze przebiegi testów wykryły trzy błędy implementacji przed jakimkolwiek mutantem: kolejność „najpierw testy reguł, potem symulacja” się opłaca.
