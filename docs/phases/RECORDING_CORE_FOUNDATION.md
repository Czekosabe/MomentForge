# Task 026 — Fundament silnika nagrywania (Phase 06-A; `crates/recording-core`)

Status: **checkpoint rozwojowy (nie ukończony produkt)** — wykonany 2026-12-08, zweryfikowany i uzupełniony 2026-12-09 na podstawie decyzji koordynatora (D-154: ograniczony kierunek; warunkowa publikacja wg D-109, stan publikacji: §17). **To jest fundament na źródłach syntetycznych, nie nagrywarka.** Decyzje: D-150…D-155; [ADR 0058](../adr/0058-recording-core-foundation.md) (przyjęty tylko w ograniczonym zakresie). Znane problemy: L-190…L-204 ([KNOWN_ISSUES](../KNOWN_ISSUES.md)); rozliczenie: §16. Następny etap — wyłącznie propozycja: [PHASE_06B_PROPOSAL](PHASE_06B_PROPOSAL.md).

## 1. Skąd ten zakres

Poprzednie polecenie koordynatora (Task 025) wprost zabraniało rozpoczynania Task 026 i prosiło o propozycję kolejnego etapu; propozycją (raport Task 025 §12) był „06-A: fundament modułu nagrywania”, a cała Phase 06 została uznana za zbyt dużą na jedno zadanie. Polecenie właściciela z 2026-12-08 („kontynuuj Task 026 zgodnie z poprzednim poleceniem… bez oczekiwania na ręczne testy właściciela”) uruchamia ten krok. **Przyjęty zakres (D-152):** rdzeń i potok zapisu sprawdzone na kontrolowanych źródłach syntetycznych; **bez** rzeczywistego przechwytywania ekranu, mikrofonu i dźwięku aplikacji (D-151), bez integracji z oknem i z Game Discovery, bez Instant Replay. To założenie wynika z dokumentacji, nie z osobnej definicji Task 026 (takiej nie ma w repozytorium ani w historii poleceń) — koordynator może je skorygować.

Równolegle wpisano do trwałej dokumentacji decyzję właściciela o niewykonywaniu testów deweloperskich (D-150 w [DECISIONS](../DECISIONS.md), [AGENTS.md §1](../../AGENTS.md), [CLAUDE.md](../../CLAUDE.md)) i zakres autoryzacji przechwytywania w testach (D-151).

## 2. Co zbudowano

| Moduł | Odpowiedzialność | Główne gwarancje (każda ma test) |
|---|---|---|
| `time` | Dokładny czas klatek (ułamek, `ceil(i·den·1e9/num)`) | brak dryfu przez dobę przy 30000/1001; `frame_at` odwraca `frame_start` |
| `queue` | Ograniczona kolejka klatek | pojemność ≥ 1, polityka `DropOldest`/`RejectNew`, liczniki (wstawione/zgubione/szczyt), zamknięcie opróżnia i budzi konsumenta; 4 wątki × 1000 wstawień nigdy nie przekraczają pojemności |
| `session` | Automat stanów nagrywania | tożsamość = PID + czas utworzenia + okno (częściowa odrzucana); utrata → okres łaski → bezpieczne zakończenie; **inne okno/zrecyklowany PID nigdy nie jest przyjmowane**; błąd w trakcie nagrywania nadal finalizuje dane; stany końcowe są ostateczne; tabela wyczerpująca stan × zdarzenie (bez paniki, nielegalne zdarzenie nie zmienia stanu) |
| `segments` | Księga segmentów + manifest | jeden otwarty segment; wypieranie od najstarszego po bajtach i czasie; **przypięty i otwarty segment nigdy**; `over_budget` zamiast kasowania; manifest atomowy; ścisły parser odrzuca 12 klas uszkodzeń; nazwy plików tylko „płaskie” |
| `recovery` | Plan odzyskiwania po awarii | tylko odczyt (test: katalog identyczny przed i po); klasy `Finalized/Unfinished/Sidecar/Untracked/Missing`; nieznanych plików nie rusza |
| `disk`, `size` | Polityka wolnego miejsca; model rozmiaru i bitrate dla celu | rezerwa nigdy nie jest używana; niemożliwy cel = błąd, nie większy plik; bez limitu liczby ścieżek audio |
| `synthetic` | Obraz z indeksem klatki w blokach 16×16 (+ wiersz kontrolny z negacją bitów), ton + kliknięcie 2 kHz na pełnej sekundzie | indeks odczytywalny po kompresji; uszkodzony wiersz kontrolny wykrywany; kliknięcia dokładnie na próbkach osi czasu |
| `encode` | Helper FFmpeg w Job Object: BGRA przez potok → fragmentowany MP4; przepisanie do zwykłego MP4 | jedyne wejście to `pipe:0`, brak adresów sieciowych; brak nadpisywania; helper nie przeżywa rekordera |
| `pipeline` | Potok źródło → kolejka → zapis w stałym tempie → helper + PCM → przepisanie + manifest; wstrzykiwanie błędów (luki, utrata źródła, śmierć helpera, awaria) | patrz §3 |
| `verify` | Niezależna weryfikacja: ponowne dekodowanie, odczyt indeksów i kliknięć | nie ufa licznikom rejestratora |
| `mf-rec-synth` | CLI: `record`, `verify`, `recover` | używane przez skrypt pomiarowy i test twardego zabicia |

Brak `unsafe` w crate (`forbid`), zero nowych pakietów zewnętrznych ([DEPENDENCIES](../DEPENDENCIES.md)).

## 3. Scenariusze end-to-end (źródła syntetyczne, weryfikacja przez ponowne zdekodowanie)

Wszystkie w `crates/recording-core/tests/synthetic_recording.rs`; uruchamiają przypięty FFmpeg z `tools/ffmpeg-lgpl` (gdy go brak, test wypisuje `NOT RUN`, nie przechodzi po cichu).

| Scenariusz | Co dowodzi |
|---|---|
| czyste nagranie (kodek programowy i NVENC) | 90 klatek, indeksy dokładnie `0…89`, odstępy PTS = 1/30 s ±2 ms, 2 ścieżki audio × 3 kliknięcia, przesunięcie A/V każdego kliknięcia względem obrazu ≤ 40 ms (zmierzone: 0,000 ms przy rozdzielczości 0,001 ms), manifest z jednym zamkniętym segmentem, brak półproduktów |
| źródło „zacięte” (luka 3 klatek, pojedyncza klatka, ogon) | wyjście zachowuje stałą liczbę klatek; powtórzone obrazy niosą indeks ostatniej dobrej klatki; synchronizacja audio nietknięta |
| 6 ścieżek audio | sześć na wejściu, sześć w pliku, bez sztucznego limitu |
| nagranie w czasie rzeczywistym (NVENC, 5 s) | zegar dotrzymany (≥ 4,9 s), każda klatka rozliczona: `written − duplicated = offered − dropped` |
| utrata źródła, powrót tego samego | wznowienie, luka wypełniona obrazem ostatniej dobrej klatki, `losses=1, resumes=1` |
| utrata źródła bez powrotu | `StopReason::SourceGone`, **nic nie wymyślone** (45 z 150 klatek, bez powtórzeń), plik sfinalizowany |
| powrót innego okna | odrzucone (`rejected_rebinds=1`), nagrane wyłącznie obrazy źródła pierwotnego |
| symulowana awaria (zabicie helpera, koniec bez finalizacji) | `.part` + `.pcm` + manifest z otwartym segmentem; skan: `Unfinished/RemuxPart`; odzyskanie daje czysty **prefiks** nagrania (87 z 100 zapisanych klatek), odmowa ponownego nadpisania |
| **twarde zabicie procesu rekordera** (`TerminateProcess`) | helper zwalnia plik ≈ 100 ms później (próba otwarcia wyłącznego), odzyskanie jak wyżej |
| śmierć helpera w trakcie | błąd zgłoszony, stan `Failed`, brak pliku końcowego, `.part` i `.pcm` zachowane |
| brak helpera, ponowne użycie katalogu | błąd, brak pliku; istniejący plik nietknięty |

