# Phase 01 / P01-AR — Video Capture Reliability & Frame Scheduling (Task 004)

**Status: wykonane, NIEZATWIERDZONE przez koordynatora.** Kryteria AR-03 (uchwyty przy zmianie źródła) i AR-08 (A04R) mają otwarte punkty opisane poniżej; 3 przebiegi zarejestrowanych scenariuszy zakończyły się FAIL i są zachowane. Phase 01 **nie jest ukończona**. P01-B/C/D nie rozpoczęte. Data: 2026-11-30. Poprzednie raporty: [P01-0R](PHASE_01_P01_0R_HARNESS_HARDENING.md), [P01-A](PHASE_01_P01_A_VIDEO_CAPTURE.md).

## 1. Zakres i zgody

Zgody właściciela (dialog na początku Task 004): (1) ponowne uruchamianie **własnych** syntetycznych okien i ich przechwytywanie przez WGC; (2) maks. 60 min aktywnych pomiarów; (3) lokalny commit P01-A + P01-AR po przejściu bramek (bez push); (4) A12 (monitor) tylko „z ponownym potwierdzeniem” — **nie było potrzeby i nie wykonano**: kod `dxgi_dup.rs` bez zmian (zob. §12). Nie uruchamiano gier, GG, mikrofonu ani przechwytywania dźwięku; nie zapisywano ani nie wysyłano obrazów.

Aktywne pomiary: pełny zestaw 35,8 min + podzbiór potwierdzający (§13.3) + A10R 1,3 min + shakedown 0,6 min + eksperymenty rozpoznawcze (przyczyny A06/A07, spis uchwytów, scheduler — ok. 6 min). **Łącznie ≈ 50 min < 60 min**; żaden scenariusz > 20 min (A03R i A15 po 10 min).

## 2. Stan początkowy (zweryfikowany)

Gałąź `main`, 2 commity (`4c61ca5` Phase 00, `af45b21` P01-0/P01-0R), brak zdalnego repozytorium, niezacommitowane P01-A (27 wpisów; manifest SHA-256 + kopia: `perf-results/task004/baseline-manifest.json`, `baseline-uncommitted-p01a/`, diff: `baseline-tracked.diff`), Rust 1.100.1, cargo-audit 0.23.0, cargo-deny 0.22.2, logo `DCB6871F…` bez zmian, brak procesów `mf-*`. Początkowa bramka `quality.ps1 -Mode full -Strict`: exit 0, 16 PASS (niestabilny test peak working set **nie wystąpił** w tym przebiegu — zob. §4.3).

## 3. Decyzje koordynatora zapisane w tym zadaniu

- **2026-11-30 (Task 004):** powtarzające się id źródła/powtórna dostawa obrazu przez capture API **nie jest samo w sobie defektem WGC** ani utraconą klatką; bezwarunkowa deduplikacja odrzucona. Pierwotny FAIL A04 zachowany z jego kryterium (zob. [P01-A](PHASE_01_P01_A_VIDEO_CAPTURE.md), dopisek); nowe kryteria **A04R** zarejestrowane przed pomiarem (nagłówek `scripts/run-p01ar.ps1`).
- P010R: przywrócono numerację z Task 003 (§4.1); cel p95 < 3 ms nie jest kryterium P010R-08.
- Przy braku pełnego usunięcia wycieku uchwytów izolacja procesowa jest przedstawiana wyłącznie jako **propozycja** (§6.4).

## 4. Część A — domknięcie P01-0R

### 4.1 Korekta rozliczenia P010R-01…12 (dopisek datowany 2026-11-30; historyczne wyniki nie zmienione)

| ID | Kryterium (Task 003) | Wynik | Dowód |
|---|---|---|---|
| P010R-01 | Wyeliminowany wyścig procesów potomnych przed przypisaniem do Job Object | PASS | start wstrzymany → przypisanie → wznowienie; ADR 0005; `tests/process_control.rs` |
| P010R-02 | Testy zarządzania procesami zakończone sukcesem | PASS | PC1–PC8 (7/7 testów) w każdym przebiegu `cargo test` |
| P010R-03 | Bezpieczny fallback odczytu wątków | PASS | Toolhelp jako zapas, metryka rzadka; ADR 0005 |
| P010R-04 | Poprawiona interpretacja wcześniejszych pomiarów | PASS | korekty w raporcie P01-0 |
| P010R-05 | Złożoność analizy trendów sprawdzona i ograniczona | PASS | `tests/analysis_limits.rs` |
| P010R-06 | H01–H10 zweryfikowane na finalnym buildzie | PASS z zastrzeżeniem (§4.2): pełny przebieg `measure` miał FAIL Q-16 z przyczyny narzędziowej | `perf-results/p010/results-measure-full-run-1422.json` |
| P010R-07 | Trzy przebiegi H10 @1000 ms spełniają kryteria | PASS | p95 kosztu ticku 4,25–4,53 ms (< 5 ms) |
| P010R-08 | Tryb `measure` przećwiczony na rzeczywistych pomiarach | **PASS po domknięciu (§4.2)** | `results-measure-20261130-192407.json` i przebieg końcowy §13.3 |
| P010R-09 | Quality quick i full zakończone sukcesem | PASS | §14 |
| P010R-10 | Quality full -Strict + audyt zależności | PASS | §14 |
| P010R-11 | Testy regresji i negatywne testy bramek | PASS | §14 (rozszerzone o N27–N38) |
| P010R-12 | Dokumentacja, brak niezarządzanych procesów, logo | PASS | §14 |

Poprzednia numeracja (Task 003 raport §10) była niezgodna z tabelą zadania; stary wiersz „P010R-08 = cel p95 < 3 ms” oznacza **cel informacyjny niespełniony**, nie kryterium.

### 4.2 Q-16 — domknięcie (ograniczona rewalidacja zatwierdzona przez koordynatora)

Warunki zatwierdzenia i ich ocena:

1. *Dotychczasowe pomiary mają kompletne dowody* — tak: wyniki, hashe binariów (`mf-harness` `BB0F199B…`, `mf-target` `7447885B…`), skrót źródeł i `Cargo.lock` zapisane w pliku wyników.
2. *Można ustalić zgodność binariów/źródeł z pomiarami* — **nie można udowodnić** zgodności ze stanem `af45b21`: skrót źródeł `poc/` z pomiaru (`FD235817…`) i `Cargo.lock` (`2AC5AC22…`) nie odpowiadają commitowi (`1F15E8F5…`, `D1E90BF3…`; drzewo pomiarowe zawierało już `capture-poc`/zależność `windows`). Odtworzenie binariów z `af45b21` dało inne hashe (ścieżki w binarium). Dlatego: nie twierdzimy, że wyniki H01–H10 dotyczą finalnych binariów.
3. *Naprawa orkiestratora nie zmieniła metodologii* — zmiana dotyczyła wyłącznie dopasowania nazw testów; kryteria H01–H10 bez zmian.
4. *Orkiestrator sprawdzony end-to-end na rzeczywistym pomiarze i testach* — **wykonano**: nowy scenariusz **`H10S`** (jedno 60 s @1000 ms z oryginalnymi kryteriami H10; jawnie „krótka weryfikacja orkiestratora, NIE rewalidacja H10”) + `TESTS` przez `quality.ps1 -Mode measure -Only Q-16 -Scenarios H10S,TESTS`.

