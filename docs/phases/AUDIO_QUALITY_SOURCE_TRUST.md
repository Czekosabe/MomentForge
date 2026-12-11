# Task 031 — jakość audio na nieciągłościach, model zaufania do źródeł i usprawnienia procesu pracy (raport fazy)

Status: **ZAAKCEPTOWANY WARUNKOWO (D-228) — publikowany jako commit 29 po zaliczeniu bramek** (polecenie koordynatora z 2026-12-11; punkt wyjścia: commit `574e25c` = `origin/main`, migawka `chk-task031-start-20261211`). W fazie wykonania bez commita i push (polecenie §9); publikacja po akceptacji — §15.

## 1. Zakres, autoryzacja i budżet (§1, §8)

Autoryzacja bez zmian względem Task 029/030 (§8): własne kontrolowane generatory audio i ich autoryzowane drzewa, własne okna testowe, process loopback INCLUDE, ≤ 300 s jednego ciągłego przebiegu rzeczywistego, artefakty lokalnie poza Git; dłuższe osie w pełni syntetyczne dozwolone. **Nieautoryzowane i niewykonane:** mikrofon, rzeczywiste gry, prywatne aplikacje, dźwięk systemu, zmiana urządzeń, głośności i routingu, sterowniki i urządzenia wirtualne. D-149 obowiązuje. Właściciel nie uczestniczył w testach.

Budżet (D-226): ≤ 10 000 s aktywnej pracy w trzech rejestrach — `perf-results/task031/budget` (pula funkcjonalna 4500 s: diag/dev/build, limit polecenia 1200 s; pula końcowa 3500 s: rev/official/gate/pub) i `perf-results/task031/budget-tg` (2000 s, wyłącznie pełne `test-gates`, limit polecenia 1800 s — tylko w tym zadaniu). Rezerwa na pomiary oficjalne, przegląd, bramki i weryfikację końcową: 3500 + 2000 = 5500 s (wymagane ≥ 5500 s). Uzasadnienie wystarczalności (rzeczywiste czasy Task 030): `test-gates` 1178 s, Strict 725 s, `aud-g4` 1354 s, przegląd 430 s. Globalnych limitów nie zmieniano.

## 2. Usprawnienia procesu (§2; D-219…D-221)

- **Procedury** [docs/procedures/DIAGNOSE.md](../procedures/DIAGNOSE.md) i [docs/procedures/RETRO.md](../procedures/RETRO.md): krótkie adaptacje umiejętności Matt Pocock Skills (`de544d8`, MIT; pełny tekst licencji i atrybucja w RETRO.md). Nie zainstalowano pluginu ani MCP, hooków ani automatycznych aktualizacji. Globalna konfiguracja Claude Code bez zmian. Procedury nie mają pierwszeństwa przed zasadami projektu.
  - DIAGNOSE (8 kroków): objaw i naruszony kontrakt → szybka reprodukcja (< 60 s) → minimalizacja → falsyfikowalne hipotezy → eksperymenty rozróżniające → pomiar przed optymalizacją → minimalna poprawka z testem regresji → weryfikacja scenariusza pierwotnego. Instrumentacja tymczasowa jest znakowana `MF-DIAG-<zadanie>-<id>` i przed zamrożeniem usuwana (`git grep -n "MF-DIAG-"` musi być puste). Dowody trafiają do `perf-results/<zadanie>/diag/`.
  - RETRO: 5 kategorii, błąd mechaniczny → test zamiast instrukcji, ≤ 10 linii w raporcie fazy; może rekomendować, nie autoryzuje.
- **Reguła przed zamrożeniem** (AGENTS.md §6a pkt 2): każde nowe lub istotnie zmienione kryterium automatyczne ma przed zamrożeniem trzy rzeczy: dowód wykrywania błędu (mutacja albo test negatywny), przebieg deweloperski scenariusza reprezentatywnego oraz zapisane warunki PASS/FAIL/BLOCKED/NOT RUN. Kryteriów nie zmienia się po niekorzystnym wyniku oficjalnym.
- **Przegląd dwuosiowy** (§6a pkt 3): oś A obejmuje polecenie i kryteria, oś B architekturę, bezpieczeństwo i UNSAFE_INVENTORY. Domyślnie jeden recenzent ze świeżym kontekstem.
- Zmiany w instrukcjach są minimalne: wiersz mapy i §6a w AGENTS.md, jeden akapit w CLAUDE.md.

## 3. L-241 — przewidywalność `test-gates` (§4; D-222)

**Zmiana:** `scripts/gate-timing.ps1` (nowy moduł) i `scripts/test-gates.ps1`:
- czas każdego przypadku: pole `seconds` w wierszu wyniku i w JSON;
- baner przed startem: szacunek z poprzedniego **pełnego** przebiegu, 5 najdroższych przypadków, rezerwa względem limitu polecenia (`MF_GUARD_TIMEOUT_S`, eksportowany przez `resource-guard.ps1` wyłącznie dla procesu potomnego) z werdyktem OK / TIGHT (< 15 % szacunku) / OVER / UNKNOWN;
- na końcu sekcja `timing` (czas całkowity, limit, szacunek, 10 najdroższych przypadków);
- ograniczona historia `perf-results/gate-timing-history.jsonl` (50 rekordów, tylko pełne; uszkodzone linie pomijane).

Szacunek jest oznaczony jako „estimate, not a guarantee”, a rekord startowy (bootstrap: 1178 s z rejestru Task 030, bez czasów przypadków) ma jawnie podane źródło. **Bez zmian:** znaczenie wyników, kody wyjścia, kolejność i zbiór przypadków (nic nie jest pomijane), mechanizmy publikacji. `check-publication.ps1`/`test-publication.ps1` nie zależą od zmienionych plików, więc `test-publication` → N/A.