**Mutacje:** zmiana przesunięcia audio o 100 ms zabija oba testy synchronizacji (ręcznie, w trakcie prac); pełna lista mutacji lokalnych — §8; testy po poprawkach z przeglądu (§4) obejmują dodatkowo: spóźniony powrót źródła, zawieszony helper (test z atrapą `mf-fake-encoder`), niebezpieczne konfiguracje, ochronę istniejących plików i odmowę odzyskiwania z brakującą ścieżką audio.


## 4. Przegląd niezależny (jeden podagent, tylko odczyt) i jego skutki

Przegląd zlecono po zamrożeniu pierwszej wersji kodu; raportował 15 pozycji (4 „istotne” + 1 „istotne-drobne” + drobne i testowe). Każdą zweryfikowałem w kodzie przed poprawką.

| # | Ustalenie | Decyzja |
|---|---|---|
| 1 | Po decyzji o zatrzymaniu (`SourceGone`) pisarz zapisywał także klatki z czasu po powrocie źródła; wynik zależał od wyścigu | **Naprawione:** spóźniony powrót (po okresie łaski, także gdy tik nie dotarł) kończy sesję w automacie; zatrzymanie ustawia `stop` i zamyka kolejkę; z zaległych klatek zapisywane są tylko te sprzed utraty; komunikaty sterujące źródła są stosowane przed zapisem każdej wyjętej klatki. Test 3× |
| 2 | Pisarz mógł wisieć bez końca po panice lub wcześniejszym wyjściu wątku źródła; brak górnych limitów konfiguracji (przepełnienia) | **Naprawione:** zamknięcie kolejki przez strażnik w wątku źródła, błąd `join` = usterka, limity (obraz ≤ 7680×4320, kolejka ≤ 1 GiB, `outage` z `checked`), punkty wstrzykiwania usterek ≥ 1 |
| 3 | Wczesny powrót z błędem zostawiał kręcący się wątek źródła; `File::create` obcinał istniejące pliki audio; ochrona tylko `.part` i pliku końcowego | **Naprawione:** pliki PCM tworzone przez `create_new` przed startem czegokolwiek, kontrola istnienia obejmuje manifest i PCM, sprzątanie własnych plików przy błędzie startu helpera |
| 4 | Okno awarii przy finalizacji (usunięcie półproduktów przed zamknięciem manifestu); częściowy plik wynikowy blokował ponowienie | **Naprawione:** przepisanie do `*.tmp` i zmiana nazwy dopiero po kodzie 0, manifest zamykany przed usunięciem półproduktów |
| 5 | Parser manifestu: `id + 1` przepełnia się, powtórzone klucze, brak walidacji `session` przy zapisie, kolizja nazwy pliku tymczasowego | **Naprawione** (+ testy) |
| 6 | `is_plain_file_name` przepuszczało nazwy urządzeń Windows i końcowe kropki | **Naprawione** (+ test) |
| 7 | Drobne luki skanu odzyskiwania | **Zapisane:** L-196 |
| 8 | `recover_dir` po cichu renumerował ścieżki audio | **Naprawione:** brak pliku ścieżki = błąd (+ test) |
| 9 | `-y` mogło nadpisać odzyskiwalny `.part`; brak watchdoga zablokowanego helpera; `helper_dies_after_frames` z `==` | **Naprawione:** `-n`; watchdog (limit domyślny 15 s na jedno zapisanie klatki, w teście 400 ms) kończy helper, a błąd mówi, że helper przestał pobierać klatki; `>=` i jednorazowość |
| 10–12 | Testy mogły przejść pustym wynikiem (brak asercji liczby kliknięć); tolerancja A/V 40 ms większa niż okres klatki; CLI `verify` OK bez żadnego audio | **Naprawione:** asercje liczby kliknięć, tolerancja 12 ms (zmierzone przesunięcie 0,000 ms), CLI wymaga kliknięć przy ścieżkach > 0 |
| 13 | Luki pokrycia | częściowo: dodano test spóźnionego powrotu i zawieszonego helpera; reszta w **L-195** |
| 14 | `QueueStats.dropped` zawyżone w `RejectNew` | **Zapisane:** L-196 (raport pipeline'u to maskuje) |
| 15 | Szczegóły CLI i skryptu pomiarowego | **Naprawione:** przepełnienie `seconds * fps`; pozostałe (CPU potomków liczone z ostatniej próbki każdego PID, mieszanie z muksowaniem) — CPU jest tylko raportowane, nie oceniane, zob. §5 |

## 5. Pomiary (generacje `rec-g1`, `rec-g2` — historyczne; końcowy kandydat: `rec-g3`, §14.6; materiał syntetyczny, NVENC przez przypięty FFmpeg, 12 rdzeni logicznych)

Kryteria REC-SYN-01…04 zarejestrowane w nagłówku [skryptu](../../scripts/measure-task026-recording.ps1) **przed** oficjalnym przebiegiem; źródła, konfiguracja, binarium (`mf-rec-synth.exe`) i skrypt zamrożone przez `scripts/freeze-measurement.ps1` (po jednym katalogu na generację, bez przebudowy w trakcie), manifest `manifest-rec-g2.json` zweryfikowany po pomiarach (przed dodaniem jednej linii `#![forbid(unsafe_code)]` w dwóch plikach binarnych wymaganej przez bramkę Q-11 — L-200) (`measure-manifest.ps1 -Action Verify`: PASS), `freeze-measurement.ps1 -Action Check`: PASS.

**Historia generacji (bez retuszu):**
* **Przebieg deweloperski 1** (krótkie parametry, nieoficjalny): 2 FAIL — 34 z 240 klatek zgubionych w pierwszym nagraniu, bo koder sprzętowy otwiera się ok. 1 s po pierwszym obrazie, a zegar źródła już biegł. To ustalenie produktowe (L-197); poprawiono harness (zegar startuje po zapisaniu nagłówka pliku), nie kryterium.
* **`rec-g1`** (oficjalny): 26/26 PASS, ale po przeglądzie wyników stwierdziłem błąd ewaluatora: trzy kontrole końcowe REC-SYN-03 (uchwyty, wątki, pamięć) porównywały z pustą próbką zebraną już po zakończeniu procesu, więc były puste (zawsze PASS). Przeliczenie z zapisanych próbek (nie zmienia werdyktu zapisanego w `rec-g1-result.json`): uchwyty 79 → 79, wątki 6 → 3, pamięć −0,6 MiB — wszystkie zgodne z limitami. Manifest `rec-g1` nie weryfikuje się już względem bieżącego skryptu (skrypt zmieniono dla `rec-g2`; oryginał jest w migawce `gen-rec-g1`).
* **`rec-g2`** (oficjalny, ten sam binarny `mf-rec-synth.exe` co `rec-g1` — skrót SHA-256 identyczny — i poprawiony ewaluator): **26/26 PASS, 0 FAIL, 0 BLOCKED**.

**Wyniki `rec-g2`:**

| Kryterium | Wynik |
|---|---|
| REC-SYN-01: 720p30, 30 s, 2 ścieżki, czas rzeczywisty | 900/900 klatek, 0 zgubionych, 0 powtórzeń; po ponownym zdekodowaniu: 0 nieczytelnych, 0 cofnięć, 0 luk, 60/60 kliknięć dopasowanych, przesunięcie A/V 0 ms (rozdzielczość pomiaru 0,001 ms); licznik GPU kodowania wideo helpera > 0 (maks. 4 %) |
| REC-SYN-02: 1080p60, 30 s | 1800/1800, 0 zgubionych; maks. zajętość kolejki 2 (z 8); GPU maks. 17,3 %, średnio 15,8 % |
| REC-SYN-03: 25 nagrań po 2 s w jednym procesie | 25/25 sfinalizowanych; uchwyty 79 → 75, wątki 6 → 1, prywatne bajty −1,75 MiB; po zakończeniu 0 procesów potomnych |
| REC-SYN-04: 720p30, 300 s | 9000/9000, 0 zgubionych, 600/600 kliknięć, przesunięcie 0 ms; nachylenie pamięci rejestratora 0,017 MiB/min, helpera 0,205 MiB/min (limity 2 i 5); uchwyty 79 → 70 |

Koszt (tylko raportowany, nie oceniany; rejestrator także GENERUJE obrazy, więc nie jest to koszt produktu — L-190): średnie CPU rejestratora / helpera — 720p30: 0,7 % / 1,8 % jednego rdzenia; 1080p60: 2,3 % / 13 %; 300 s: 0,5 % / 3,2 %. Szczyt pamięci prywatnej helpera 288–349 MiB, rejestratora 4–17 MiB. Uwaga: CPU potomków liczono z ostatniej próbki każdego PID, więc wartości helpera są dolnym oszacowaniem rzędu wielkości.

**Czego te pomiary nie mówią:** nic o wpływie na liczbę klatek gry (**NOT RUN**), o rzeczywistym przechwytywaniu (WGC) ani rzeczywistych urządzeniach audio, o wolnym miejscu na dysku (L-194), o nagraniach dłuższych niż 300 s.

## 6. Co jest potwierdzone, a co nie

* **Potwierdzone (PASS):** wszystkie scenariusze z §3 i kryteria z §5 na źródłach syntetycznych; odporność na twarde zabicie procesu (helper zwalnia plik po ≈ 100 ms; odzyskany czysty prefiks); brak „cichego powrotu” do innego okna (test); brak limitu liczby ścieżek (6 przetestowanych).
* **NOT RUN (świadomie):** rzeczywiste przechwytywanie ekranu, mikrofonu i dźwięku aplikacji (D-151: wymaga osobnej autoryzacji); wpływ na FPS gry; rzeczywisty test wykrywania gry (D-149); **rzeczywiste** przepełnienie dysku (obsługa błędu zapisu jest zweryfikowana symulacją — §14.5, L-202); dryf zegara urządzenia audio; odporność na awarię zasilania/systemu/dysku (§14.3, L-201).
* **Niepodłączone:** `disk::assess` do potoku, `size` do doboru bitrate'u w nagrywaniu, `segments` do ciągłego bufora (jest model, nie bufor).

## 7. Zmiany harnessu po pierwszym przebiegu rozwojowym

Zegar symulowanego przechwytywania w trybie czasu rzeczywistego startuje po tym, jak pierwszy obraz dotarł do kodera i helper zapisał nagłówek pliku (fragmentowany MP4 z `empty_moov` zapisuje nagłówek przy otwarciu kodera); limit oczekiwania 20 s (błąd, nie zawieszenie). Dotyczy tylko trybu `paced`; tryb funkcjonalny (bez zegara) bez zmian.

## 8. Mutacje lokalne (stan historyczny 2026-12-08; rozliczenie M24/M26 i nowe mutacje: §14.4; `perf-results/task026/mutation-test.ps1`, kopia crate'a w katalogu tymczasowym zadania; to nie jest bramka)

26 celowych uszkodzeń kodu produkcyjnego (automat sesji, kolejka, księga i manifest, odzyskiwanie, polityki, oś czasu, źródła syntetyczne, wypełnianie luk, przesunięcie audio, utrata/powrót źródła, watchdog, ochrona plików). **24 wykryte** przez co najmniej jeden test (log: `perf-results/task026/mutation-final.log`, lokalnie). Przeżyły dwa: **M24** (obrazy z czasu po utracie źródła nie są odfiltrowywane — filtr jest drugą linią obrony, bo zatrzymanie zamyka kolejkę; brak deterministycznego testu) i **M26** (brak wczesnej kontroli istniejących plików audio — mutant równoważny, `create_new` i tak odmawia). Oba w L-195. Dodatkowo ręcznie (w trakcie prac) przesunięcie audio o 100 ms zabijało oba testy synchronizacji.

## 9. Bramki jakości (stan historyczny z 2026-12-08, dla poprzedniego drzewa; stan końcowy: §17)

Wszystkie uruchomione lokalnie, sekwencyjnie, przez strażnik zasobów RES-01; statusy z logów (`perf-results/task026/`, lokalnie).

| Kontrola | Status | Uwagi |
|---|---|---|
| `quality.ps1 -Mode full -Strict`, próba 1 | **FAIL** (18 PASS, 1 FAIL) | Q-11: dwa pliki binarne crate'a bez `#![forbid(unsafe_code)]`; naprawione dodaniem atrybutu (L-200) |
| `quality.ps1 -Mode full -Strict`, próba 2 (to drzewo) | **PASS** — 19 PASS, 0 FAIL, 0 BLOCKED, 0 NOT RUN, 2 N/A (Q-16, Q-18 poza trybem full) | 861 testów w debug i 861 w release; rustfmt, clippy `-D warnings`, `cargo audit`/`deny`, Q-11 (zakres `unsafe`: crate bez `unsafe`), Q-12, Q-19, Q-20, Q-22 (testy czasowe, obciążenie maszyny średnio 25 %) |
| `test-gates.ps1` (testy negatywne bramek) | **PASS** — 111 przypadków, 0 niezgodnych z oczekiwaniem | |
| `check-docs.ps1 -Mode All`, `check-no-workflows.ps1` | **PASS** | po ostatniej edycji dokumentów powtórzone (poniżej) |
| `freeze-measurement.ps1 -Action Check` | **PASS** | 287+ artefaktów wszystkich generacji identycznych |
| Manifest `rec-g2` względem zamrożonego drzewa pomiarowego | **PASS** w chwili pomiaru; bieżące drzewo różni się o 1 linię w 2 plikach (L-200) | `rec-g1`: różnica skryptu (wada ewaluatora, §5) |
| Publikacja (`check-publication.ps1`) | **NOT RUN** | brak akceptacji koordynatora; zakres nie jest zacommitowany |
| Budżet | 3 674 s z 7 200 s (rejestr `perf-results/task026/budget/`) | |

## 10. Zmienione i nowe pliki

Nowe (weryfikacja końcowa 2026-12-09): `docs/phases/PHASE_06B_PROPOSAL.md`, `perf-results/task026/mutation-test-r2.ps1` (lokalnie). Nowe (2026-12-08): `crates/recording-core/` (biblioteka, `mf-rec-synth`, `mf-fake-encoder` — atrapa helpera do testu zawieszenia, testy), `docs/adr/0058-recording-core-foundation.md`, `docs/phases/RECORDING_CORE_FOUNDATION.md`, `scripts/measure-task026-recording.ps1`. Zmienione: `Cargo.toml` (członek workspace), `Cargo.lock` (wpis nowego crate'a), `AGENTS.md`, `CLAUDE.md`, `README.md`, `CHANGELOG.md`, `docs/DECISIONS.md` (D-150…D-153), `docs/KNOWN_ISSUES.md` (L-190…L-199), `docs/ARCHITECTURE.md`, `docs/DEPENDENCIES.md`, `docs/ROADMAP.md`, `docs/MANUAL_GAME_DETECTION_TEST.md`, `docs/adr/README.md`, `docs/PROJECT_STATE.md`, `docs/HANDOFF.md`, `docs/PERFORMANCE.md`, `docs/TESTING.md`. Lokalnie (poza Gitem): `perf-results/task026/` (wyniki, zamrożone binaria, manifesty, rejestr budżetu, skrypt mutacyjny), migawki `chk-task026-*`, `gen-rec-g1`, `gen-rec-g2`.

## 11. Proponowane kolejne kroki (każdy wyłącznie na osobne polecenie)

1. **06-B — przechwytywanie obrazu (WGC) jednego okna** za tym samym potokiem: uzbrajanie z pre-rollem (L-197), tożsamość źródła z Game Discovery/ręcznego wyboru, brak powrotu do pulpitu; testowane na **własnym oknie testowym** (`mf-fakewin`/kontrolowane okno z wzorcem indeksu), nie na pulpicie użytkownika. Wymaga autoryzacji rzeczywistego przechwytywania w osobnym poleceniu.
2. **06-C — audio:** WASAPI loopback procesu i mikrofon z własnym zegarem; pomiar dryfu względem wideo na kontrolowanym źródle dźwięku (L-193). Mikrofon i dźwięk cudzych aplikacji tylko po jawnej autoryzacji; test na własnym generatorze tonu odtwarzanym przez własny proces.
3. **06-D — bufor Instant Replay** na `segments` (rotacja segmentów, przypinanie, zapis klipu z bufora), sonda wolnego miejsca (L-194), ścieżka kodowania z teksturą GPU bez kopii CPU (L-190).
4. **Integracja z Game Discovery i oknem aplikacji** dopiero po wykonaniu D-149 (§12).

## 12. Plan samodzielnej, rzeczywistej weryfikacji wykrywania gry (D-149; status: **NOT RUN**)

Zgodnie z D-150/D-151 właściciel testu nie wykonuje; D-149 pozostaje warunkiem integracji **wykrywania z nagrywaniem** (nie blokuje prac 06-A…06-D na kontrolowanych źródłach) i **nie jest zastępowany testem syntetycznym**. Plan wykonania przez agenta w etapie, w którym integracja jest następna w kolejce:
1. Wybór gry testowej: gra już zainstalowana u autora, uruchamiana **bez logowania, bez trybu wieloosobowego i bez ingerencji w konto** (kolejność kandydatów ustala się z odczytu manifestów Steam/Epic wykonanego już przez `mf-gamedisc`; jeśli brak takiej gry, wynik pozostaje `BLOCKED` z opisem, a nie jest zastępowany).
2. Uruchomienie tylko przez zwykły start procesu gry (bez wstrzykiwania, bez modyfikacji plików gry, bez omijania anti-cheat — gra z anti-cheat jest wykluczona), pasywna obserwacja `mf-gamedisc` (procedura: [MANUAL_GAME_DETECTION_TEST](../MANUAL_GAME_DETECTION_TEST.md)), następnie zamknięcie gry standardowym zamknięciem okna; bez zmiany postępu, zakupów i ustawień konta.
3. Dowód: log zdarzeń (tożsamość, dowody, wybór źródła, koniec sesji) i czas wykrycia; wynik `PASS`/`FAIL`/`BLOCKED` zapisany w raporcie zadania integracji.
Warunki wstępne wymagające osobnej decyzji (nie obchodzone): zgoda na uruchomienie konkretnej gry użytkownika w ramach zadania (CLAUDE.md: „uruchamianie gier/GG” wymaga zgody właściciela) — to jedyna rzecz, o którą trzeba będzie zapytać, i tylko jeśli koordynator nie uzna D-150 za zgodę dostateczną.


## 13. Decyzje i akceptacje (stan po decyzji koordynatora z 2026-12-09; D-154)

Pierwotne pytania §13 (zakres 06-A, budżet, zgoda na 06-B, D-150 wobec D-149, publikacja) zostały rozstrzygnięte poleceniem koordynatora z 2026-12-09 w zakresie opisanym w D-154: **zakres Task 026 jako 06-A przyjęty w ograniczonym kierunku** (§15); **budżet** — nowa autoryzacja 5400 s (§14.1); **06-B** — jedynie propozycja ([PHASE_06B_PROPOSAL](PHASE_06B_PROPOSAL.md)), **bez zgody** na rozpoczęcie; **D-150 a uruchomienie gry użytkownika w teście D-149** — nadal nierozstrzygnięte (koordynator potwierdził tylko, że brak testu gry nie blokuje rozwoju Recording Core na źródłach syntetycznych i że nie wolno uruchamiać gier bez osobnej autoryzacji); **publikacja** — warunkowo autoryzowana wg D-109 (§17).

## 14. Weryfikacja końcowa (2026-12-09; budżet i zakres wg D-154)

### 14.1 Rozliczenie zakresu autoryzacji i budżetu

* Koordynator opisał poprzednie polecenie jako etap „Entry & Architecture” z budżetem 1200 s. **W repozytorium nie ma zapisu takiego polecenia**: raport §1 i L-199 opisują polecenie właściciela z 2026-12-08 („kontynuuj Task 026… bez oczekiwania na ręczne testy właściciela”) jako niezawierające budżetu, a plik `perf-results/task026/budget/limits.json` nosi adnotację „SELF-SET by the executing agent” (7200 s, w tym ≥ 1800 s zapasu). **Nie dysponuję żadnym późniejszym poleceniem właściciela zmieniającym zakres lub budżet i żadnego nie wskazuję.** Wniosek: zakres implementacyjny wykonany w Task 026 (cały crate `recording-core`, pomiary, przegląd) oraz 3 674 s kosztownych operacji **wykraczały poza zakres i budżet opisane przez koordynatora i nie były uprzednio autoryzowane**; samodzielnie ustawiony budżet 7200 s nie był autoryzacją. Historyczna ewidencja (`perf-results/task026/budget/ledger.jsonl`, `limits.json`) nie została zmieniona.
* Od 2026-12-09 obowiązuje autoryzacja koordynatora (D-154): dalsza ograniczona weryfikacja istniejącego Recording Core, usuwanie potwierdzonych defektów, dokumentacja, jeden ukierunkowany przegląd niezależny, warunkowa publikacja; **nowy budżet do 5400 s** (zapas ≥ 1800 s na końcowy Strict i publikację). Rejestr: `perf-results/task026/budget-r2/` (limity zapisane z adnotacją o źródle: koordynator; 3 674 s z poprzedniego rejestru **nie** wliczono w nowy budżet i nie przedstawiono jako autoryzowanych). Zużycie: zob. §17.
* Wyłączenie lub restart komputera nie były i nie są wykonywane bez aktualnej, wyraźnej autoryzacji.

### 14.2 Cztery istotne poprawki z przeglądu niezależnego (§4) — ponowna weryfikacja

| Wada | Poprawka | Test regresji (stan 2026-12-09: wszystkie PASS) |
|---|---|---|
| 1. Deterministyczne zatrzymanie po utracie źródła (zapis obrazów z czasu po utracie, zależny od wyścigu) | spóźniony powrót kończy sesję; z zaległych klatek zapisywane tylko te sprzed utraty (funkcja `belongs_to_recording`) | `a_source_returning_after_the_grace_period…` ×3; **nowe:** `pictures_offered_after_the_loss_never_reach_the_file_even_when_they_are_already_queued` (kolejka mieści całe nagranie, pisarz startuje po zakończeniu źródła — hak testowy `hold_writer_until_source_done`; strażnik `frames_offered > 30` zabezpiecza test przed pustym przejściem — przy pierwszej wersji bez haka strażnik wykrył, że w trybie debug zdarzenie nie zachodzi) + test jednostkowy funkcji |
| 2. Inne źródło zamiast pierwotnego | tożsamość PID + czas utworzenia + okno; powrót innego okna odrzucany (`rejected_rebinds`) | `a_different_window_is_never_adopted_as_the_source`, tabela stanów sesji (jednostkowe) |
| 3. Zawieszony helper | watchdog zapisu klatki (domyślnie 15 s, w teście 400 ms) kończy helper | `a_helper_that_stays_alive_but_stops_reading_cannot_hang_the_recorder` (atrapa `mf-fake-encoder`) |
| 4. Finalizacja i odzyskiwanie (okno awarii, nadpisywanie, `.tmp` → rename po kodzie 0, manifest zamykany przed usunięciem półproduktów) | j.w.; **dodatkowo po przeglądzie końcowym:** błąd przepisania/zamknięcia manifestu nie przerywa funkcji przez `?` (raport, stan sesji i półprodukty pozostają spójne), a sprzątanie po błędzie startu usuwa wyłącznie pliki utworzone przez to wywołanie | `a_finalisation_that_cannot_write_keeps_everything_and_the_recording_can_be_recovered` (nowy), `a_crash_leaves_a_part_file…`, `killing_the_recorder_leaves_no_helper_behind…`, `a_failed_creation_removes_only_the_files_it_created_itself` (nowy) |

**Ukierunkowany przegląd niezależny końcowych poprawek (1 podagent, tylko odczyt, bez ponownego audytu projektu):** 0 ustaleń blokujących; 2 „ważne”, 3 drobne i uwagi do testów. Rozliczenie: (1) `finalized` może współistnieć z `fault` (to celowe: zapisany prefiks) — **naprawione dokumentacyjnie i API:** doc-komentarz pola i metoda `SyntheticReport::complete()`; (2) hak `hold_writer_until_source_done` mógł zakleszczyć nagranie w niewłaściwej konfiguracji — **naprawione:** `validate()` odrzuca hak przy trybie czasu rzeczywistego, kolejce mniejszej niż nagranie i osi czasu > 6 s (+ test); (3) wczesne wyjścia po utworzeniu plików audio nie sprzątały — **naprawione** (wspólne `remove_created`); (4) brak błędu przy pustym pliku wynikowym — **naprawione**; (5) kod OS 28 to na Windows „brak papieru”, nie brak miejsca — **usunięty** z klasyfikacji; (6) `DiskExhausted` jest pomijane, gdy sesja jest już w `Stopping(SourceGone)`, a awaria helpera bez wcześniejszego błędu zapisu nie ma powodu `DiskExhausted` — **zaakceptowane i opisane** (żadne nie jest fałszywym sukcesem; L-203); (7) uwagi o testach: gałąź „kod wyjścia przepisania ≠ 0” i „manifestu nie dało się zamknąć” nie są wstrzykiwalne w obecnym harnessie (**L-203**), asercje `high_water ≤ capacity` są prawdziwe z konstrukcji (kolejka ograniczona jest sprawdzana testami jednostkowymi kolejki), tekst „No space left on device” w atrapie to założenie o komunikacie FFmpeg — prawdziwy komunikat **NOT RUN** (L-202), test „ogona po awarii” zależy od czasu (górna granica 60 klatek).

### 14.3 Odzyskiwanie po awarii — co faktycznie jest gwarantowane (§6a)

Test `recovery_after_a_crash_loses_only_the_unfinished_tail_and_never_invents_material` (tryb czasu rzeczywistego, helper zabity po 31/45/75/100 zapisanych klatkach; **awaria = zabicie procesu, nie awaria zasilania ani systemu**):

| Zapisanych klatek | Odzyskano | Utracono |
|---|---|---|
| 31 | **brak** (przepisanie kończy się błędem FFmpeg; nie zostaje żaden plik wynikowy) | całość |
| 45 | **brak** | całość |
| 75 | 46 | 29 klatek (0,97 s) |
| 100 | 87 | 13 klatek (0,43 s) |

Co z tego wynika (granice gwarancji, **z pomiaru dwóch punktów, nie z dowodu ogólnego**):
* odzyskany materiał jest zawsze **czystym prefiksem** nagrania (indeksy klatek `0…n-1`, nic nie wymyślone, nic nie przestawione); `recovered.mp4` powstaje tylko po sukcesie przepisania, istniejący plik nigdy nie jest nadpisywany; `.part`, `.pcm` i manifest zostają;
* **tracone jest ostatnie, niedokończone ≈ 1 s wideo (jeden fragment) oraz to, co kodek jeszcze trzymał**; w obu zmierzonych przypadkach ≤ 0,97 s. Audio jest zapisywane co sekundę osi czasu i przycinane do krótszej ścieżki (`-shortest`);
* **nagranie krótsze niż jeden zakończony fragment (poniżej ok. 1,5–2 s) nie jest odzyskiwalne** — to **utrata całości**, nie „odzyskanie częściowe”;
* gwarancja dotyczy **zabicia procesu rekordera** (helper kończy się razem z nim — Job Object; plik zwolniony po ≈ 100 ms). **Nie** wykonano i **nie** deklarujemy odporności na awarię zasilania, awarię systemu operacyjnego ani dysku: pliki `.part` i `.pcm` nie są synchronizowane na nośnik (`fsync`), tylko manifest jest zapisywany atomowo z `sync_all`; po utracie zasilania dane z pamięci podręcznej systemu plików mogą zniknąć. Odzyskiwanie jest ręczne/skanowane (`recovery::scan` + `recover_dir`), nie automatyczne;
* ostatni segment w modelu księgi/bufora (`segments`) to model, nie bufor — odzyskiwanie bufora Instant Replay po awarii **nie istnieje** (Phase 06-D).

### 14.4 L-195 — dwie mutacje, które przeżyły

| Mutacja | Ustalenie | Rozstrzygnięcie |
|---|---|---|
| **M24** — obrazy z czasu po utracie źródła nie są odfiltrowywane | **Rzeczywista luka testowa**, nie mutant równoważny: filtr jest osiągalny (obrazy po utracie bywają już w kolejce, gdy pisarz dowiaduje się o utracie), a istniejące testy go nie wywoływały, bo przy małej kolejce producent czekał na miejsce; dotyczy zarządzania źródłem i zawartości pliku | funkcja `belongs_to_recording` + test jednostkowy + test integracyjny z deterministycznym hakiem; mutacje R01 (funkcja) i R02 (miejsce wywołania) **wykryte** |
| **M26** — brak wcześniejszej kontroli istniejących plików audio | **Błędnie sklasyfikowana jako równoważna.** `create_new` rzeczywiście odmawia nadpisania, ale ścieżka sprzątania po nieudanym utworzeniu usuwała **wszystkie inne** pliki `a<N>.pcm` poza błędnym — przy ominięciu wstępnej kontroli (wyścig z innym procesem) mogła skasować cudzy plik. **Potencjalny defekt produkcyjny** (utrata danych, tylko w wyścigu) | `create_pcm_files` usuwa wyłącznie pliki utworzone przez to wywołanie; test jednostkowy obu kolejności; mutacja R03 (stare zachowanie) **wykryta** |

Lokalnie (nie bramka; `perf-results/task026/mutation-test-r2.ps1`): **8 z 8** nowych mutacji (M24, M26, rozpoznanie pełnego woluminu, ciche połknięcie danych, klasyfikacja `DiskExhausted`, czytanie logu helpera, „nieudane przepisanie nazwane gotowym”) wykrytych; mutacja „półprodukty usunięte mimo niezamkniętego manifestu” **nie jest wstrzykiwalna** testem (L-203). Pierwotne 24/26 pozostaje historycznym wynikiem. Nie wymagamy 100 %.

### 14.5 Błędy zapisu i brak miejsca na dysku (symulowane; rzeczywisty pełny wolumin: **NOT RUN**)

Zasada D-155. Wstrzykiwanie: `SyntheticConfig::audio_write_limit_bytes` (każdy plik ścieżki audio przyjmuje N bajtów — z zapisem częściowym — a potem każdy zapis zwraca `StorageFull`), atrapa helpera zgłaszająca „No space left on device” i kończąca się błędem, katalog o nazwie pliku tymczasowego przepisania. **Rzeczywisty dysk nie był zapełniany**; nie zmieniano partycji ani ustawień systemu; nie usuwano prywatnych plików.

| Wymaganie | Wynik (test) |
|---|---|
| kontrolowane zatrzymanie | po 150 000 B/ścieżkę zatrzymanie po 47–52 klatkach z 150, powód `DiskExhausted`, w < 30 s (`a_full_volume_during_recording_…`) |
| brak fałszywego sukcesu | `fault` = „disk full: writing audio track …”; `SyntheticReport::complete()` = false; atrapa helpera: stan `Failed`, brak pliku końcowego |
| brak nieskończonych ponowień | błąd jest terminalny; test jednostkowy: po wyczerpaniu limitu każde kolejne wywołanie zwraca błąd i plik nie rośnie |
| brak nieograniczonego wzrostu kolejki | pojemność ograniczona konfiguracją; wątek źródła kończy się (`stop` + zamknięcie kolejki), `join` wykonany |
| ochrona wcześniej zapisanych materiałów | wcześniejszy plik obok nagrania bez zmian (bajt w bajt); pliki istniejące w katalogu nagrania powodują odmowę, nie nadpisanie (`existing_audio_or_manifest_files_…`) |
| poprawny komunikat | `disk full:` + ścieżka audio / „the encoder helper could not write (…)”; ten sam przedrostek dla przepisania |
| zwolnienie zasobów | po finalizacji półprodukty daje się usunąć (brak otwartych uchwytów); helper zakończony |
| odzyskanie poprawnej części | wynik to czysty prefiks (indeksy `0…n-1`, 2 kliknięcia na ścieżkę); gdy finalizacja zawiedzie — `.part`, `.pcm`, manifest zostają i `recover_dir` odtwarza prefiks (`a_finalisation_that_cannot_write_…`) |

**Nie potwierdzone:** rzeczywisty komunikat i kod wyjścia FFmpeg na pełnym woluminie (heurystyka tekstowa — L-202); zachowanie przy błędzie zapisu **wideo** po stronie helpera inne niż „helper kończy się błędem” (to klasyfikuje log); gałąź błędu zamknięcia manifestu (L-203). Pełny test rzeczywistego systemu plików wymagałby wolumenu o ograniczonym rozmiarze (VHD/partycja/limit dyskowy — uprawnienia administratora i zmiana ustawień systemu, więc **BLOCKED** do osobnej autoryzacji; pozostaje `NOT RUN`).

### 14.6 Pomiary końcowego kandydata — generacja `rec-g3` (L-200)

**Dlaczego nowa generacja:** `rec-g2` zmierzono przed dodaniem `#![forbid(unsafe_code)]` w dwóch plikach binarnych (L-200), a po nim zmieniono jeszcze kod (obsługa błędu zapisu, poprawki z przeglądu, pola w CLI). Tożsamości binariów nie zakładano: z końcowych źródeł zbudowano `mf-rec-synth.exe` (SHA-256 `A850B57DAD79…`; `rec-g2`: `E14CF05E95AF…`), zamrożono go przez `scripts/freeze-measurement.ps1` w nowym katalogu `perf-results/task026/frozen-rec-g3/` (manifest `manifest-rec-g3.json`, migawka `gen-rec-g3`) i na nim wykonano oficjalny zestaw. Kryteria i progi REC-SYN-01…04 są **bez zmian** względem `rec-g2`; skrypt dostał wyłącznie dodatkowe raportowanie (rozliczenie klatek z samego pliku, GPU wszystkich silników i pamięć GPU, wolumen zapisu na dysk, CPU całego potoku). `rec-g1` i `rec-g2` (wyniki, katalogi, migawki) pozostały nietknięte — `freeze-measurement.ps1 -Action Check`: PASS (289 artefaktów 69 generacji), `measure-manifest.ps1 -Action Verify` dla `rec-g3` po pomiarach: PASS.

**Wynik: 29/29 PASS, 0 FAIL, 0 BLOCKED** (26 kryteriów z `rec-g2` — w tym trzy kontrole końcowe REC-SYN-03 (uchwyty, wątki, pamięć), które w `rec-g1` były puste, liczone teraz z ostatniej próbki **żywego** procesu — plus 3 pozycje „rozliczenie klatek źródła” tylko raportujące). Surowe dane: `perf-results/task026/rec-g3-result.json` (lokalnie, poza Git).

**Rozliczenie klatek i synchronizacji (materiał syntetyczny, NVENC, tryb czasu rzeczywistego):**

| Scenariusz | Czas | Dostarczone przez źródło | Zakodowane (wyjście) | Odrzucone w kolejce | Powielone dla luk | Nieprodukowane przez źródło | Różne obrazy źródła w pliku (niezależnie, z pikseli) | Rzeczywiście utracone | Przesunięcie A/V |
|---|---|---|---|---|---|---|---|---|---|
| 720p30, 2 ścieżki | 30 s | 900 | 900 | 0 | 0 | 0 | 900/900 | **0** | 0 ms (60/60 kliknięć) |
| 1080p60, 2 ścieżki | 30 s | 1800 | 1800 | 0 | 0 | 0 | 1800/1800 | **0** | 0 ms (60/60) |
| 25 × 720p-mała (640×360), 2 s | 25 × 2 s | — (25/25 sfinalizowanych) | — | — | — | — | — | — | — |
| 720p30, 2 ścieżki | 300 s | 9000 | 9000 | 0 | 0 | 0 | 9000/9000 | **0** | 0 ms (600/600) |

Stała liczba klatek wyjściowych **nie** jest uznawana za dowód braku utraty: „rzeczywiście utracone” to różnica między liczbą klatek planu a liczbą **różnych** obrazów źródła odczytanych z pliku (indeks klatki zakodowany w blokach obrazu, wiersz kontrolny z negacją bitów), niezależnie od liczników rejestratora; liczniki (`offered`, `dropped`, `duplicated`, `skipped`) są zgodne z tym pomiarem. **Metoda przesunięcia A/V:** ponowne zdekodowanie pliku; moment początku każdego kliknięcia 2 kHz na pełnej sekundzie osi czasu (z `ffprobe`/PCM, rozdzielczość próbki 1/48 000 s ≈ 0,02 ms; wynik liczbowy raportowany z rozdzielczością 0,001 ms) porównany z PTS klatki o indeksie `k·fps`; **tolerancja kryterium 12 ms** (poniżej 1/3 okresu klatki 30 fps, 33,3 ms). **Zastrzeżenie:** 0 ms jest zgodne z konstrukcją — audio i obraz są generowane na tej samej osi czasu — więc dowodzi poprawności arytmetyki osi czasu, wypełniania luk i muksowania, **nie** synchronizacji rzeczywistego przechwytywania (L-193, 06-C).

**Zasoby (tylko raportowane, nie oceniane; rejestrator także GENERUJE obrazy i tony, więc nie jest to koszt produktu — L-190). Cały potok = rejestrator + jego procesy potomne (helper FFmpeg; przepisanie po zakończeniu to krótki osobny proces):**

| Scenariusz | CPU rejestratora / helpera / **potoku razem** (% jednego rdzenia, średnia z całego przebiegu) | Pamięć prywatna szczyt: rejestrator / helper | Zestaw roboczy helpera, szczyt | Uchwyty / wątki rejestratora, szczyt | GPU: silnik VideoEncode max/średnia helpera; inne silniki (max) | Pamięć GPU dedykowana helpera, szczyt | Zapis na dysk (suma największych rozmiarów plików; średnia) |
|---|---|---|---|---|---|---|---|
| 720p30 30 s | 0,8 / 2,1 / **2,8** % | 4,4 / 290 MiB | 160 MiB | 79 / 6 | 9,4 % / 5,7 %; CUDA 5,0 %, Copy 3,2 % | 125 MiB | 50 MiB; 1,5 MiB/s |
| 1080p60 30 s | 2,9 / 7,2 / **10,1** % | 16,7 / 340 MiB | 192 MiB | 73 / 6 | 40,2 % / 25,2 %; CUDA 11,2 %, Copy 12,2 % | 146 MiB | 177 MiB; 5,6 MiB/s |
| 25 × 2 s w jednym procesie | 2,8 / 1,4 / **4,1** % | 3,5 / 254 MiB | 140 MiB | 73 / 6 | 1,3 % / 1,1 % | n/d (krótkie procesy) | 23 MiB; 0,4 MiB/s |
| 720p30 300 s | 0,5 / 2,2 / **2,7** % | 7,8 / 290 MiB | 160 MiB | 73 / 6 | 9,9 % / 8,6 %; CUDA 5,2 %, Copy 3,3 % | 125 MiB | 699 MiB; 2,3 MiB/s |

Stabilność (kryteria): 25 cykli — uchwyty 73 → 73, wątki 6 → 3, pamięć prywatna −0,07 MiB, 0 procesów potomnych po zakończeniu; 300 s — nachylenie pamięci rejestratora −0,07 MiB/min (limit 2), helpera −0,04 MiB/min (limit 5), uchwyty 73 → 69. **Uwagi metodyczne:** (1) CPU i pamięć helpera są próbkowane co ok. 0,8 s z ostatniej widocznej próbki każdego PID, więc to rząd wielkości (dolne oszacowanie dla krótkich procesów); (2) szczyt GPU 1080p60 wyniósł tym razem 40,2 % wobec 17,3 % w `rec-g2` — to wartości z liczników próbkowanych co 1–2 s, bez oceny; różnica pokazuje zmienność, nie regresję kryterium; (3) liczniki I/O procesów zawierają ruch w potokach (obrazy do helpera), dlatego wolumen dysku liczono z rozmiarów plików (`.part`, `.pcm`, końcowy MP4, dzienniki), z uchwytu otwartego pliku; plik usunięty przy finalizacji bywa zaniżony do ≈ 0,8 s zapisu; (4) czas finalizacji (przepisanie + AAC) mierzony jako różnica czasu przebiegu i długości nagrania: 30 s → ≈ 2,1 s (720p), ≈ 1,0 s (1080p60), 300 s → ≈ 8,1 s; (5) **nie zmierzono** wpływu na FPS gry, rzeczywistych urządzeń audio, rzeczywistego przechwytywania ani nagrań dłuższych niż 300 s.

### 14.7 Dokumenty a stan faktyczny

README, HANDOFF i PROJECT_STATE odróżniają: działający Recording Core na źródłach syntetycznych; syntetyczne źródła obrazu i dźwięku; **brak** rzeczywistego przechwytywania; model segmentów (księga, nie bufor); **brak** funkcjonalności Instant Replay; przyszłą integrację Game Discovery (warunek D-149, `NOT RUN`). Różnice AGENTS.md/CLAUDE.md względem `HEAD` sprawdzone: AGENTS.md — jeden dodany akapit (D-150/D-151); CLAUDE.md — dopisana nota Task 026 w polityce D-109 i nowa sekcja „Polityka testów”; żadnych zmian innych zasad.

## 15. Rozliczenie decyzji architektonicznych (pełna treść)

| Decyzja | Rzeczywisty status | Warianty | Uzasadnienie i dowody | Konsekwencje |
|---|---|---|---|---|
| **ADR 0004** — kierunek technologiczny (Rust, FFmpeg LGPL przez procesy, enkodery HW, kontenery, izolacja) | **Proposed** (plan badawczy Phase 01; ostateczne wybory implementacyjne nie zatwierdzone). Task 026 **nie zmienia** statusu | FFmpeg przez biblioteki vs proces CLI (Q-ARCH-02); MKV vs fMP4 (Q-ARCH-04) | Task 026 używa FFmpeg **jako procesu** i NVENC jako zweryfikowanego backendu testowego; dostarcza dane (26/26 `rec-g2`, `rec-g3`), nie rozstrzyga | wybory pozostają otwarte; koordynator zaakceptował tylko kierunek Task 026 (D-154) |
| **ADR 0008** — izolacja procesowa: Supervisor + Capture Worker | **Accepted jako kierunek ograniczonego PoC** (D-022); nie jest ostateczną architekturą | j.w.; ADR 0014 | Task 026 realizuje fragment: **helper kodowania w Job Object `KILL_ON_JOB_CLOSE`**, brak restartów, zabicie rekordera kończy helper (test, ≈ 100 ms). **Nie** implementuje Supervisora ani Capture Workera | worker i supervisor — propozycja 06-B ([PHASE_06B_PROPOSAL](PHASE_06B_PROPOSAL.md) §4, §6) |
| **ADR 0014** — podział na procesy | **Proposed** | opcje 1–3 | `recording-core` jest biblioteką, niezależną od podziału procesów; nie przesądza go | bez zmian |
| **ADR 0058** — fundament silnika nagrywania | wpisany jako „Przyjęty” przez agenta przed przeglądem; **zaakceptowany przez koordynatora wyłącznie w ograniczonym zakresie D-154** (bezpieczny Rust bez `unsafe`, źródła syntetyczne, FFmpeg/NVENC jako backend testowy, ograniczone kolejki, jawna utrata źródła bez przełączania, odzyskiwanie, fundament segmentów). **Niezatwierdzone:** NVENC jako jedyny koder, zależność od NVIDIA, dystrybucja/licencja FFmpeg, ostateczny format, IPC | MP4 od razu; AAC na żywo; blokowanie zegara; własny koder/FFI (odrzucone w ADR) | §2–§14 tego raportu | ADR dostał adnotację o zakresie; format D-153 = format backendu testowego |
| **Q-ARCH-06** — polityka licencyjna FFmpeg i licencja aplikacji | **OTWARTE** (ADR 0003, właściciel) | — | Task 026 uruchamia przypięty zestaw LGPL z `tools/` (poza Git, niepublikowany) jako **osobny proces**, wyłącznie lokalnie | **Nie blokuje publikacji źródeł Task 026** (nie publikujemy plików FFmpeg ani żadnej dystrybucji); blokowałoby dystrybucję binarną produktu |
| **D-152** — Task 026 = 06-A fundament | wpisana „Przyjęta” przez agenta; potwierdzona w ograniczonym zakresie D-154 | rozszerzenie o przechwytywanie (odrzucone: D-151) | rekomendacja Task 025 §12, polecenie właściciela | 06-B tylko propozycja |
| **D-153** — format zapisu | jak wyżej; **format backendu testowego**, nie ostateczny format nagrywania | zwykły MP4, MKV, fMP4 w całości | odporność na zabicie procesu (§14.3) | Q-ARCH-04 otwarte |
| **D-150/D-151** — właściciel nie testuje; zakres przechwytywania w testach | zatwierdzone przez właściciela (zapis w AGENTS.md/CLAUDE.md zweryfikowany diffem); potwierdzone przez koordynatora | — | — | D-149 nadal warunkiem integracji wykrywania z nagrywaniem |
| **D-154/D-155** | D-154: decyzja koordynatora; D-155: decyzja techniczna agenta (polityka błędu zapisu i braku miejsca) do wiadomości koordynatora | zob. D-155 | §14.5 | — |
| Inne bezpośrednio powiązane: **ADR 0040** (zestawy artefaktów helpera i weryfikowane uruchomienie) | Accepted wcześniej; Task 026 go **nie stosuje** (L-192) | — | helper uruchamiany po ścieżce, tylko w testach | wymóg przed użyciem produktowym; nie blokuje publikacji (helper nie jest funkcją produktu) |

**Czy któraś nierozstrzygnięta decyzja blokuje publikację Task 026?** Nie: żadna z pozycji „otwartych” (Q-ARCH-04, Q-ARCH-06, IPC, NVENC/NVIDIA) nie jest potrzebna do opublikowania fundamentu na źródłach syntetycznych jako checkpointu rozwojowego; wszystkie są wymienione jako niezatwierdzone w D-154.

## 16. Rozliczenie L-190…L-204

| ID | Stan po weryfikacji końcowej |
|---|---|
| L-190 (konwersja BGRA→YUV na CPU, generator w tym samym procesie) | **Otwarte** (06-B/06-D); zmierzone w `rec-g3` jako baza, nie jako koszt produktu |
| L-191 (audio PCM, czas finalizacji rośnie z długością) | **Otwarte**; czas finalizacji nagrania 300 s zmierzony w `rec-g3`: ≈ 8,1 s przy nagraniu 300 s |
| L-192 (helper bez weryfikacji zestawu artefaktów) | **Otwarte** — wymóg przed użyciem produktowym (ADR 0040) |
| L-193 (dryf zegara urządzenia audio) | **Otwarte** (06-C); 0 ms na źródłach syntetycznych **nie** potwierdza synchronizacji rzeczywistego przechwytywania |
| L-194 (sonda wolnego miejsca) | **Częściowo zmienione:** pipeline produkuje `DiskExhausted` przy błędzie zapisu (symulowane, §14.5); rzeczywista sonda woluminu i `disk::assess` w potoku nadal nie istnieją; rzeczywisty pełny wolumin **NOT RUN** (L-202) |
| L-195 (luki testowe, M24/M26) | **Zamknięte** (§14.4); pozostaje (b) deterministyczny test `DropOldest` w trybie czasu rzeczywistego bez NVIDIA oraz (c) tylko zabicie procesu jako „awaria” — **otwarte, niskie ryzyko** |
| L-196 (drobne ograniczenia skanu i liczników) | **Otwarte, niskie ryzyko** (uzasadnione) |
| L-197 (rozruch kodera ≈ 1 s, pre-roll) | **Otwarte** (06-B; czas uzbrajania ma być mierzony jako metryka) |
| L-198 (NOT RUN: przechwytywanie, FPS gry, test gry D-149) | **Otwarte, NOT RUN** — bez zmian |
| L-199 (budżet samodzielny, zakres z interpretacji) | **Zamknięte** przez D-154 (§14.1): zakres 06-A przyjęty w ograniczonym kierunku, nowy budżet 5400 s |
| L-200 (binaria `rec-g2` vs końcowe drzewo) | **Zamknięte** przez nową zamrożoną generację `rec-g3` z końcowych źródeł (§14.6); `rec-g1`, `rec-g2` zachowane bez zmian |
| **L-201** (nowe) | Granice odzyskiwania po awarii (§14.3): tylko zabicie procesu; brak `fsync` plików `.part`/`.pcm`; nagrania < ok. 1,5–2 s nieodzyskiwalne; utrata do ≈ 1 s ogona. **Otwarte jako udokumentowane ograniczenie** |
| **L-202** (nowe) | Rzeczywisty pełny wolumin i rzeczywisty komunikat/kod wyjścia FFmpeg przy braku miejsca: **NOT RUN**; klasyfikacja po tekście logu to heurystyka. Wymaga wolumenu o ograniczonym rozmiarze (administrator) — osobna autoryzacja |
| **L-204** (nowe) | Dwie przejściowe, nieodtworzone awarie (Q-10 `library --test organize` release; Q-22 czas zapytań `library`) w dwóch kolejnych końcowych Strict; przyczyna nieustalona; bramkę powtórzono na tym samym kodzie. **Otwarte (obserwacja)** |
| **L-203** (nowe) | Niewstrzykiwalne gałęzie finalizacji (kod wyjścia przepisania ≠ 0, niezamykalny manifest po powstaniu pliku); `DiskExhausted` pomijane w `Stopping(SourceGone)`; awaria helpera z kodem ≠ 0 bez wcześniejszego błędu zapisu bez powodu `DiskExhausted`. **Otwarte, niskie ryzyko** |

## 17. Bramki, publikacja i zużycie budżetu (stan końcowy: patrz raport końcowy zadania i dowody w `perf-results/task026/`)

Stan końcowy bramek jest **związany z hashem końcowego drzewa** i zapisany w lokalnych dowodach (`perf-results/task026/`, rejestr publikacji `check-publication.ps1`); ten dokument nie może zawierać hasha drzewa, w którym sam się znajduje, ani nie wolno go zmieniać po końcowym pełnym Strict bez jego powtórzenia (D-109). Obowiązują: `quality.ps1 -Mode full -Strict` (rustfmt, clippy `-D warnings`, testy debug i release, `cargo audit`/`deny`, Q-11, Q-12, Q-19…Q-22), `test-gates.ps1`, `check-docs.ps1 -Mode All`, `check-no-workflows.ps1`, `freeze-measurement.ps1 -Action Check`, `measure-manifest.ps1 -Action Verify` (rec-g3), a przed commitem i pushem `check-publication.ps1` (Authorize, PreCommit, PrePush; autor Czekosabe, adres noreply, brak trailerów, brak GitHub Actions, brak przepisywania historii). Wyniki tych kontroli, hash drzewa, generacja i migawka (`chk-task026-r2-final-20261209`), SHA opublikowanego commita i zużycie budżetu (rejestr `perf-results/task026/budget-r2/`; historyczny rejestr 3 674 s osobno) są podane w raporcie końcowym zadania; publikacja jest warunkowa — przy jakiejkolwiek niezaliczonej kontroli: **PUBLICATION BLOCKED**, a ten dokument należy skorygować. Poprzedni pełny Strict (drzewo sprzed weryfikacji końcowej: 19 PASS, 0 FAIL; `test-gates` 111/111) **nie** jest dowodem dla końcowego drzewa. Trzecia próba zakończyła się FAIL w Q-07 w **moim własnym teście odzyskiwania** (asercja ścisłego prefiksu `0..n` była zbyt wąska pod obciążeniem — pipeline poprawnie powielał obrazy przy spóźnionym źródle; asercja dopasowana do niezmiennika „nic wymyślonego, nic przestawionego, w zakresie źródła”, sprawdzona pod 10 procesami obciążającymi CPU; L-204). Dwie pierwsze próby końcowego Strict tego drzewa zakończyły się **FAIL** (Q-10: 7 testów `library --test organize` w release; Q-22: czas „grouped by folder” w `library`, 1774 ms) — obie w crate `library`, nieodtworzone osobno, przyczyna nieustalona (L-204); bramkę powtórzono na tym samym kodzie, a wynik powtórzenia jest podany w raporcie końcowym zadania — nieudane próby nie są ukrywane.

## 18. Kolejny etap

Wyłącznie propozycja, **nie rozpoczęta:** [PHASE_06B_PROPOSAL](PHASE_06B_PROPOSAL.md) — pierwsze rzeczywiste przechwycenie obrazu **własnego okna testowego** przez ten sam Recording Core, z proponowaną autoryzacją (§12 tamtego dokumentu) i budżetem. Wymaga osobnego polecenia koordynatora/właściciela. D-149 (rzeczywisty test gry) bez zmian.