Zmiany narzędzi (nie zmieniają metodologii pomiaru): `scripts/measure-lib.ps1` (czyste funkcje: dopasowanie nazw testów z prefiksem modułu, zakotwiczone na linii, bez `FAILED/ignored/dłuższych nazw`; pokrycie scenariuszy; **wiązanie wyniku z hashami binariów**), orkiestrator zgłasza `NOT RUN` dla zamówionego scenariusza bez wyniku (exit 2), Q-16 odrzuca wynik niezwiązany z bieżącymi binariami lub bez zamówionego scenariusza. Negatywne testy bramek **N27–N38**: dopasowanie nazw (prefiks, brak testu, FAILED/ignored/dłuższa nazwa, brak „test result”), pokrycie, wynik dla innych binariów, wynik bez binariów, brak zamówionego scenariusza, propagacja exit 1 → FAIL i exit 2 → BLOCKED, przypadek pozytywny, nieznany scenariusz w prawdziwym orkiestratorze.

Wyniki przebiegu ograniczonego (wersja z 19:24, hashe: `mf-harness 49A45566…`, `mf-target B4843BB0…`): `H10S` PASS (p95 kosztu 4,13 ms, CPU kwantowane do 0% w 60 s — **nie jest miarą**), `TESTS` PASS (74 testy, `missing=[]`), exit 0, ok. 2 min. **Powtórzenie na finalnych binariach: §14** (wartości po ostatniej zmianie kodu).

Cel p95 < 3 ms: **nie jest kryterium** i harness nie był dalej optymalizowany (4,13–4,53 ms).

### 4.3 L-13 — niestabilny `peak_working_set >= working_set`

Analiza (bez zgadywania):

| Pytanie zadania | Ustalenie |
|---|---|
| Jedno wywołanie API? | **Tak** — `sample()` robi jedno `GetProcessMemoryInfo`; dawny opis „dwa odczyty” był błędny |
| Ten sam proces i próbka? | Tak (jeden uchwyt, jedna struktura) |
| Struktura FFI, rozmiary, jednostki | `PROCESS_MEMORY_COUNTERS_EX` z `cb = size_of::<…_EX>()`, pola `usize`→`u64`, bajty; poprawne |
| Agregacja drzewa procesów | nie dotyczy (test dotyczy próbki jednego procesu) |
| Wyścig przy odczycie | **Odtworzony**: `examples/ws_anomaly.rs`, 2 000 000 próbek własnego procesu |
| Dokumentacja | strona `PROCESS_MEMORY_COUNTERS`: pola „current/peak working set size, in bytes”; **brak** informacji o atomowości |

Eksperyment: 0 wolnych wątków alokujących → **0/2 000 000** anomalii; 1 wątek → 6; 3 wątki → 18 i 24 (dwa przebiegi). Różnica `ws − peak`: 4 KiB, 20 KiB, 64 KiB, 128 KiB (wielokrotności strony); `peak` nigdy nie malał między próbkami. Wniosek: gdy inny wątek tego procesu zmienia working set w trakcie wywołania, para wartości może być chwilowo niespójna (mechanizm w jądrze = hipoteza zgodna z danymi, **niezweryfikowana**).

Obsługa (bez `max(peak, current)`, bez ponawiania do PASS): surowe wartości w CSV bez zmian; `ProcMetrics::ws_exceeds_peak_bytes = Some(ws − peak)` oznacza niespójną próbkę; `summary.json` zawiera `sampling.ws_gt_peak_samples` i `ws_gt_peak_max_gap_bytes`; test jednostkowy sprawdza deterministycznie „spójne albo oznaczone dokładną różnicą (≤ 8 MiB)”; klasyfikator `ws_exceeds_peak` ma osobny test (granice, `u64::MAX`). 40 kolejnych przebiegów `win::tests`: 40/40 bez błędu. Zapis: [KNOWN_ISSUES L-13](../KNOWN_ISSUES.md).

## 5. Część B — analiza dotychczasowej implementacji (przed zmianami)

| Obszar (P01-A) | Stan w kodzie | Ocena |
|---|---|---|
| `GraphicsCaptureItem` | tworzony w `run()` na każdą sesję (`CreateForWindow`), cache tylko w diagnostycznym `probe_stage` | przyczyna A07 (zob. §6) |
| `GraphicsCaptureSession` / pool | tworzone i zamykane w jednej funkcji; zamknięcie w kilku miejscach ręcznie | ryzyko podwójnego/pominiętego zwolnienia przy błędzie → `Capture` z idempotentnym `shutdown` + `Drop` |
| Tokeny `FrameArrived`/`Closed` | trzymane lokalnie, `Remove*` przy zatrzymaniu; **przy ścieżce błędu `?` nie wszystkie** | `Capture` zdejmuje oba tokeny zawsze |
| Wątki | callback puli (wolny wątek systemowy) + 1 wątek konsumenta | bez zmian |
| Kolejki/bufory | kanał `sync_channel` o pojemności 2 (ograniczony); pełna kolejka = zamknięcie klatki i licznik | poprawne |
| Dane per klatka | **5 wektorów rosnących z czasem** (`arrivals`, `sys_times`, `id_list`, `diag_us`, `handle_us`) + budowa całego CSV w pamięci na końcu | przyczyna wzrostu pamięci A03 (§10) |
| Tekstury/RTV | RTV źródła poprawiony w P01-A; brak własnej puli (klatka WGC trzymana tylko do `Close`) | scheduler wymaga puli (§8) |
| Zmiana rozmiaru | `Recreate` pool; staging 320×8 stały | poprawne |
| Anulowanie/timeout | Ctrl+C przez harness; brak flagi anulowania w pętli | dodano `cancel`, etapy init, `cancel_at_stage` |
| Wykrywanie zamknięcia | `IsWindow` + zdarzenie `Closed` | zastąpiono tożsamością (§7) |

Hipotezy przyczyn przed zmianami (zapisane jako hipotezy): A04 — re-dostawy to zachowanie WGC, nie defekt; A06 — `Closed` wymaga STA/pompy/dispatchera; A07 — niezwalniane referencje po stronie aplikacji. **Wyniki testów: hipoteza A06 obalona (§7), hipoteza A07 obalona (§6.2).**

## 6. A07 — wzrost liczby uchwytów (AR-03)

### 6.1 Metoda
Własny spis typów uchwytów procesu (`handles.rs`: `NtQueryObject(ObjectTypeInformation)` na wartościach własnego procesu — bez administratora i sterowników), sondowanie etapów (`device`, `winrt-device`, `item`, `pool`, `session`, `handlers`, `start`, `frames`) w `mf-capture leakprobe`, kontrola zniszczenia obiektu przez słabą referencję WinRT. Dowody: `perf-results/task004/leak/`.