**Siła testów:**
- nowe przypadki GT-1…GT-9 w `test-gates.ps1` (125 przypadków zamiast 116; GT-9 po przeglądzie — błędne typy pól historii); 8 mutacji modułu (M1–M8), każda wykryta (`perf-results/task031/diag/gate-timing-mutations.txt`; pierwsza wersja GT-5 była tautologią i została poprawiona przed tabelą — przykład działania reguły przed zamrożeniem);
- przypadek G9 w `test-resource-guard.ps1` (eksport limitu do potomka, rodzic bez zmian): 13/13 PASS, mutacja wykryta.

**Optymalizacja:** zgodnie z poleceniem tylko tam, gdzie pomiar wskaże koszt. Pierwszy pełny przebieg z czasami przypadków jest częścią bramek końcowych (§11). Testów długoterminowego dryfu nie skracano.

## 4. L-240 — jakość audio na zdarzeniach umieszczenia (§5; D-223, D-225)

### 4.1 Diagnoza (DIAGNOSE)

- **Objaw i kontrakt:** `aud-g4` `S-sim-drift-nocorr-250` — energia w pasmach obcych ról 46–50 dB poniżej odniesienia (kryterium przesłuchu: 60 dB) wyłącznie w oknach zdarzeń umieszczenia.
- **Reprodukcja** (2,3 s, deterministyczna, bez przechwytywania, kodera i dekodera): test `hard_placement_cuts_splatter_into_the_bands_of_other_roles` (`crates/audio-capture-win/tests/placement_spectrum.rs`, ta sama analiza co sprawdzanie pliku: Goertzel z oknem Hanna, okna 100 ms, każdy kanał osobno). Twarde umieszczenie daje najgorzej −40,2 dB przy nakładaniu i −38,2 dB przy luce; zgadza się to z `aud-g4`.
- **Gdzie powstają nieciągłości:** luka (wstawiona cisza, gdy źródło jest „spóźnione” ponad tolerancję 96 ramek), nakładanie (odrzucenie `w − e` ramek), utrata lub odrzucenie źródła (koniec danych w środku przebiegu). Nie są nimi: cisza prowadząca, pakiety oznaczone przez źródło jako ciche, naturalny koniec źródła, odcięcie rozgrzewki, koniec obrazu.
- **Hipotezy:**
  - H1 — skok przebiegu daje energię szerokopasmową, więc rampy ją usuwają;
  - H2 — wcięcie obwiedni o szerokości ~L może nadal przeciekać do najbliższego obcego pasma, więc długość L trzeba zmierzyć.

  Przegląd długości rampy (role B, A i C; 8 faz cięcia) pokazał, że wynik nie zmienia się monotonicznie z długością: dla roli A przy luce 6 ms daje −58,8 dB, a 7 ms −82 dB. Przegląd po rozmiarach zdarzeń (±97…±2400 ramek, role A i B, 8 faz) dał najgorszy przypadek:

  | Rampa | Najgorszy poziom |
  |---|---|
  | 5 ms | −60,8 dB (A −240) |
  | 7 ms | −65,6 dB |
  | 8 ms | −69,8 dB |
  | 10 ms | −71,5 dB |
  | 12 ms | −70,3 dB |
  | 15 ms | −74,2 dB |

  **Wniosek:** 2–5 ms nie wystarcza dla najbliższej pary ról (A 500 Hz / K 830 Hz). Wybrano 10 ms (480 ramek), z zapasem ≈ 11 dB do progu na poziomie próbek.

### 4.2 Mechanizm (`recording-core`, `Placer::with_smoothing`; domyślnie włączony)

Rampy mają kształt podniesionego kosinusa, L = 10 ms, maksymalnie 20 ms.
- **Luka:** wyciszenie umieszczonych ramek przed ciszą i narastanie pierwszych ramek po niej. Cisza pozostaje dokładnie zerowa — luka nigdy nie jest wypełniana, co odróżnia łagodzenie nieciągłości od ukrywania utraty danych.
- **Nakładanie:** przenikanie ostatnich L umieszczonych ramek w **ten sam strumień** przesunięty o `drop` ramek. Są to ramki odrzucane przez nakładanie, a dalej ramki samego pakietu, czyli wyłącznie już przyjęte próbki tej ścieżki. Mieszanie różnych źródeł nie jest możliwe konstrukcyjnie: `Placer` należy do jednej ścieżki.
- **Utrata lub odrzucenie źródła** (`source_lost`, idempotentne): wyciszenie wyłącznie ramek już umieszczonych. Żaden pakiet oczekujący po utracie nie jest umieszczany, bo stan „żywy” jest wyłączany przed wygładzeniem. Wygładzenie nie opóźnia ani nie łagodzi samej decyzji o utracie.

Wygładzanie zmienia tylko ramki wciąż wstrzymane (HOLD 500 ms), więc **nie dodaje opóźnienia**. Rampa sięgająca ramek już zapisanych jest skracana i liczona (`smoothing_short`). Nie zmienia liczników, pozycji ani długości ścieżki: tożsamości rozliczenia są nienaruszone. Nie wzmacnia sygnału (zysk ≤ 1, suma zysków przenikania = 1), a ścieżka bez zdarzeń pozostaje bit w bit. Dziennik zdarzeń (rodzaj, ramka, rozmiar, ramki wygładzone) jest ograniczony do 256 wpisów, nadmiar jest liczony. Pamięć na jedno przenikanie: ≤ L ramek. Przełącznik `--no-placement-smoothing` służy wyłącznie kontrolom porównawczym.

### 4.3 Testy i siła testów