### 6.2 Ustalenia
1. Rosnące uchwyty to wyłącznie **`ALPC Port`** (diff typów: `{"ALPC Port": 17}` w 17 cyklach; inne typy bez zmian).
2. Wzrost zaczyna się na etapie **`item`** (`CreateForWindow`); etapy `pool/session/handlers/start` nie dodają niczego ponad element. Wersja z `frames` identyczna.
3. **Element jest niszczony po zwolnieniu**: 16/16 słabych referencji nie rozwiązuje się, 0 żywych → to **nie** niezamknięta sesja, pool, klatka, callback ani cykl referencji w naszym kodzie.
4. **Ten sam element użyty ponownie**: 0 wzrostu (`item+reuse`, `start+reuse`, `frames+reuse`; A07B z P01-A; A07R `same-item`).
5. Pompa komunikatów, STA, `DispatcherQueue`, krótkie wątki: wzrost znika **tylko wtedy**, gdy w procesie nie istnieje MTA lub gdy MTA jest niszczony (koniec ostatniego wątku MTA) — a to powoduje awarię (§6.3). Przy kotwicy MTA nawet świeży wątek STA i wątek roboczy przeciekają jak główny.
6. Pełny potok (A07R `new-item-direct`, 20 cykli): **+2,10 uchwytu/cykl** (`ALPC Port` +34 w 17 cyklach po rozgrzewce).

**Wniosek:** port ALPC związany z nowym elementem pozostaje do końca życia apartamentu/procesu, mimo zniszczenia obiektu — zachowanie komponentu systemowego, **mechanizm niezweryfikowany**. Nie jest to potwierdzony błąd Windows (brak źródła zewnętrznego), a jedynie obserwacja po wykluczeniu błędów po stronie aplikacji.

### 6.3 Awaria po zakończeniu ostatniego wątku MTA (L-21)
Odtworzone: sesja na świeżym wątku, gdy poprzednia sesja była jedynym wątkiem MTA → kolejna sesja kończy się `0xC0000005`. Przyczyna zweryfikowana eksperymentem: kotwica `CoIncrementMTAUsage` usuwa awarię (bez kotwicy 0/2 powtórzeń przechodzi, z kotwicą 12/12 cykli). Reguła: **proces utrzymuje kotwicę MTA** (`wgc::keep_process_mta`, wywoływana w `run`).

### 6.4 Wyniki scenariuszy cyklu życia (A07R, 20 cykli, rozgrzewka 3, kryteria zarejestrowane z góry)

| Scenariusz | Wynik | nachylenie uchwytów/cykl | residual po 2 s | uchwyty start/rozgrzewka/koniec | spis typów (różnica) |
|---|---|---|---|---|---|
| `same-item` (ten sam element, to samo okno) | **FAIL (zarejestrowany)** | 0,103 (próg 0,1) | 2 (≤ 4) | 196/196/198 | `Event +1`, `Thread +1` |
| `stop-midframe` (anulowanie w trakcie odbioru klatek) | PASS | 0 | 0 | 196/196/196 | — |
| `cancel-init` (anulowanie na każdym etapie inicjalizacji) | PASS | 0,02 | 1 | 168/197/198 | `Event +1` |
| `error-end` (zakończenie błędem: wstrzyknięte) | PASS | 0 | 0 | 196/196/196 | — |
| `switch-process` (sesja w procesie potomnym na źródło) | PASS | 0 | 0 | 117/117/117 | — |
| `new-item-direct` (nowy element co sesję) — informacyjny | N/A (baseline) | 2,10 | 36 | 192/196/232 | `ALPC Port +34` |
| `switch` (nowe okno co cykl, cache pojedynczego elementu) — informacyjny | N/A | 1,15 | 15 | 194/196/211 | `ALPC Port +17` |

`same-item` FAIL jest **marginalny i wyjaśniony jako jednorazowy skok**: w przebiegach uzupełniających 40 cykli ×2 poziom skacze 189→191 w cyklu 18 (wątek puli systemowej + zdarzenie) i wraca do 189 (nachylenie 0,063, residual 0, PASS) — to **nie zastępuje** zarejestrowanego FAIL, tylko go tłumaczy (kryterium nachylenia jest wrażliwe na położenie skoku; nie zmieniamy go po fakcie).

**Proponowane do decyzji koordynatora (nie przyjęte jako architektura, nie zalicza AR-03):** (a) zasada „jeden element na zweryfikowane źródło + ponowne użycie” usuwa wzrost przy powtarzanych sesjach tego samego okna; (b) przy zmianie na **nowe okno** pozostaje +1 port ALPC na element w procesie (liniowo od liczby *różnych* źródeł w życiu procesu, nie od liczby sesji); (c) izolacja procesowa sesji przechwytywania (`switch-process`) usuwa ten wzrost, bo proces potomny kończy się wraz ze źródłem; koszt: start procesu na źródło (mierzony czas sesji potomnej w `child-*.json`), złożoność IPC dla przyszłego enkodera. Nie ukrywamy wycieku restartami aplikacji.

## 7. A06 — zamknięcie źródła (AR-05, AR-06)

**Zdarzenie `Closed`:** weryfikacja rejestracji i modelu wątkowego — callback rejestrowany na tym samym obiekcie, `RemoveClosed` przy zatrzymaniu; sprawdzone warianty: MTA (×2), STA + pompa komunikatów (×2), STA + pompa + `DispatcherQueue` (×2): **0/6** zdarzeń. Dokumentacja (strona `Closed`): „zgłaszane, gdy cel został zamknięty”; zdarzenie bywa też zgłaszane przy bezszwowej podmianie okna; brak informacji o wątku. Przyczyna **nieustalona**; w A06R zdarzenie ani razu nie dotarło, ale nie jest już wymagane.

**Wykrywanie redundantne (`identity.rs`, co 50 ms):** (1) uchwyt procesu źródła otwarty na starcie (blokuje ponowne użycie PID) — zakończenie procesu; (2) `IsWindow(hwnd)`; (3) `GetWindowThreadProcessId` = oczekiwany PID; (4) **generacja** okna w tytule (`MomentForge synthetic source g=<16 hex>`; QPC ⊕ PID) — rozróżnia okno o ponownie użytym HWND (reguła `IsWindow` nie wystarcza: uchwyty są recyklingowane — potwierdzone dokumentacją). Brak nowych klatek **nie** jest sygnałem utraty (test (f)).

**Wyniki A06R (14 powtórzeń; kryterium zarejestrowane: ≤ 2000 ms, jawny powód, exit 0, 0 żywych klatek):**

| Rodzaj | n | Powód zakończenia | Opóźnienie wykrycia | Wynik |
|---|---|---|---|---|
| (a) kontrolowane zamknięcie okna | 3 | `window_gone` | 54,6 / 54,6 / 57,5 ms | PASS |
| (b) zakończenie procesu | 3 | `process_exited` | 51,7 / 51,8 / 38,1 ms | PASS |
| (c) wyścig zamknięcia z anulowaniem | 2 | `window_gone` | — | PASS |
| (d) utrata, potem NOWE źródło (inna generacja) | 3 | `window_gone` / druga sesja `duration_elapsed`, id od <100, 1. sesja `last_id` < 400 | 56,4–57,7 ms | PASS |
| (e) błędna oczekiwana generacja → odmowa startu | 2 | exit 2, `window_generation_mismatch`, brak raportu | — | PASS |
| (f) źródło statyczne 25 s nie uznane za utracone | 1 | `duration_elapsed` | — | PASS |

Ograniczenie: nie odtworzono przypadku, w którym **nowe okno dostaje identyczną wartość HWND** (systemowo nie do wymuszenia); ochrona wynika z reguł (3)–(4) i jest potwierdzona testem wrong-generation, nie realnym recyklingiem. Dla obcych (nie naszych) okien generacji nie ma — wtedy działają reguły (1)–(3).

## 8. A04R i Frame Scheduler (AR-07, AR-08)

### 8.1 Architektura (`scheduler.rs`, `texpool.rs`, `stream_stats.rs`)
- Źródło dostarcza klatki **własnym tempem**; scheduler trzyma **jedną** najnowszą ważną klatkę (`Rc<Lease>`), nie kolejkę. Pomija jawnie klatki zastąpione (`superseded`), odrzuca spóźnione/zduplikowane numerem sekwencji.
- Oś czasu: slot *k* zaczyna się w `t0 + ceil(k·den·freq/num)` (arytmetyka całkowita `u128`, bez narastającego błędu; `60000/1001` dokładnie); `t0` = przybycie pierwszej klatki. PTS slotu: `floor(k·den·10⁹/num)` ns (ściśle rosnący).
- CFR: na tick wybiera najnowszą klatkę (`New` jeśli jeszcze niewybrana, inaczej `Repeated` — tak statyczne źródło utrzymuje stałe tempo). Spóźniony tick **nie robi serii nadrabiającej**: jedna klatka dla bieżącego slotu + raport `Skipped{first_slot,count}`. VFR (zalążek): każda nowa klatka raz, własny czas, bez powtórzeń. Po `finish` nic nie jest generowane, referencja klatki zwolniona.
- **Scheduler nie porównuje pikseli i nie deduplikuje**: `Kind::New` znaczy „klatka API jeszcze niewybrana”, nie „zmieniona zawartość”. Id syntetyczne służą wyłącznie walidacji.
- Własność tekstur: klatka WGC jest zamykana od razu; scheduler trzyma **kopię GPU→GPU** (`CopyResource`) w teksturze z **ograniczonej puli (maks. 4)**; `Lease` zwraca teksturę do puli (lub niszczy przy zmianie rozmiaru); wyczerpanie puli = klatka niekopiowana i zliczona (pamięć nie rośnie z obciążeniem). **Nie jest to zero-copy**: jedna kopia pełnej klatki na przybycie (koszt CPU kolejkowania mean 3,5 µs, p95 ≤ 0,03 ms; koszt GPU ~0,42 ms @1080p wg zapytań znaczników czasu co 30. kopię, p95 0,53 ms; liczba kopii wewnętrznych systemu `UNVERIFIED`). Nic nie jest kopiowane do RAM poza paskiem id 320×8 (ścieżka diagnostyczna).
- Testy deterministyczne (`cargo test -p capture-poc`): 30→60, 60→60, 120→60 FPS, nieregularne źródło (bilans: przyjęte = wybrane + zastąpione + oczekujące), statyczny 30 s, długa przerwa, przeciążony odbiornik (1 klatka na wywołanie, 495 pominiętych slotów w 99 przedziałach, brak akumulacji), duplikaty/spóźnione (sekwencja, znacznik czasu), brak pierwszej klatki (0 wyjść, brak wymyślonych klatek), zmiana rozmiaru (flaga raz na zmianę), zakończenie i anulowanie (idempotentne, `Ended` raz), `60000/1001` przez 1001 s = dokładnie 60 000 slotów, **symulowana 24-godzinna sesja** (5,18 mln slotów; indeks i PTS dokładne, rozmiar stanu stały), VFR, argumenty zerowe, wiek klatki (może być ujemny).

### 8.2 A04R — statyczny i dynamiczny obraz (źródło 720p60: animacja 60 s → statyczny 60 s → animacja 60 s, scheduler CFR 60)

Wynik zarejestrowany: **FAIL** (1 z 9 warunków). Zmierzone: sloty `new` 7209, `repeated` 3592, pominięte **0**, `pts` naruszeń 0, CPU procesu w fazie statycznej **0%** (brak aktywnego oczekiwania), prywatna pamięć STABLE, 0 żywych klatek; dostaw API 21 197 (unikalnych id 7204); zmierzona przerwa w dostawach **45,8 s** w fazie statycznej. Niespełnione: `max_repeat_run` 2747 (wymagane 3000–3700) — na początku fazy statycznej WGC jeszcze kilkadziesiąt razy dostarczył niezmienioną klatkę i każda taka dostawa jest dla schedulera „nową” klatką API, co przerywa serię powtórzeń. Założenie kryterium (brak re-dostaw w statyku) było błędne **po stronie kryterium**, nie schedulera.
Ocena **post-hoc, nie zarejestrowana z góry**: duplikaty id wśród wybranych slotów 3645 ≈ 3600 slotów fazy statycznej; wybranych unikalnych id 7156 (+48 luk = klatki zastąpione); tj. rozróżnienie „klatki API / zawartość / wybrane / powtórzone / pominięte” działa. FAIL pozostaje; decyzja o redefinicji kryterium należy do koordynatora (L-22).

Inne scenariusze schedulera: **A03R** 36 000/36 000 slotów `new`, 0 pominiętych, tick lateness p50 0,84 ms / p95 1,66 ms / max 7,95 ms, wiek klatki p50 6,5 ms (może być ujemny −3,7 ms — klatka przybyła po starcie slotu); **A15** (10 min, 3 faza) 21 675 `new`, 14 325 `repeated` (max seria 3517), 0 pominiętych; **A08R** przeciążenie (opóźnienie odbiornika 40 ms/wyjście): 613 slotów `new`, **885 pominiętych w 612 przedziałach** (raportowane, nie nadrabiane), 2857 klatek odrzuconych w ograniczonej kolejce callbacku, max 3 klatki trzymane naraz, pula max 2 dzierżawy, 0 na końcu.

## 9. Model czasu (A14, AR-09)

### 9.1 Zegary i znaczniki
| Czas | Źródło | Jednostka | Uwagi |
|---|---|---|---|
| czas źródła (generowania) | `QueryPerformanceCounter` w `mf-source` przed renderem | tiki QPC (10 MHz) | log źródła |
| czas prezentacji źródła | QPC po `Present()` | tiki QPC | **nie** jest czasem fizycznego wyświetlenia |
| czas kompozytora | `SystemRelativeTime` klatki | `TimeSpan` (100 ns) | dokumentacja: „QPC time at which the compositor rendered the frame” |
| czas przybycia | QPC w callbacku `FrameArrived` | tiki QPC | podstawa osi czasu schedulera |
| czas pobrania | QPC przed/po odczycie `SystemRelativeTime` | tiki QPC | koszt odczytu p99 0,012 ms |
| czas schedulera | początek slotu | QPC; PTS w ns | `t0` + dokładna arytmetyka całkowita |
| przyszły PTS enkodera | P01-D | — | ma wynikać z PTS slotów |