11 testów `smoothing_tests` (`crates/recording-core/src/audio.rs`):
- brak zdarzenia: bit w bit, także z korekcją;
- luki 97/150/480/2400 ramek i nakładania 97/150/480/2400 ramek (dodatnia i ujemna korekcja): zmienione tylko rampy, liczniki identyczne, ciągłość krawędzi, kontrola twardego cięcia;
- pełnoskalowy prostokąt w przeciwfazie (bez przesterowania, kanały pozostają przeciwne) i impuls (nie wzmocniony);
- wiele zdarzeń;
- cisza oznaczona przez źródło (nie wygładzana) i narastanie po niej;
- ramki już zapisane (rampa skrócona i liczona);
- utrata tożsamości z oczekującymi pakietami (żaden nie trafia do pliku, wyciszone tylko ramki umieszczone);
- naturalny koniec źródła i koniec obrazu (bez zmian);
- ograniczenie dziennika i długości rampy.

Przeciążenie kolejki kończy się luką (D-211) i jest pokryte przypadkami luk oraz istniejącymi testami przeciążenia. Test widmowy na poziomie próbek `smoothed_placement_events_stay_below_the_crosstalk_threshold_in_every_foreign_band`: role A i B, 10 rozmiarów zdarzeń, 4 fazy, ±2500 ppm, próg −60 dB; wynik deweloperski −73,2 dB.

**Mutacje** (`perf-results/task031/diag/smoothing-mutations.txt`): S1–S8 wykryte. Były to: wyłączone wygładzanie, brak narastania po luce, przenikanie bez przesunięcia, brak wyciszenia przy utracie, umieszczanie pakietów po utracie, zysk > 1, nieograniczony dziennik, wyciszenie złego okna. Pierwsza wersja oceny mutacji nie odróżniała błędu kompilacji od wykrycia; poprawiono ją przed użyciem wyniku.

### 4.4 Weryfikacja w zdekodowanym pliku — kryteria i przebiegi deweloperskie przed zamrożeniem

Nowe scenariusze sterownika (kryteria w nagłówku `mf-audio-drive.rs`, zarejestrowane przed `aud-g5`):
- `sim-place-smooth`: wyłącznie umieszczanie, wygładzanie domyślne, źródło symulowane ±2500 ppm, czyli wiele zdarzeń;
- `sim-place-hard`: ten sam scenariusz bez wygładzania jako kontrola rozróżniająca.

Przesłuch właściwy i rozprysk własnego sygnału rozróżniane są **położeniem**: okna z dziennika zdarzeń pracownika (±1 okno) kontra wszystkie pozostałe okna.

**Przebieg deweloperski 1** (`perf-results/task031/guard/run-dev-place-2.log`):
- nakładania z wygładzaniem: 91,1 dB poniżej odniesienia;
- kontrola twarda: 40,9 dB;
- **luki z wygładzaniem: 51,9 dB — poniżej pierwotnego progu 60 dB.**

Diagnoza (H3, H4):
- H4 (jitter znaczników) obalona: to samo źródło symulowane przepuszczone przez sam `Placer` daje 86,9 dB (`sim_source_events_through_the_placer_alone`).
- H3 (kodek) potwierdzona (`sim_source_events_through_the_codec`, ten sam FFmpeg, AAC 128k): luka wygładzona przed kodekiem ma 86,9 dB, po AAC 56,2 dB. Rampy 15 i 20 ms dają po kodeku 50,7 i 53,0 dB, więc długość rampy nie pomaga. Dla porównania: czysty ton po AAC 97,7 dB, nakładania po AAC ≈ 90 dB.

Spadek obwiedni do ciszy jest dla kodera transjentem, a powstałe składowe pochodzą z **własnego sygnału ścieżki**, nie z innego źródła. Jedynym sposobem uniknięcia go byłoby wypełnienie luki, czyli ukrycie utraty danych — zabronione.

**Decyzja D-225 (przed jakimkolwiek przebiegiem oficjalnym, jawnie zapisana w nagłówku):**

| Kryterium | Próg |
|---|---|
| przesłuch poza zdarzeniami | 60 dB |
| nakładania w pliku | 60 dB |
| poziom próbek (bez kodeka), luki i nakładania | 60 dB |
| luki w pliku (`PLACE_GAP_SPLATTER_DB`) | **45 dB** |

Przy lukach wszystkie okna sprawdzania nieobecności na ścieżce 1 są raportowane, a nie oceniane — jak dla awarii tworzących luki w `sim-fault` (Task 030). Pozostały artefakt kodeka zapisano jako ograniczenie L-242.

**Przebieg deweloperski 2** (`run-dev-place-3.log`, po zmianie):

| Scenariusz | +2500 (nakładania) | −2500 (luki) |
|---|---|---|
| kontrola twarda | 43,8 dB (widoczny; granica 60) | 40,6 dB (widoczny; granica 45) |
| wygładzanie | **90,0 dB** PASS | **49,3 dB** PASS |
| przesłuch poza zdarzeniami | ≥ 65,7 dB | ≥ 65,7 dB |

Margines dla luk jest mały (4,3 dB; przebieg 1: 6,9 dB).

**Koszt** (bench, 600 s dźwięku, 725 zdarzeń, wersja release): umieszczanie bez wygładzania 0,0043 % rdzenia, z wygładzaniem 0,0081 % rdzenia; dla porównania korekcja dryfu 0,25 %. Na ścieżce rzeczywistej koszt mierzony jest próbkowaniem przebiegów `P-*` w `aud-g5`.

## 5. L-234 — docelowy model zaufania do źródeł (§6; D-224)

Projekt: [ADR 0063](../adr/0063-audio-source-trust-and-consent-model.md) — **PROPONOWANY**, wyłącznie projekt, bez implementacji i bez przechwytywania rzeczywistych aplikacji. **L-234 pozostaje otwarte**; granice L-238 bez zmian.