Fakty zweryfikowane: QPF = **10 000 000 Hz** w obu procesach i w `Stopwatch` (QPC spójny między procesami); `TimeSpan` 100 ns = tiki QPC przy tym QPF; konwersja w kodzie ogólna: `sys_qpc = raw·freq/10⁷` — **0 rozbieżności w 7364 wierszach** (A14); w każdym wierszu `arrival ≤ pre_sys ≤ post_sys` (0 naruszeń). Instant Rusta nie jest używany do porównań między procesami (tylko do długości wewnątrz procesu).

### 9.2 Wyjaśnienie ujemnych różnic (wartości ze znakiem, bez zerowania)
| Wielkość | n | p50 | p95 | min…max |
|---|---|---|---|---|
| arrival − sys, 1. dostawa id | 3601 | −14,07 ms | −11,27 | −32,3…−5,5 |
| arrival − sys, dostawy powtórzone | 3763 | −15,18 | −13,11 | −33,8…−9,3 |
| sys − Present źródła, 1. dostawa | 3601 | +18,10 | +34,83 | +10,6…+37,1 |
| sys − Present źródła, powtórzona | 3763 | +34,18 | +50,82 | +16,1…+52,9 |
| arrival − Present źródła, 1. dostawa | 3601 | +3,94 | +5,93 | +2,4…+24,8 |

Ujemne wartości (**100% dostaw**) nie wynikają z błędnej konwersji ani z kolejności odczytów: `SystemRelativeTime` leży **po** `Present` źródła i **po** callbacku. Zgodne z danymi: jest to znacznik czasu związany z **kompozycją/skanowaniem DWM po** naszym `Present` (rzędu 1–4 okresów odświeżania 144 Hz = 6,9 ms), a nie czasem pobrania klatki. To hipoteza **niezweryfikowana** (brak pomiaru skanowania); semantyka dokumentacji („renderowania przez kompozytor”) nie rozstrzyga. **Reguła:** nie używać go jako miary opóźnienia ani czasu przechwycenia; do P01-C/D używać QPC chwili przybycia i PTS slotów; surowe znaczniki są w logu klatek.

## 10. Wzrost pamięci i ograniczone struktury (AR-10)

Struktury P01-A rosnące z czasem sesji: `arrivals`, `sys_times` (`Vec<i64>`), `id_list` (`Vec<Option<u32>>`), `diag_us`, `handle_us` (`Vec<f64>`) — po jednym wpisie na klatkę API (~40 B/klatkę; A03: 73 494 klatek ≈ 2,9 MB + podwajanie `Vec` i zbudowany w pamięci CSV) → **schodkowy** wzrost 6,8 → 13,6 MiB. Po zamianie na struktury strumieniowe (jedyna istotna zmiana w tej ścieżce):

| Struktura | Limit | Polityka przepełnienia | Pamięć |
|---|---|---|---|
| 10 histogramów `Hist` (interwały, opóźnienia, koszty) | 4096 kubełków (1/16 ms, −128…+128 ms) | wartości poza zakresem liczone osobno + dokładne min/max | 32 KiB × 10, stałe |
| `IdTracker` (unikalne/duplikaty/luki/zmiana kolejności) | O(1) | — | 72 B |
| kolejka callbacku | 2 klatki (konfigurowalne ≤ 16) | pełna → zamknięcie klatki + licznik | stałe |
| pula tekstur | 4 tekstury | wyczerpanie → klatka niekopiowana + licznik | stałe |
| `sizes_seen` | 64 wpisów | dalsze pomijane | stałe |
| log klatek (tryb szczegółowej diagnostyki, domyślnie wyłączony) | 2 000 000 wierszy (plik dysku) | dalsze liczone (`lines_dropped_over_cap`), strumieniowo przez bufor 64 KiB | stałe w RAM |
| wektory per klatka | **0** | — | — |

Dane do wykrycia utraty klatek zachowane (liczniki id, luki, duplikaty; w trybie diagnostycznym pełny log na dysku). Kwantyle są **przybliżone** (błąd ≤ pół kubełka = 1/32 ms; poza zakresem dokładne min/max). Dowody: A03R — **prywatna pamięć STABLE, nachylenie −0,024 MiB/min, zmiana po 60 s rozgrzewki −0,09 MiB** (przy tej samej długości 10 min i takim samym obciążeniu co P01-A: +6,8 MiB), working set max 22,1 MiB, uchwyty 276 → 271; A15 — 15,14 → 15,16 MiB (min 15,14, max 15,30), nachylenie −0,015 MiB/min, uchwyty 275 → 270, WS max 22 MiB; testy jednostkowe `Hist` (pamięć 32 KiB przy 2 mln próbek), `IdTracker` (rozmiar < 128 B), symulacja scheduler'a 24 h. Trend < 0,5 MiB/min **nie** jest uznawany za dowód braku wycieku — dowodem jest tu ograniczona konstrukcja struktur + brak wzrostu po rozgrzewce w dwóch niezależnych 10-minutowych przebiegach. Uwaga: wcześniejsza hipoteza „wektory per klatka” jest tym samym **potwierdzona** (zmiana tylko tych struktur usunęła wzrost).

## 11. Narzut harnessu z licznikami GPU (AR-13)

`--gpu-interval-ms N` (0 = co tick) rozdziela kadencję odczytu GPU od próbkowania; koszt ticku w CSV **nie zawiera już odczytu GPU**, który jest raportowany osobno (`sampling.gpu_read_cost_us`, `gpu_reads`). Pomiar A11R (proces źródła 1080p60, 60 s na profil, kadencja próbkowania 1 s, wątki co 5 s):

| Profil | p95 ticku (bez odczytu GPU) | średni odczyt GPU | p95 odczytu GPU | odczyty | wiersze `gpu.csv` | CPU własne harnessu |
|---|---|---|---|---|---|---|
| bez GPU | 4,59 ms | — | — | 0 | 0 | 0 |
| GPU co tick | 5,49 ms | 1,23 ms | 1,66 ms | 60 | 708 | 0,34% rdzenia |
| GPU co 5 s | 5,07 ms | 1,08 ms | 1,58 ms | 12 | 132 | 0,57% rdzenia |