Rdzeń projektu:
- trzy zakresy zgody: Z1 jeden proces (każdy potomek kończy źródło, bo API nie umie go wyłączyć), Z2 proces i jego zmieniające się drzewo, Z3 plik wykonywalny w kolejnych uruchomieniach — zawsze konkretna tożsamość (PID + czas utworzenia + ścieżka + skrót lub podpis), nigdy nazwa;
- launcher nie przenosi zgody na grę spoza swojego drzewa;
- śledzenie drzewa zdarzeniami Job Object tam, gdzie to możliwe — odpytywanie **nie** izoluje dynamicznego drzewa (ryzyko R1 jawne);
- otwarte uchwyty celu i członków drzewa przeciw ponownemu użyciu PID;
- nakładanie źródeł odrzucane na starcie i raportowane w trakcie;
- po utracie lub odwołaniu zgody żadna później zarejestrowana ani niepotwierdzona próbka nie trafia do nagrania;
- bezwarunkowo: tylko INCLUDE, nigdy EXCLUDE, loopback urządzenia, mikrofon ani dźwięk systemu.

Ryzyka resztkowe R1–R6 oraz lista eksperymentów (wyłącznie własne procesy testowe) są wymagane przed implementacją w osobnym zadaniu.

## 6. Plan odchudzenia dokumentacji (§3)

[docs/research/DOCS_SLIMMING_PLAN.md](../research/DOCS_SLIMMING_PLAN.md) — wyłącznie plan do osobnej akceptacji koordynatora; nic nie przeniesiono ani nie usunięto.
- Zestaw startowy: 259 988 B, cel ≈ 77 KB (szacunek).
- Rejestry `DECISIONS`/`KNOWN_ISSUES`: 342 491 B, cel ≈ 95 KB jako indeksy z archiwum dosłownym.
- Zależności DOC-01/03/07/08/09, `check-publication` (wiersz D-109) i `test-gates` N6 zostały sprawdzone.
- Proponowana jest kontrola integralności archiwum (zbiór ID i skróty SHA-256 przeniesionych fragmentów). Oszczędności tokenów nie zmierzono.

## 7. Hallmark i Anatomy (§7)

Notatka: [EXTERNAL_INSPIRATIONS.md §9](../research/EXTERNAL_INSPIRATIONS.md#9-task-031--matt-pocock-skills-hallmark-anatomy-analiza-tylko-do-odczytu-nic-nie-zainstalowano).
- Hallmark (`04977e1`, MIT) jest źródłem zasad projektowania i dostępności na przyszły etap UI; `UI_STATES.md` odroczone.
- Anatomy (`1482e84`, MIT) nie przyjęte; preferowane są proste diagramy techniczne z rzeczywistych danych.
- Żadnego z narzędzi nie zainstalowano.

## 8. Przegląd niezależny (§2, §9; D-221)

Jeden recenzent ze świeżym kontekstem, tylko do odczytu, bez uruchamiania (326 s). Oceniał dwie osie: A — polecenie i kryteria; B — architektura, bezpieczeństwo, UNSAFE_INVENTORY. Wynik: **0 BLOCKER, 1 MAJOR, 7 MINOR.** Potwierdzono:
- rampy zmieniają wyłącznie ramki wstrzymane;
- zysk ≤ 1;
- rozliczenie nienaruszone;
- pamięć ograniczona;
- przy wygładzaniu 0 ścieżka jest identyczna z HEAD;
- kontrola `aud-g4` jest zachowana;
- brak nowego `unsafe`;
- licencja MIT zachowana;
- ADR 0063 kompletny i pozostawia L-234 otwarte.

Poprawki przed zamrożeniem `aud-g5`:

- **MAJOR — próg 45 dB dla luk.** Recenzent wskazał, że kryterium zmieniono po przebiegu deweloperskim scenariusza o tej samej nazwie, wbrew §4e.1, a przełącznik `gaps` działał na cały przebieg. Rozwiązanie:
  - pierwsze formy `sim-place-smooth`/`sim-place-hard` przywrócono dosłownie (60 dB w każdym oknie zdarzenia) i uruchomiono oficjalnie bez zmian;
  - zmienione kryterium otrzymało **nowe** scenariusze `sim-place-smooth-kind`/`sim-place-hard-kind` z granicą **dla każdego okna** według rodzaju zdarzenia (D-225);
  - zasadność progu 45 dB pozostaje **do decyzji koordynatora**;
  - `place-smoothed` sprawdza teraz każde zdarzenie z dziennika (zaostrzenie, MINOR 4).
- **MINOR 1** (utrata): pętla opróżniania nie kończyła źródła po `Lost`, a utrata przed początkiem osi czasu wyciszała, zanim umieszczono wcześniej dostarczone pakiety. Poprawka: `live = false` także przy opróżnianiu oraz odroczone `source_lost` (`loss_pending`) po umieszczeniu pakietów sprzed utraty. Testy: `a_loss_before_the_origin_…`, `a_loss_read_while_the_track_is_drained_…`; mutacje S9 i S10 wykryte.
- **MINOR 2:** przy `skip > 0` przenikanie używało złego przesunięcia; teraz w obu gałęziach jest jeden skok `skip + drop` (bez wpływu na bezpieczeństwo — wyłącznie własne ramki).
- **MINOR 3:** zdarzenia spoza zdekodowanego pliku są pomijane i liczone (`events_outside_file`), bez paniki.
- **MINOR 5:** moduł czasu bramek nie może zatrzymać przebiegu ani zmienić wyniku (`try`, GT-9, mutacja M8 wykryta).
- **MINOR 6:** test przy korekcji jest bezwarunkowy (korekcja włączona, 0 zdarzeń, bit w bit). Test impulsu sprawdza położenie i wartość, `gain × impuls`. Kryterium widmowe obejmuje ±480.
- **MINOR 7** (dokumentacja): uzupełniono raport fazy, D-219…D-227 i KNOWN_ISSUES. W ADR 0063 zachowanie strumienia po zakończeniu celu oznaczono jako *niezweryfikowane*.

Po poprawkach: clippy i testy zielone, mutacje S1–S10 wykryte (`perf-results/task031/diag/smoothing-mutations.txt`; pierwsza runda zachowana jako `smoothing-mutations-r1.txt`), przebieg deweloperski 4 (osiem scenariuszy `sim-place-*`, `run-dev-place-4.log`) zgodny z oczekiwaniem. Drugiego recenzenta nie powoływano: ryzyko poprawek jest lokalne i pokryte testami oraz mutacjami.

## 9. Wyniki oficjalne — generacja `aud-g5` (§9)

Przed zamrożeniem: fmt, clippy `-D warnings`, Q-11 (SAFETY, 259 plików), Q-19 PASS; `git grep "MF-DIAG-"` puste. Zamrożenie: `perf-results/task031/frozen-aud-g5` (4 binaria), `manifest-aud-g5.json` (280 źródeł, 5 konfiguracji, 4 binaria, 1 skrypt), migawka `gen-aud-g5` (skrót treści `da572e20d47e`).

**Wynik: 56 PASS / 1 FAIL / 0 BLOCKED / 0 NOT RUN** (część 1: 23 PASS, 450 s; część 2: 29 PASS + 1 FAIL, 823 s; część 3: 4 PASS, 342 s). Żaden przebieg nie był powtarzany. Po pomiarach: manifest `aud-g5` **PASS**, rejestr zamrożeń **PASS** (78 generacji, 332 artefakty).

- **Regresja Task 029/030** (progi bez zmian): wszystkie PASS — `abc` ×3, `a-alone`, `b-alone`, `ab`, `child`, `late`, `stop-one`, `patterns`, 6 przypadków negatywnych tożsamości, `exit-early`, `fault-disk`, `repeat`, `video-lost`, A/V 1080p60 ×3, `neg-orphan` ×2, `sim-drift` od −250 do +250 ppm, 11 awarii symulowanych.
- **Kontrola historyczna `S-sim-drift-nocorr-250`** (twarde umieszczenie, bez zmian): w tym przebiegu PASS (ścieżka 1: najwyżej 73,9 dB poniżej odniesienia). Potwierdza to zależność od fazy cięcia (aud-g4: 46–50 dB, FAIL). To odniesienie historyczne, nie kryterium L-240; historyczny FAIL `aud-g4` pozostaje bez zmian.
- **Przebieg długi** (280 s, 1080p60, +250 ppm): 42 kontrole PASS; nachylenie pamięci prywatnej pracownika −1,0 MiB/min; uchwyty 375 → 239; wątki 22 → 5.
- **L-240** (ścieżka 1 = źródło symulowane, 36 zdarzeń w każdym przebiegu, wszystkie w dzienniku, 0 poza plikiem; „dB” = ile najwyższy poziom obcych ról jest poniżej odniesienia):

| Przebieg | Okna zdarzeń | Poza zdarzeniami (przesłuch) | Werdykt |
|---|---|---|---|
| `P-sim-place-smooth-2500` (pierwsza forma, nakładania) | 85,5 dB | 92,9 dB | PASS |
| `P-sim-place-smooth--2500` (pierwsza forma, luki) | **52,5 dB** (granica 60) | 71,4 dB | **FAIL** — oczekiwany, kodek (§4.4) |
| `P-sim-place-hard-2500` (kontrola) | 43,0 dB | 92,2 dB | PASS (rozprysk widoczny) |
| `P-sim-place-hard--2500` (kontrola) | 38,0 dB | 80,4 dB | PASS (rozprysk widoczny) |
| `P-sim-place-smooth-kind-2500` | 90,1 dB (granica 60) | 73,6 dB | PASS |
| `P-sim-place-smooth-kind--2500` | 50,3 dB (granica 45) | 78,2 dB | PASS |
| `P-sim-place-hard-kind-2500` | 44,3 dB (> granicy 60) | 93,0 dB | PASS (widoczny) |
| `P-sim-place-hard-kind--2500` | 39,6 dB (> granicy 45) | 93,7 dB | PASS (widoczny) |

  Wygładzanie poprawia nakładania o ≈ 42–46 dB i luki w pliku o ≈ 11–14 dB; przed kodekiem luki poprawiają się o ≈ 48 dB. We wszystkich 8 przebiegach przesłuch poza zdarzeniami wynosi ≥ 71 dB, czyli brak przesłuchu obcego źródła. We wszystkich przebiegach `P-*` synchronizacja, znaczniki, A/V i dryf ścieżek przechodzą, a rozliczenie się zgadza.
- **Koszt wygładzania:**
  - bench (wersja release, 600 s, 725 zdarzeń): 0,0042 % → 0,0081 % rdzenia (+0,004 punktu procentowego; dla porównania korekcja dryfu 0,25 %);
  - pamięć: ≤ 960 ramek na jedno przenikanie plus dziennik ≤ 256 wpisów;
  - opóźnienie: 0 (działa na ramkach wstrzymanych);
  - na ścieżce rzeczywistej pamięć prywatna pracownika w przebiegach `P-*` wynosi 35,0–35,7 MiB, bez różnicy z wygładzaniem i bez. CPU pracownika (0,4–5,7 % rdzenia) jest zdominowane przez przechwytywanie i kodowanie, więc nie przypisuje się go wygładzaniu.
- **Czego to nie dowodzi:** wyniki dotyczą źródeł symulowanych i własnych generatorów. Nie są weryfikacją fizycznego mikrofonu ani urządzenia (NOT RUN — nieautoryzowane).

## 10. Budżet (§1; D-226)

Aktywny czas według rejestrów, przed końcowym Strict:

| Rejestr | Zużyte |
|---|---|
| pula funkcjonalna | 1534 s z 4500 (diag 263, dev 755, build 516) |
| pula końcowa | 2068 s z 3500 (przegląd 326, oficjalne 1742 — zamrożenie, części 1–3, weryfikacja manifestu) |
| `budget-tg` | 1519 s z 2000 (jeden pełny `test-gates`) |
| **razem** | **≈ 5121 s z 10 000** |

Na pomiary oficjalne, przegląd i bramki przeznaczono ≥ 5500 s. Końcowy Strict liczony jest w puli końcowej (pozostało 1432 s). Nie przyznano dodatkowego budżetu i nie zmieniono limitów globalnych.

## 11. Bramki końcowe (§9)

- **Przed zamrożeniem:** `cargo fmt --check` PASS, `clippy -D warnings` PASS, Q-11 PASS, Q-19 PASS, testy `recording-core`/`audio-capture-win`/`capture-win` PASS, brak instrumentacji `MF-DIAG-`.
- **`check-docs -Mode All`:** PASS.
- **Pełne `test-gates`:** **125 przypadków, 0 niezgodnych z oczekiwaniem, kod 0.**
  - Czas: 1516 s; szacunek z poprzedniego pełnego przebiegu 1178 s, limit 1800 s. Rezerwa przed startem ≈ 622 s (OK), rzeczywista 284 s.
  - Najdroższe przypadki: P0 (kontrola pozytywna — pełna szybka bramka na kopii drzewa) 652,8 s = 43 % przebiegu, N2 119,5 s, N3 50,9 s, N1 30,4 s, N6 29,5 s.
  - **Wniosek L-241 (pomiar, nie optymalizacja):** szacunek z rekordu startowego był zaniżony o 29 %, bo rekord startowy nie zawierał czasów przypadków (dotyczył też 116 przypadków), a koszt dominuje jeden przypadek. Kandydat do przyszłej optymalizacji: P0 i przypadki kompilacyjne N1–N4 (wspólny katalog `target` kopii). W Task 031 niczego nie optymalizowano. Kolejne szacunki pochodzą już z rzeczywistego pełnego przebiegu w historii.
- **`test-publication`:** N/A — skrypty publikacji bez zmian.
- **Końcowy pełny Strict** (`quality.ps1 -Mode full -Strict`): uruchamiany po zakończeniu dokumentacji na końcowym drzewie. Wynik, hash drzewa i migawka końcowa `chk-task031-final-20261211` są zapisane w lokalnych dowodach (`perf-results/task031/`) i w raporcie końcowym dla koordynatora. Ten dokument nie może zawierać hasha drzewa, w którym się znajduje.

## 12. Ograniczenia i ryzyka

- **L-242:** artefakt kodeka przy lukach. Kryterium 45 dB dla luk w pliku wymaga decyzji koordynatora (D-225). Pierwsza forma (60 dB) daje FAIL, zachowany.
- **L-234:** otwarte. ADR 0063 to tylko projekt, a wymagane eksperymenty nie zostały wykonane.
- **L-241:** `test-gates` trwa ≈ 1500 s — powyżej ogólnego limitu polecenia 1200 s. Limit 1800 s obowiązywał tylko w Task 031. Przyszłe zadania potrzebują albo takiej samej zgody, albo optymalizacji P0.
- **Weryfikacja:** wyłącznie źródła symulowane i własne generatory. Mikrofon, rzeczywiste aplikacje i gry: NOT RUN (nieautoryzowane). D-149 obowiązuje.
- **Plan dokumentacji:** oszczędność tokenów niezmierzona — podane są wyłącznie rozmiary.

## 13. Retrospektywa (RETRO, ≤ 10 linii)

1. **Działało:** DIAGNOSE (hipotezy H1–H4 sprawdzane pomiarem) szybko oddzieliło artefakt kodeka od błędu umieszczenia; diagnoza przed kodekiem i po nim była rozstrzygająca.
2. **Działało:** mutacje S1–S10 i M1–M8 wykryły dwie tautologie testów (GT-5, ewaluator mutacji liczący błędy kompilacji jako wykrycia) przed zamrożeniem.
3. **Nie działało:** kryterium luk zmieniono najpierw w obrębie tej samej nazwy scenariusza, co wychwycił przegląd (MAJOR). Wniosek: przy zmianie progu od razu tworzyć nowy scenariusz (§4e.1).
4. **Nie działało:** rekord startowy szacunku czasu bez czasów przypadków zaniżył szacunek o 29 %.
5. **Rekomendacja (nie autoryzacja):** w kolejnym zadaniu rozważyć optymalizację P0 na podstawie historii czasów; decyzja o formacie lub przepływności audio przed zmianą kryteriów luk.

## 14. Status

Zakres §1–§9 wykonany. Wynik pomiaru `aud-g5` to 56 PASS / 1 FAIL; FAIL jest zachowany i jest wynikiem przewidzianym przed przebiegiem dla pierwszej formy kryterium. Do decyzji koordynatora:
- D-225 (próg 45 dB dla luk w pliku);
- plan odchudzenia dokumentacji;
- ADR 0063;
- publikacja.

Bez commita i bez push. Task 032 nie został rozpoczęty.

## 15. Akceptacja końcowa i publikacja (decyzja koordynatora z 2026-12-11; D-228…D-231)

Koordynator warunkowo zaakceptował Task 031 (D-228) bez nowej rundy implementacyjnej. Ta sekcja rozlicza warunki akceptacji. Kod produkcyjny, konfiguracja i skrypt pomiarowy nie zmieniły się po zamrożeniu `aud-g5`; zmiany po akceptacji dotyczą wyłącznie dokumentacji.

### 15.1 Wznowienie

- HEAD = `origin/main` = zdalny `main` = `574e25c`.
- Drzewo robocze identyczne z migawką `chk-task031-final-20261211` (`DiffLive`: identical; Verify PASS, skrót treści `1f056d6260eb`).
- Manifest `aud-g5` PASS (280 źródeł, 5 konfiguracji, 4 binaria, 1 skrypt); rejestr zamrożeń PASS (78 generacji, 332 artefakty).
- Migawka wznowienia: `chk-task031-final-20261211` — drzewo przy wznowieniu było z nią identyczne (`DiffLive`), więc jest dokładnym punktem wznowienia; osobnej, identycznej kopii nie tworzono. Migawka po zmianach akceptacyjnych: `chk-task031-pub-20261211` (§15.8).

### 15.2 D-225 / L-242 — rozliczenie (D-229)

**Eksperyment kontrolowany**, w pełni syntetyczny:
- tymczasowy crate poza drzewem Git (`perf-results/task031/diag/d225/`), linkujący **niezmienione** `recording-core` i `audio-capture-win`;
- źródło symulowane: rola B 1370 Hz, −30 dBFS, ±2500 ppm, jitter 200 µs;
- `Placer` z rampą 480 ramek; FFmpeg przypięty w repozytorium;
- metryka sterownika odtworzona 1:1: `measure_stereo`, odniesienie = p90 własnej roli, okna zdarzeń = okno zdarzenia ±1, obce role = maksimum w oknach użytecznych.

Czas: 52 s kompilacji i 33 s przebiegu (pula funkcjonalna). Wartości w tabeli to „dB poniżej odniesienia”.

| Przypadek | Etap | Okna luk (108 z 300) | Poza zdarzeniami | 60 dB / 45 dB |
|---|---|---|---|---|
| sygnał własny, wygładzanie | PCM / FLAC / AAC | 86,9 / 86,9 / **56,2** | 97,1 / 97,1 / 71,3 | AAC: FAIL / pass |
| sygnał własny, twarde cięcia | PCM / FLAC / AAC | 38,9 / 38,9 / 38,8 | 97,1 / 97,1 / 71,3 | FAIL / FAIL |
| sygnał własny −12 dB, wygładzanie | PCM / AAC | 80,8 / 56,9 | 82,0 / 80,1 | AAC: FAIL / pass |
| nakładania, wygładzanie | PCM / AAC | — (okna nakładań 91,4 / 90,3) | 97,1 / 71,3 | pass / pass |
| obcy ton K lub A −50 dB tylko w oknach luk | AAC | 47,1 / 48,4 | 71,3 | FAIL / **pass** |
| obcy ton K lub A −62 dB tylko w oknach luk | AAC | 51,2 / 54,6 | 71,3 | FAIL / **pass** |
| obcy ton K −62 dB wszędzie | AAC | 49,9 | **58,1** (FAIL 60) | FAIL / pass |
| obcy ton K lub A −40 dB tylko w oknach luk | AAC | 38,9 / 39,6 | 71,3 | FAIL / FAIL |

Wnioski (tylko te, które wynikają z danych):

1. **Zgodność metryk:** przed i po kodowaniu liczona jest ta sama funkcja. Bezstratny FLAC daje wynik identyczny z PCM, więc ani dekodowanie, ani analiza nie są źródłem nadmiaru. Pojawia się on dopiero po stratnym AAC 128k. Dotyczy to tej konfiguracji — kodek nie jest przedstawiany jako jedyna możliwa przyczyna w ogóle.
2. **Pochodzenie z własnego sygnału:** w eksperymencie nie istnieje inne źródło. Przy sygnale własnym −12 dB poziom względny jest taki sam (56,9 wobec 56,2 dB).
3. **Powiązanie ze zdarzeniami:** nadmiar występuje w oknach luk; poza zdarzeniami 71,3 dB (`aud-g5`: ≥ 71 dB we wszystkich przebiegach `P-*`).
4. **Cisza luki i brak ukrywania utraty:** test `a_gap_of_any_size_…` dowodzi, że zmieniają się wyłącznie ramki rampy przed i po luce, cisza luki jest ta sama, a liczniki identyczne jak bez wygładzania. Każde zdarzenie jest zapisane w dzienniku (`place-events-exercised`, `place-smoothed` w `aud-g5`).
5. **Wykrywanie obcych sygnałów w pobliżu nieciągłości — ograniczone:** w oknach luk kryterium 45 dB **nie wykrywa** obcego tonu 50–62 dB poniżej odniesienia. Kryterium `-kind` **nie odróżnia** tam przesłuchu od rozprysku, więc **nie jest dowodem bezpieczeństwa** (D-229). Obcy sygnał ciągły wykrywa kontrola 60 dB poza zdarzeniami (−62 dB → 58,1 dB, FAIL).
   - Izolację źródeł przy nieciągłościach dowodzą: konstrukcja (wygładzanie działa wyłącznie na buforze własnego `Placer` ścieżki, bez współdzielonego stanu), test na poziomie próbek ≤ −60 dB, `track0-*-absent` w `P-*` (rola ścieżki 1 ≥ 73 dB poniżej odniesienia ścieżki 0 we wszystkich użytecznych oknach, także podczas zdarzeń ścieżki 1) oraz `place-crosstalk-outside-events`.
   - Wskaźnik „wystawania tonu ponad sąsiednie pasma” rozdziela przypadki (rozprysk po AAC ≤ 17,4 dB, obcy ton −62 dB ≥ 38,3 dB), ale jest **niezweryfikowany i nieprzyjęty** — kandydat na przyszłość (L-242).

**Decyzja (D-229):** ograniczone odstępstwo. 45 dB to wyłącznie kryterium jakości artefaktów własnego sygnału w oknach udokumentowanych luk dla AAC 128 kb/s. Próg izolacji źródeł pozostaje 60 dB. Zachowane bez zmian:
- historyczny FAIL `P-sim-place-smooth--2500`;
- próg 60 dB pierwszej formy;
- osobne scenariusze `-kind`;
- wynik `aud-g5` 56 PASS / 1 FAIL.

L-242 otwarte. Przepływności, formatu i polityki kodowania nie zmieniano; luk nie wypełniano.

### 15.3 L-240 — potwierdzenie zakresu akceptacji (D-228)

Wszystko poniżej wynika z istniejących dowodów:
- **Długość osi czasu:** `track1-length` PASS w każdym przebiegu `P-*`; testy luk i nakładań porównują długości.
- **Rozliczenie próbek:** `counters.accounted()` i liczniki identyczne z wygładzaniem i bez; `audio-accounted` PASS.
- **Niezależność kanałów:** prostokąt w przeciwfazie pozostaje w przeciwfazie.
- **Niezależność źródeł:** jeden `Placer` na ścieżkę; `track0-*-absent` PASS.
- **Brak zapisu niezatwierdzonych próbek po utracie:** testy utraty z oczekującymi pakietami, przed początkiem osi czasu i przy opróżnianiu; mutacje S5, S9, S10 wykryte.
- **Sygnał bez zdarzeń bit w bit:** także z korekcją dryfu (test bezwarunkowy).
- **Koszt:** +0,004 punktu procentowego rdzenia, 0 opóźnienia, pamięć ograniczona.

Dalszych optymalizacji nie wykonano.

### 15.4 ADR 0063 i L-234 (D-230)

Kierunek przyjęty; decyzje 1–7 pozostają proponowane. W ADR dopisano:
- odpytywanie okresowe nie gwarantuje pełnej izolacji dynamicznego drzewa w żadnym zakresie;
- próbki potwierdzone późniejszą kontrolą przy samym odpytywaniu są dopuszczone w granicach modelu z jawnym ryzykiem R1, a nie jako dowód braku obcego dźwięku.

L-234 otwarte; implementacji nagrywania dowolnych procesów nie rozpoczęto.

### 15.5 L-241, skrypty bramek i zakres kontroli publikacji (D-231)

- **`resource-guard.ps1`:** jedna zmienna `MF_GUARD_TIMEOUT_S` dla procesu potomnego, przywracana po starcie. Kontrola zasobów, limit czasu, zabijanie po przekroczeniu i kody wyjścia bez zmian.
- **`test-resource-guard.ps1`:** przypadek G9 oraz zachowanie i przywrócenie zmiennej.
- **`test-gates.ps1`:** każdy wiersz przechodzi przez `Add-MfGateRow`, które dodaje wyłącznie pole `seconds` (GT-8). Liczenie `$bad`, kod wyjścia, przypadki i kolejność bez zmian. Historia jest zapisywana tylko przez przebieg, który doszedł do raportu, więc przebieg niepełny nie zostaje rekordem.
  - Obserwacja (L-241): lista najdroższych przypadków na końcu nie jest objęta `try`. Jej błąd przerwałby przebieg przed zapisem wyniku — bezpieczne dla wyniku, bez zmiany w tym zadaniu.
- **Dowody publikacji:** `check-publication.ps1`, `mf-evidence.ps1` i `quality.ps1` bez zmian.
- **`test-publication`:** wymagany na podstawie rzeczywistych zależności. Łańcuch `check-publication.ps1` → `quality.ps1` → `resource-guard.ps1 -Action Check` zawiera zmieniony plik, choć zmieniona ścieżka to `-Action Run`; uruchamiany przed publikacją.
- **Dowód `test-gates` 125/125:** nie jest przypisywalny do kandydata (brak wiązania z hashem drzewa, `-CommitDelta 0`, zmiany dokumentacji). Jeden nowy pełny przebieg `-CommitDelta 1` w limicie 1800 s.
- **Czas:** szacunek 1178 s, rzeczywiście 1516 s, P0 ≈ 43 %. P0 nie optymalizowano.

### 15.6 Ważność `aud-g5`

Po akceptacji zmieniono wyłącznie dokumentację, a manifest `aud-g5` (źródła, konfiguracja, binaria, skrypt) przechodzi weryfikację. `aud-g5` pozostaje ważne; bez `aud-g6`.

### 15.7 Warunki środowiskowe przed bramkami końcowymi (2026-12-11, 08:38)

- RAM: 18,1 GiB wolne z 31,4 GiB; commit 15,4 z 55,4 GiB.
- CPU: obciążenie 5 %.
- Dysk D: 163,0 GiB wolne.
- Brak procesów `mf-*`; zasilanie sieciowe (bateria 100 %).
- Aplikacji użytkownika nie zamykano.

Każde polecenie przechodzi kontrolę RES-01 (`resource-guard.ps1`, log w `perf-results/task031/guard/`).

### 15.8 Bramki końcowe i publikacja

Kolejność: dokumentacja zakończona → `check-docs -Mode All` → `test-publication` → pełne `test-gates -CommitDelta 1` (raz, ≤ 1800 s) → pełny Strict `-CommitDelta 1` → Authorize (D-109) → PreCommit → commit 29 → PrePush → push. Bramek nie powtarzano do skutku.

Wyniki, pełny hash drzewa, migawka końcowa `chk-task031-pub-20261211` i SHA commita są zapisane w lokalnych dowodach (`perf-results/task031/`, `perf-results/publication/`) i w raporcie końcowym dla koordynatora. Ten dokument nie może zawierać hasha drzewa ani SHA commita, w którym się znajduje.

**Budżet akceptacji:**
- najpierw pozostała pula końcowa (753 s) i pula funkcjonalna (eksperyment 85 s);
- dodatkowe ≤ 3000 s puli końcowej w osobnym rejestrze `perf-results/task031/budget-accept`, wyłącznie na bramki i publikację; limit pojedynczego `test-gates` 1800 s.

Wyniki bramek dostępne przed końcowym Strict:
- `check-docs -Mode All -CommitDelta 1`: PASS.
- `test-publication`: 82 przypadki, 0 niezgodnych z oczekiwaniem (239 s).
- Pełne `test-gates -CommitDelta 1`: **125 przypadków, 0 niezgodnych z oczekiwaniem**, kod 0, D11 potwierdza `-CommitDelta 1` dla P0 i D1.
  - Czas: 1003 s przy szacunku 1516 s (−34 %). P0 474,6 s; N2 19,1 s zamiast 119,5 s, bo zależy od stanu pamięci podręcznej kompilacji.
  - Dwa pełne przebiegi różnią się o ±30 %, więc L-241 pozostaje otwarte.