Kryterium A11R (tick p95 < 5 ms we wszystkich profilach): **FAIL** (2 z 3). Ale na tickach **bez** odczytu wątków p95 wynosi ≈ 0,3 ms w każdym profilu: wynik jest zdominowany przez odczyt wątków co 5 s (12 z 60 ticków, ~12 ms), nie przez GPU. Pierwotne kryterium 5 ms dotyczyło harnessu bez GPU — wynik nie jest automatycznym naruszeniem tamtego kryterium (zob. L-20). **Profil zalecany:** `--gpu --gpu-interval-ms 5000` (koszt GPU ≈ 0,2 ms/s). Czas ścienny i CPU nie są mieszane (CPU z `GetProcessTimes`; CPU = 0 przy krótkich przebiegach to kwantowanie, nie pomiar). Weryfikacja liczników GPU: `availability.gpu = OK`, wiersze dla PID w `gpu.csv` (V4: nie zweryfikowano silników Video — nie używane w tym zadaniu).

## 12. Macierz zmian i ważność poprzednich wyników (A01–A13)

Binaria P01-A **nie miały zapisanych hashów** → nie wolno ich przypisać do finalnego buildu.

| Test | Zmiana kodu | Status wyniku P01-A | W Task 004 |
|---|---|---|---|
| A01 inwentarz GPU/LUID | `gpuinfo.rs` bez zmian, ta sama konfiguracja | pozostaje ważny (nie powtarzano) | — |
| A02 smoke WGC | `wgc.rs` przepisany | zastąpiony | A03R/A13R |
| A03 (10 min) | `wgc.rs` + struktury | historyczny (po naprawie RTV, bez hashów) | **A03R** |
| A04, A05, A06, A07/B, A08, A09, A11, A13 | `wgc.rs`, źródło, harness | zastąpione nowymi kryteriami | **A04R…A13R** |
| A10 macierz adapterów | zależy od `wgc.rs` | wymagał powtórzenia | **A10R: PASS** (4/4, 100%) |
| A12 DXGI DD | `dxgi_dup.rs` **bez zmian**; zmienił się tylko inny kod | pozostaje miarodajny dla niezmienionego kodu DXGI | nie powtarzano, brak zgody na monitor nie była potrzebna |

## 13. Wyniki scenariuszy (rzeczywiste uruchomienia)

### 13.1 Polecenia, wersje, hashe
Środowisko: Rust 1.100.1, Windows 11, plan zasilania Ultimate Performance, AMD iGPU `…11420` renderuje i przechwytuje. Polecenie: `pwsh -NoProfile -File scripts/run-p01ar.ps1 -SkipBuild -ResultsFile results-p01ar-final-1.json` (exit 1 z powodu 3 FAIL; 35,8 min). Wyniki: `perf-results/p01ar/results-p01ar-final-1.json`; log `perf-results/task004/p01ar-final-1.log`; surowe katalogi scenariuszy `perf-results/p01ar/a*-HHmmss/`.
Binaria **pierwszego** pełnego przebiegu (przed formatowaniem rustfmt): `mf-source 5535D506…`, `mf-capture 5FEDC8B7…`, `mf-harness 2F912876…`; `git_head af45b21`, 27 zmienionych plików. **Następnie `cargo fmt`** (zmiana wyłącznie białych znaków, zmienia numery linii w binarium → inne hashe); finalne binaria: `mf-source 015D6EE2…`, `mf-capture 39E0C535…`, `mf-harness 41781FB3…`, `mf-target 16D3D260…` — potwierdzone podzbiorem w §13.3.

### 13.2 Tabela wyników

| Test | Wynik | Kluczowe liczby |
|---|---|---|
| **A03R** WGC 1080p60, 10 min, scheduler 60 | **PASS** | PRIMARY **100%** (strict 100%), 36 001 unikalnych id, 0 brakujących, dostaw API 73 282 (51% re-dostaw), sloty 36 000 `new`/0/0, tick p95 1,66 ms, kopia GPU 0,42 ms; pamięć STABLE (−0,09 MiB), WS max 22,1 MiB, CPU capture 0,14% rdzenia, uchwyty 276→271, 0 żywych klatek i dzierżaw |
| **A04R** statyk | **FAIL** (kryterium `max_repeat_run`) | §8.2 |
| **A05R** zmiana rozmiaru | PASS | rozmiary 1280×720, 853×480, 640×360; 6 zmian; pula: utworzone 14, zniszczone 12, żywe 2; 0 dzierżaw |
| **A06R** utrata źródła | PASS | 14 powtórzeń, wykrycie 38–58 ms |
| **A07R** cykle życia | 4 PASS, **1 FAIL** (`same-item`), 2 informacyjne | §6.4 |
| **A08R** przeciążenie | PASS | §8.2 |
| **A09R** anulowanie/timeout | PASS | cancel 4 s: `cancelled`, zamknięcie 1,7 ms; cancel 0,5 s: `cancelled`; timeout: `duration_elapsed` 1,7 ms |
| **A10R** adaptery (stary orkiestrator) | PASS | 4/4 kombinacji render×przechwytywanie, 100%, 121–123 kl./s |
| **A11R** profile GPU | **FAIL** (kryterium p95 ticku) | §11 |
| **A13R** wstrzykiwanie błędów | PASS | `session-start`, `device`, błędna generacja, martwe źródło: exit 2 + komunikat, brak raportu, brak procesów |
| **A14** model czasu | PASS | §9 |
| **A15** 10 min animacja–statyk–animacja | PASS | §10 |

### 13.3 Podzbiór potwierdzający na finalnych (sformatowanych) binariach

Po zakończeniu pełnego zestawu zastosowano `cargo fmt` (wymóg Q-05; zmiana wyłącznie białych znaków, ale numery linii wchodzą do binarium — hashe zmieniły się). Żeby nie przypisywać wyników binariom, których nie zmierzono, na finalnych binariach (`mf-source 015D6EE2…`, `mf-capture 39E0C535…`, `mf-harness 41781FB3…`) powtórzono podzbiór: `scripts/run-p01ar.ps1 -Scenarios A13R,A05R,A09R,A08R,A14,A06R` (5,5 min, exit 0, `perf-results/p01ar/results-p01ar-final-confirm.json`): **wszystkie PASS** (A13R 4/4 exit 2; A05R 3 rozmiary, pula 14/12/2, 0 dzierżaw; A09R zamknięcie 13,2/1,4/1,5 ms; A08R 886 pominiętych slotów w 611 przedziałach, max 3 klatki; A14 7371 wierszy, 0 rozbieżności; A06R 14/14, wykrycie 43–63 ms). **Nie powtórzono** na finalnych binariach: A03R, A04R, A07R, A11R, A15 oraz A10R — ich wartości pochodzą z binariów sprzed formatowania (`5535D506…`/`5FEDC8B7…`/`2F912876…`); kod źródłowy różni się wyłącznie rozmieszczeniem białych znaków (narzędzie `rustfmt`), co **nie jest dowodem równoważności binarnej** i jest tu stwierdzone jako ograniczenie.

## 14. Bramki jakości

| Kontrola | Wynik |
|---|---|
| `quality.ps1 -Mode full -Strict` (Q-00…Q-17, bez Q-16) | **exit 0, 16 PASS / 0 FAIL / 0 BLOCKED / 0 NOT RUN** (Q-16 `N/A` w tym trybie); 119 testów debug + 119 release |
| Q-01/Q-02 dokumentacja (bieżąca i historyczna) | PASS |
| Q-05 rustfmt, Q-06 clippy `-D warnings` | PASS |
| Q-11 unsafe/FFI | PASS: 35 plików, 10 z `unsafe`/FFI (137 miejsc), wszystkie udokumentowane (nowe: `handles.rs`, `identity.rs`, `texpool.rs`) |
| Q-12 rejestr zależności | PASS: 16 pakietów (bez nowych; nowe tylko cechy `windows`: `Wdk_Foundation`, `Win32_Security`, `Win32_System_Com`) |
| Q-13 `cargo audit` / Q-14 `cargo deny` | PASS (1591 advisories, 19 crate'ów; advisories/bans/licenses/sources ok) |
| Q-16 `-Mode measure -Only Q-16 -Scenarios H10S,TESTS` na finalnym buildzie | **PASS**: `H10S` p95 kosztu ticku 4,17 ms (CPU 0% = kwantowanie, nie miara), `TESTS` 75 testów `missing=[]`; wynik związany z hashami bieżących binariów (`mf-harness 41781FB3…`, `mf-target 16D3D260…`); 1,9 min |
| `scripts/test-gates.ps1` (testy negatywne) | wyniki w §14.1 |
| Q-03 logo | `DCB6871F…` bez zmian |
| Q-17 procesy | brak `mf-*` po przebiegach |

Początkowa bramka (przed zmianami) także exit 0, 16 PASS; niestabilny test L-13 nie wystąpił — jego wyjaśnienie nie zależało od jego wystąpienia (§4.3).

### 14.1 Testy negatywne bramek
Pierwszy przebieg po dodaniu N27–N38: 44 przypadki, **2 odstępstwa — oba były wadami testów, nie bramek**: N31 (jednoelementowa tablica rozwijana do skalara w PowerShellu → `$u[0]` = „H”) i N6 (wstrzyknięcie zależało od konkretnej kotwicy w treści `HANDOFF.md`). Poprawiono testy (N31: `@(…)`; N6: dopisanie błędnego odnośnika zamiast podmiany konkretnej treści) bez osłabiania sprawdzanej bramki; wynik po poprawce: patrz §14.2.

### 14.2 Wynik po poprawce testów
Ponowne uruchomienie `scripts/test-gates.ps1` na finalnym stanie: **44 przypadki, 0 odstępstw** (N6 i N31 PASS); `quality.ps1 -Mode full -Strict` powtórzone po zakończeniu edycji dokumentacji: **exit 0, 16 PASS, 119 testów**; `check-docs.ps1 -Mode All`: exit 0 (liczba commitów w PROJECT_STATE zgodna ze stanem sprzed commita P01-AR; po commicie zaktualizowana).

## 15. Rozliczenie AR-01…AR-15

| ID | Kryterium | Status | Uzasadnienie |
|---|---|---|---|
| AR-01 | Domknięte P01-0R i Q-16 | **PASS** | §4.1–4.2; Q-16 PASS na finalnych binariach, wynik związany z hashami; P010R-01…12 rozliczone wg oryginalnej numeracji |
| AR-02 | Wyjaśniona niestabilność peak working set lub bezpieczna obsługa | **PASS (mechanizm jądra niezweryfikowany)** | §4.3; odtworzona, oznaczana bez korekty, test deterministyczny |
| AR-03 | Brak niekontrolowanego wzrostu uchwytów w cyklach capture | **CZĘŚCIOWO — NIE zaliczone automatycznie** | powtarzane sesje tego samego okna: bez wzrostu (`same-item` w 40 cyklach ×2 PASS, ale zarejestrowany przebieg 20-cyklowy FAIL 0,103 > 0,1); **nowe okno/element: +1 port ALPC (liniowo od liczby różnych źródeł)**; izolacja procesowa udowodniona (`switch-process`) jako propozycja do decyzji koordynatora (§6.4) |
| AR-04 | Prawidłowe zarządzanie różnymi źródłami | PASS z ograniczeniem | pojedynczy slot elementu zwalniany przy zmianie tożsamości; 20 kolejnych okien bez błędu (`switch`, `switch-process`); brak globalnego cache; ograniczenie: wzrost portów przy `switch` (AR-03) |
| AR-05 | Niezawodne wykrywanie zamknięcia źródła | **PASS** | 14/14 + 14/14 (podzbiór na finalnych binariach), 38–63 ms ≤ 2000 ms; statyczne źródło nie uznane za utracone |
| AR-06 | Brak przechwytywania innego okna po utracie źródła | **PASS z ograniczeniem** | druga sesja widzi tylko nowe źródło (3/3), błędna generacja → odmowa startu (2/2); nie odtworzono realnego recyklingu tej samej wartości HWND |
| AR-07 | Ograniczony zasobowo Frame Scheduler | **PASS** | pula ≤ 4, kolejka 2, jedna klatka na tick, brak serii nadrabiającej, testy 24 h; §8 |
| AR-08 | Poprawne zachowanie dla statycznego i dynamicznego obrazu | **CZĘŚCIOWO** | A04R **FAIL** na zarejestrowanym kryterium `max_repeat_run` (błędne założenie kryterium); wszystkie inne warunki A04R i A15 PASS; decyzja o redefinicji należy do koordynatora (L-22) |
| AR-09 | Udokumentowana podstawa czasu i monotoniczne timestampy schedulera | **PASS** | §9, A14 (0 rozbieżności), PTS bez naruszeń w A03R/A04R/A15, symulacja 24 h; interpretacja `SystemRelativeTime` niezweryfikowana |
| AR-10 | Wyjaśniony wzrost pamięci, ograniczone struktury | **PASS** | §10: przyczyna potwierdzona zmianą struktur; A03R −0,09 MiB, A15 −0,05 MiB po rozgrzewce |
| AR-11 | A03R spełnia pierwotne kryterium | **PASS** | 100% ≥ 99,5% (PRIMARY i strict); wykonane na binariach sprzed formatowania (§13.3) |
| AR-12 | Cykl życia tekstur, anulowanie, przeciążenie | **PASS** | A05R, A07R `stop-midframe`/`cancel-init`/`error-end`, A08R, A09R; dzierżawy 0 na końcu |
| AR-13 | Zmierzony narzut monitorowania GPU | **PASS (zmierzony); kryterium p95 A11R FAIL** | §11; odczyt GPU 1,1–1,2 ms; profil zalecany GPU co 5 s |
| AR-14 | `quality.ps1 -Mode full -Strict` | **PASS** | §14 |
| AR-15 | Dokumentacja, logo, procesy | **PASS** | §14; logo `DCB6871F…`; brak procesów `mf-*`; incydent (usunięcie 3 plików aliasem PowerShell `rd`, odtworzone bez straty) zapisany w §16 |

Zarejestrowane FAIL scenariuszy (zachowane, nie zmienione na PASS): **A04R**, **A07R `same-item`**, **A11R**. Poprzednie FAIL P01-A (A04/A06/A07) zachowane w raporcie P01-A.

## 16. Ograniczenia, ryzyka, nierozstrzygnięte kwestie

1. **Uchwyty ALPC przy nowych elementach (L-18)** — mechanizm niezweryfikowany; decyzja o izolacji procesowej (D-022) należy do koordynatora; nie zamykać AR-03 bez niej.
2. **`Closed` (L-17)** — przyczyna braku zdarzenia nieustalona; polegać wyłącznie na wykrywaniu redundantnym.
3. **A04R/A11R/A07R-same-item — kryteria zarejestrowane z góry okazały się wrażliwe lub oparte na błędnym założeniu** (serie powtórzeń, nachylenie 0,1, odczyt wątków w p95); FAIL zachowane; nie zmieniano kryteriów po fakcie.
4. **Ważność pomiarów:** jedno urządzenie, własne okno syntetyczne (nie gra), n = 1 przebieg 10-minutowy na scenariusz, procesy SteelSeries aktywne (R-16), Windows 11 (R-19). **R-03, R-04, R-08 pozostają OTWARTE** (brak testów gier, trybu pełnoekranowego wyłącznego, anty-cheatu, wpływu na FPS).
5. **Binaria:** pełny zestaw A03R/A04R/A07R/A11R/A15/A10R zmierzono na binariach sprzed `cargo fmt`; potwierdzono tylko podzbiór (§13.3).
6. **A12 (DXGI):** nie powtarzano (kod bez zmian); `dxgi_dup.rs` zachowuje wektory per klatka ograniczone twardym limitem czasu — w produkcie wymagane statystyki strumieniowe (L-24).
7. **Zero-copy:** nie deklarowane; liczba kopii wewnętrznych systemu `UNVERIFIED`; koszt kopii GPU mierzony na iGPU AMD (inne GPU/adaptery krzyżowe: A10R tylko przepływ klatek, nie koszt kopii).
8. **Incydent narzędziowy (2026-11-30):** skrypt aktualizujący dokumentację użył nazwy funkcji `Rd`, będącej aliasem `Remove-Item` w PowerShellu, i **usunął** `docs/adr/README.md`, `docs/DECISIONS.md` i `CHANGELOG.md`. Pliki odtworzono natychmiast: `DECISIONS.md` i `CHANGELOG.md` z kopii zabezpieczonej na początku zadania (hash SHA-256 identyczny z manifestem `baseline-manifest.json`; w zadaniu nie były jeszcze edytowane), `README.md` z Git; żadne dane nie zostały utracone. Zasada: nie nazywać funkcji pomocniczych skrótami aliasów (dopisano do HANDOFF).
9. **Eksperymenty rozpoznawcze (część aktywnego budżetu)** pozostawione jako kod diagnostyczny (`probe_stage` z sufiksami, `examples/ws_anomaly.rs`) — nie są ścieżką produkcyjną.

## 17. Handoff i rekomendacja zakresu P01-D

**Rekomendacja:** zanim rozpocznie się P01-D (kodowanie sprzętowe + weryfikacja V4 silników Video Encode/Decode), koordynator rozstrzyga: (1) D-022 — izolacja procesowa sesji capture vs akceptacja +1 portu ALPC na nowe źródło; (2) redefinicja kryterium A04R na zawartość (powtórzone id wśród wybranych slotów) zamiast serii `Repeated`; (3) czy A07R/A11R mają zostać zastąpione bardziej odpornymi kryteriami (nachylenie na dłuższym oknie, p95 bez odczytu wątków) — jako **nowe** kryteria, bez zmiany historycznych FAIL.
Zakres P01-D (po decyzjach): wejście enkodera = wyjście schedulera CFR (tekstura z puli `Lease`, PTS ze slotu, flaga zmiany rozmiaru), bez zmian modelu czasu; weryfikacja V4 liczników silników Video dla używanych adapterów (LUID `…11420` AMD vs `…1233B` NVIDIA — kopia między adapterami nieprzetestowana); testy na grze/trybie pełnoekranowym wymagają **osobnej zgody** i kontroli anty-cheat (R-03/R-04/R-08).
**Nie rozpoczęto:** P01-B, P01-C, P01-D, enkodowania, audio, muxingu, Instant Replay, odtwarzacza ani UI. Szczegóły startu następnej sesji: [HANDOFF.md](../HANDOFF.md).


## 18. Dopisek Task 005 (2026-12-01): nowe kryteria i rozliczenie AR-03/AR-08/AR-13

Historyczne FAIL z tego raportu (**A04R, A07R `same-item`, A11R**) oraz wszystkie wartości z §6–§13 pozostają **bez zmian**. Task 005 dodał **nowe** kryteria zarejestrowane przed pomiarem i zmierzył je na zamrożonym buildzie z manifestem ([raport końcowy](PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)); decyzje koordynatora: D-022 (izolacja procesowa jako kierunek ograniczonego PoC), A04R2, A07R2, A11R2 ([D-027](../DECISIONS.md)).

| ID | Wynik historyczny (Task 004) | Podstawa zmiany | Wynik nowego testu (Task 005) |
|---|---|---|---|
| AR-03 | CZĘŚCIOWO (+1 port ALPC na nowy element) | D-022 + A07R2 (rozgrzewka, baseline, ograniczony cache, trwały wzrost, izolacja) | **A07R2-A PASS ×2**, **A07R2-B PASS ×2** (supervisor 118 uchwytów i 1 port ALPC stałe przy 2 × 20 zmianach źródła; worker kończy się z każdą sesją) → AR-03 spełnione jako **wymaganie ograniczenia zasobów w zatwierdzonym modelu procesowym**; ryzyko pierwotnej przyczyny (L-18) **otwarte** |
| AR-08 | CZĘŚCIOWO (A04R FAIL: seria powtórzeń) | A04R2 (zawartość i oś czasu zamiast serii `Repeated`) | **A04R2 FAIL** — jedyny niespełniony warunek: 1 pominięty slot w fazie animowanej; statyk 14 339/14 339 slotów z poprawnym id, PTS i liczba slotów dokładne (L-29) |
| AR-13 | PASS (zmierzony) / A11R FAIL (p95 ticku harnessu) | A11R2 (profil benchmarków: 1000/5000 ms, wątki wyłączone) | **A11R2 PASS ×3** (p95 całkowitego kosztu ticku 1,63–2,24 ms, CPU ≤ 0,05%, błąd interwału p95 ≤ 0,41 ms) |
| AR-01 | PASS (Q-16 domknięte) | rewalidacja H01–H10 na finalnym buildzie (P010R-06/07) | Q-16 powiązane z binariami i manifestem; **H10 @1000 ms ×3 FAIL** (L-30) → AR-01 w pełnym zakresie nie spełnione |
| AR-11 | PASS (A03R 100%, binaria sprzed `cargo fmt`) | A03F na finalnym buildzie z workerem | **PASS: 99,994%** (≥ 99,5%) |
| AR-05, AR-06, AR-09, AR-10, AR-12 | PASS | powtórzone na finalnym buildzie w modelu Supervisor + Worker (A06F, A14F, A15F, A05F, A08F, A09F, A13F) | **PASS** (zob. raport końcowy §I) |
