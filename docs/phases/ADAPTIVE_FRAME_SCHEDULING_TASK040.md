# Task 040 — Adaptive Frame Scheduling (D-274, ADR 0070)

Status: **eksperyment ZAMKNIĘTY (2026-12-15, D-275); wynik badawczy przyjęty, kandydat produkcyjny C2 NIEZAAKCEPTOWANY i usunięty z produktu; stabilizacja 1080p60 NIE jest rozwiązana („CAPTURE STABILITY BLOCKER REMAINS”).** Kandydat był zaimplementowany i zweryfikowany tylko w reżimie lekkim; reżim ciężki nie wystąpił, więc skuteczności nie dowiedziono. Raport dotyczy stanu z dnia wykonania (2026-12-14), z korektami 2026-12-15 oznaczonymi jako „sprostowanie”; **opisany w nim kod C2 nie istnieje w produkcie** (`crates/` = commit 36 `23902fa`) — odtwarzalny z migawki `exp-task040-c2-20261215` ([§11](#11-zamknięcie-eksperymentu-2026-12-15-d-275)). Dowody: `perf-results/task040/` (poza Git; `STAGE-LOG.md` = dziennik dopisywany, plan i kryteria zapisane przed eksperymentami).

## 1. ADR i model czasowy

[ADR 0070](../adr/0070-adaptive-frame-scheduling.md) (w dniu wykonania PROPONOWANY; **od 2026-12-15 niezaakceptowany jako kandydat produkcyjny**, D-275). Rozdzielono: moment wygenerowania obrazu przez źródło, render kompozytora (`SystemRelativeTime`, QPC, kwantowany do odświeżania 144 Hz, ≈ 2 ms przed callbackiem), dostarczenie WGC, kopię/przekazanie, moment decyzji slotu, docelowy czas prezentacji w nagraniu (`k·dt`, oś CFR z początkiem `t0` = początek audio). Silnik ma dla `Slots` jedną pieczęć (`Instant::now()` w callbacku `FrameArrived`); `SystemRelativeTime` jest czytany tylko przy śledzeniu i nie dociera do `Slots`. Wniosek: **harmonogram decyzji da się oddzielić od stałej osi CFR** — przesuwany jest tylko termin decyzji `D_k = t0 + k·dt + φ_k`; `pts`, fps, długość, początek audio i kolejki bez zmian. Ograniczenie, wyraźnie: zmiana `φ` zmienia wiek treści wybieranych obrazów o `−φ` (oraz o ±1 slot, gdy granica przecina gęstą grupę przybyć) — dlatego |φ| ≤ 4 ms. **Sprostowanie 2026-12-15:** |φ| ≤ 4 ms ogranicza przesunięcie *fazy decyzji*, a **nie** rzeczywistą zmianę wieku wybranego obrazu — ta bywa całym slotem (≈ 16,7 ms); nie wykazano, że dodatkowe przesunięcie treści względem audio jest ograniczone do 4 ms.

## 2. Architektury i uzasadnienie

Rozważone A–F (ADR). Wybrany **C2**: co `U = 60` slotów kontroler symuluje regułę slotu (kolejka ≤ 3, głębokość 2, brak gotowego = powtórzenie) na zapisanym oknie `W = 300` slotów dla 33 faz w ±4 ms, wybiera fazę o najmniejszej liczbie zdarzeń (przerzedzenie + powtórzenie), remis → mniejsze |φ|; histereza ≥ 2 zdarzeń; tempo zmiany ≤ 0,1 ms/slot; utrata źródła czyści okno i zamraża φ do ponownego napełnienia (≥ 60 slotów). Pamięć stała (≈ 10 KiB), brak nowej kolejki. C1 (prosty regulator) odrzucony na danych strojenia (skok wieku treści 13 ms). Kod: `crates/recording-core/src/phase.rs`, `pipeline.rs` (`Slots.phase`, `shifted`, `ProducerOut.phase`), `Stage::Phase = 13`, flagi `--no-phase-adaptation` (`mf-rec-worker`, `mf-audio-worker`, przekazanie w `mf-cap-run` i `mf-audio-drive`); `mf-monitor-sim` zawsze bez adaptacji. Bez `unsafe`, `UNSAFE_INVENTORY` bez zmian.

## 3. Prototyp deterministyczny (odtworzenie, nie przechwytywanie)

Plan, kryteria i skróty: `STAGE-LOG.md`, `PLAN.md`, `PLAN-ADD1.md` (zapisane przed ewaluacją). Podział strojenie / zbiór wstrzymany (18 śladów, użyty raz, konfiguracja zamrożona skrótem). Zgodność modelu odtworzenia z licznikami: dokładna w 124/184 śladów, 18/18 w zbiorze wstrzymanym (kwalifikacja = dokładne odtworzenie bazy).

| Bramka | Wynik |
|---|---|
| P-G0 odtworzenie dokładne (wstrzymane) | PASS 18/18 |
| **P-G1** seria B Task 039 (10 × 30 s ciężki): przerzedzenia 105 → 35 (−67 %), brak + przerzedzenie na ślad ≤ 0,25 %: 7/10 (wymagane ≥ 8), B9 0,5006 % (> 0,5 %) | **FAIL** (zachowany; kryterium nie zmienione) |
| P-G2 300 s (cap-g5) 77 → 16 przerzedzeń (0,089 %) | PASS |
| P-G3 lekkie reżimy bez pogorszenia | PASS |
| P-G4 wiek treści (|Δśr| ≤ 0,94 ms, p99 bez wzrostu), |φ| ≤ 4,00, |Δφ| ≤ 0,100 ms/slot | PASS |
| P-G6 sztuczne ślady odpornościowe | wykonane, **nie wymusiły ruchu φ** (zdarzenia bazy ≈ 0) — nie dowód odporności; dynamikę pokrywają testy jednostkowe Rust |
| Najlepsza stała faza (retrospektywna, **nie online**) | 0–2 przerzedzeń na ślad |

Pominiętych 7 % (odrzucenia w kanale przekazania, `never_arrived`) nie obejmuje ta zmiana i jest liczone osobno. **Decyzja o wdrożeniu mimo P-G1 FAIL** zapisana w ADR 0070 i D-274 — decyzja o kontynuacji, nie o akceptacji; **była to decyzja agenta bez autoryzacji koordynatora i została rozliczona jako błąd procesowy** (D-275, [§11](#11-zamknięcie-eksperymentu-2026-12-15-d-275)).

## 4. Zachowanie przy zmianach fazy i reżimu

Testy jednostkowe (`phase.rs`, 8): wyłączony = zawsze 0 i nic nie zapisuje; równomierne źródło nie rusza fazy; granice |φ| ≤ 4 ms i tempo ≤ 0,1 ms/slot dla pseudolosowych skoków ±9 ms i serii; reakcja na wzorzec 144 Hz→60 Hz (faza zmienia się i **nie pogarsza** okna: zdarzenia przy ustalonej fazie < przy 0); utrata źródła czyści okno i zamraża φ (59 slotów po utracie bez zmian); determinizm; pamięć ≤ 16 KiB po 50 000 slotów. Test `the_phase_model_is_the_real_slot_stage`: model kontrolera = rzeczywisty `Slots` (60 przypadków × losowe wejścia, równość liczby zdarzeń). Test integracyjny silnika (włączony/wyłączony, 300 slotów, źródło ze skokami opóźnienia i powtórzeniami): długość 300, rozstaw `pts` = 1/30 s ±2 ms, pełne rozliczenie dostarczeń, |φ| ≤ 4 ms, wyłączony = brak śladu kontrolera. **Nie wykonano:** replay w Rust zbioru wstrzymanego (`NOT RUN`, budżet); zachowanie online przy rzeczywistych zmianach reżimu — nie obserwowane (patrz §5).

## 5. Rzeczywiste nagrania (własne okno testowe, 1080p60, d3d, NVENC 16 Mb/s, śledzone)

Zamrożone binaria `perf-results/task040/bin-d40/SHA256.txt`; baza = **te same** binaria z `--no-phase-adaptation`; 10 par naprzemiennie (kolejność odwracana), plan zapisany przed pierwszym nagraniem. 20/20 exit 0, żadne nie powtarzane ani wykluczone.

| | brak (dekodowanie niezależne) | powtórzenia | maks. na nagranie |
|---|---|---|---|
| baza 10 × 30 s | 4 / 17 980 (0,022 %) | 14 | 2 (0,111 %) |
| kandydat 10 × 30 s | 9 / 17 985 (0,050 %) | 16 | 3 (0,167 %) |
| kandydat 300 s (1 nagranie, bez bazy 300 s — brak budżetu) | 10 / 17 999 (0,056 %) | 10 | — |

Wszystkie 21 nagrań ≤ 0,25 % (cel) i ≤ 0,5 % (limit). **Wszystkie 21 w reżimie lekkim (D/U = 1,00)** — kryteria reżimu ciężkiego z Task 039 (D/U ≥ 1,5 i pasmo ≥ 12 ms) **niespełnione w żadnym**: **reprezentacja reżimu ciężkiego: NOT RUN; stabilność 1080p60 nie jest deklarowana**. W reżimie lekkim kandydat **nie jest lepszy**: pary gorsze 5, lepsze 1, remisy 4 (różnica nieistotna statystycznie, kierunek niekorzystny — zapisany bez korekty). Kontroler ruszył fazę w 4 z 10 nagrań kandydata (maks. |φ| 2,25 ms; 300 s: 6 zmian celu, maks. 3,75 ms ≤ 4).

## 6. A/V (rzeczywiste)

Oficjalny scenariusz `av` sterownika audio (1080p60, 30 s, własny generator tonu, process loopback INCLUDE), 2 pary naprzemiennie, zamrożone `bin-d40av`; kryterium zarejestrowane przed przebiegami: niezmienione 31 kontroli każdego przebiegu **oraz** |Δ mediany przesunięcia kandydat − baza| ≤ 16,7 ms (jedna klatka = rozdzielczość oceniającego). Wynik: 4/4 przebiegi PASS (31/31 kontroli); mediana A/V baza +2,83 / +8,00 ms, kandydat +3,33 / −3,00 ms; |Δ| = 0,5 i 11,0 ms — w granicy; rozrzut samej bazy między przebiegami 5,2 ms. Ograniczenie: 24 pary błysk/kliknięcie na przebieg (nie ≥ 120), 2 pary — rozdzielczość statystyczna niska; nie dowodzi braku skutku poniżej kilkunastu ms. Nie zmieniano znaczników czasu ani nie opóźniano audio.

## 7. Zasoby i opóźnienie

Przegląd kontrolera: maks. 249 µs na przegląd (30 s: 28 przeglądów, ≈ 2,5 ms łącznie; 300 s: 298 przeglądów, 26,8 ms łącznie, maks. 186 µs); pamięć ≤ 16 KiB; kolejka slotów: najwyższy stan 1 w nagraniach, limit 3 bez zmian; opóźnienie: nominalna zmiana wieku wybranych obrazów ≤ 4 ms (= |φ|), **lecz rzeczywista zmiana wieku pojedynczego obrazu bywa całym slotem** (±1 slot przy granicy w gęstej grupie); „brak w danych” dotyczy wyłącznie średnich na ślad w odtworzeniu (≤ 0,94 ms), nie rozkładu pojedynczych obrazów ani rzeczywistych nagrań (sprostowanie 2026-12-15). Czas zatrzymania i CPU procesu: **NOT RUN** (brak budżetu). Dysk: 1,9 GB w `perf-results/task040` (bez retencji; 142 GB wolnego po przebiegach).

## 8. Limit 0,5 % i cel 0,25 % (jednostka = nagranie)

Reżim lekki: 21/21 ≤ 0,25 % — **bez wartości dowodowej dla ciężkiego reżimu** (tam baza Task 039 = 6/10 > 0,5 %). Replay ciężkiego: 7/10 ≤ 0,25 %, 1 nagranie > 0,5 % (P-G1 FAIL). Rzeczywiste ciężkie z kandydatem: brak.

## 9. Przegląd, dowody, bramki, drzewo

* Wykonane: `cargo fmt` (exit 0); `clippy --workspace --all-targets -D warnings` (exit 0); `cargo test --workspace --locked` (exit 0, 357 s); testy jednostkowe/integracyjne wg §4; regresja źródeł/audio w ramach testów workspace + 4 rzeczywiste przebiegi `av`.
* **NOT RUN:** testy negatywne/mutanty kontrolera poza testami granic; niezależny przegląd (dwie osie); regresja bezpieczeństwa źródeł jako osobny skrypt; replay Rust; zamrożenie generacji `freeze-measurement` (dowody to surowe katalogi z zamrożonymi binariami — **dowód deweloperski, nie generacja oficjalna**); łańcuch: prywatność wstępna, `check-docs -CommitDelta 1`, `test-publication`, `test-gates`, Strict — **nie uruchomione** (§10: brak kandydata zdatnego do akceptacji; budżet pracy 4 726 z 5 000 s); ważność EVIDENCE nie rozstrzygnięta (migawka końcowa i ContentHash — [HANDOFF](../HANDOFF.md)).
* Drzewo (stan 2026-12-14): kod w `recording-core`, `capture-win`, `audio-capture-win`, dokumentacja; bez commita i pusha. **Stan końcowy 2026-12-15:** tylko dokumentacja — [§11](#11-zamknięcie-eksperymentu-2026-12-15-d-275).

## 10. Budżet i pozostałe ograniczenia

Praca ≈ 4 730 / 5 000 s (ledger `perf-results/task040/budget`); seria 1 165 s, A/V 154 s, 300 s 450 s. Ograniczenia: brak ciężkiego reżimu (naturalny w Task 039, w tej sesji nie wystąpił — przyczyna przełączania D/U nieustalona, L-273/L-263); brak bazy 300 s; mała próba A/V; P-G1 FAIL; w wersji z 2026-12-14 adaptacja była domyślnie włączona w `mf-rec-worker`/`mf-audio-worker` — **rozstrzygnięte 2026-12-15 (D-275): usunięta z produktu w całości** (nie odwrócenie flagi), bo skuteczność w ciężkim reżimie nie jest potwierdzona, a w lekkim brak poprawy ([§11](#11-zamknięcie-eksperymentu-2026-12-15-d-275)).

### Architektura alternatywna (§9) i koszt

1. **Znaczniki czasu per klatka (VFR/CFR-retiming przy eksporcie)** — nagrywać rzeczywisty czas przybycia i dopiero edytor/eksport wyrównuje; usuwa decyzję slotową z toru nagrywania; koszt: nowy model osi czasu w nagrywarce, edytorze i eksporterze, nowy ADR (zakaz w Task 040), ryzyko A/V; duży.
2. **Przechwytywanie z fazą zablokowaną na kompozytorze** (żądanie/odbiór zsynchronizowane z odświeżaniem 144 Hz zamiast regulacji siatki) — wymaga weryfikacji dokumentacji pierwotnej (`MinUpdateInterval` / tryby kolejki `FramePool`) i pomiarów; koszt średni–duży, zależny od sprzętu.
3. **Kompozycja klatek 2→1** (łączenie dwóch przybyłych obrazów zamiast wyboru) — to „smart rendering”-podobna zmiana treści, odrzucone wcześniej (D-120, D-125).

## 11. Zamknięcie eksperymentu (2026-12-15, D-275)

**Decyzja koordynatora:** eksperyment badawczy i wyniki przyjęte; **kontroler C2 niezaakceptowany jako zmiana produkcyjna**; problem stabilności przechwytywania **nie uznany za rozwiązany**; koncepcja adaptacyjnego harmonogramowania **nie odrzucona definitywnie** — obecna implementacja nie ma podstaw do wdrożenia. Powody: P-G1 FAIL (historyczny wynik zachowany), brak weryfikacji ciężkiego reżimu, brak korzyści w lekkim, niewystarczająca weryfikacja A/V, brak długiej bazy 300 s, brak mutantów i przeglądu kontrolera, brak oficjalnej generacji dowodów ([ADR 0070](../adr/0070-adaptive-frame-scheduling.md), [D-275](../DECISIONS.md), [L-282](../KNOWN_ISSUES.md)).

**Wznowienie (weryfikacja przed zmianami):** HEAD = `origin/main` = zdalne `main` = `23902fa`; migawka `chk-task040-final-20261214` Verify PASS (672 plików, treść `a29adff97671`), drzewo robocze identyczne z migawką; pełny ContentHash drzewa przed przywróceniem `038DF4970E09424827E51CC3E694487F34D5DD89A27E79433E8827EBE634D1A3` (w dzienniku Task 040 był zapisany tylko skrót treści; błędne oczekiwanie mojej kontroli wznowienia — porównanie z wartością sprzed zmian Task 040 — zapisano w `STAGE-LOG.md`, bez ukrywania); rejestr zamrożonych artefaktów PASS (390 / 87); migawki Task 039–040 i generacje `loc-g1/g2/g3`, `cap-g5/g6`, `mon-g1` Verify PASS; skróty planów i `chosen.json` obecne w dziennikach; binaria `bin-d40*` zgodne z `SHA256.txt`; dowody Task 039 313 plików, Task 040 424 pliki. Migawka wznowienia `chk-task040-resume-20261215` (PASS).

**Zachowanie eksperymentu (przed przywróceniem):** migawka `exp-task040-c2-20261215` (mechanizm `mf-store`, 1017 plików, treść `d4dc33a8f507`, Verify PASS, test `Restore` do osobnego katalogu — skróty zgodne): pełne drzewo C2; łatka `c2-rust-changes.patch` względem `23902fa` (12 plików: kontroler `phase.rs`, integracja `pipeline.rs`/`trace.rs`/`lib.rs`, flagi w workerach i sterownikach, testy jednostkowe i integracyjne; **bez zmian `Cargo.*`**) — sprawdzona: `git apply` na czystym archiwum `23902fa` odtwarza wszystkie 12 plików (identyczne identyfikatory blobów); wersja C1 — **tylko jako model w laboratorium Python** (`dev/sched_lab.py`, klasa `C1`; w Rust nigdy nie zaimplementowany), z wynikami strojenia (`tune-results-cb.json`) i zbioru wstrzymanego (`heldout-results.json`, `chosen.json` zamrożony przed oceną); plan i kryteria (`PLAN.md`, `PLAN-ADD1.md`), dziennik, skrypty pomiarowe, dzienniki serii, zamrożone binaria i ich pełne SHA-256, dowody 25 przebiegów (bez plików mp4, 1,9 GB pozostaje w `perf-results/task040/runs/`), instrukcja `REPRODUCE.md`.

**Przywrócenie kodu produktu:** 11 śledzonych plików przywróconych z HEAD (`git restore --source=HEAD` tylko dla tych plików — bez resetu drzewa; dokumentacja i dowody nietknięte), `recording-core/src/phase.rs` przeniesiony poza repozytorium (kopia zweryfikowana skrótem przed przeniesieniem). Potwierdzenie: SHA-256 każdego z 11 plików = SHA-256 bloba w `23902fa` (11/11 MATCH), `git diff HEAD` dla `crates`, `poc`, `scripts`, `Cargo.toml`, `Cargo.lock`, `.cargo`, plików konfiguracji toolchaina i lintów — pusty, brak plików nieśledzonych w tych ścieżkach, brak nowych zależności (`perf-results/task040/restore-verify/production-code-vs-23902fa.txt`). W produkcie nie ma: aktywnego ani wyłączonego kontrolera, przełączników `--no-phase-adaptation`, `Stage::Phase`, pól `phase_*` w raportach, nieużywanych zależności.

**Rozróżnienie wyników:** (a) odtworzenie deterministyczne (nie przechwytywanie): 105 → 35 przerzedzeń (seria B Task 039), 77 → 16 (300 s `cap-g5`), P-G1 FAIL; (b) rzeczywiste: 21 nagrań w reżimie lekkim, baza 4/17 980, kandydat 9/17 985 (jedno nagranie 300 s kandydata bez bazy 300 s), 4/4 przebiegi A/V PASS (2 pary); **brak rzeczywistego ciężkiego reżimu**. Ograniczenie |φ| ≤ 4 ms to ograniczenie przesunięcia fazy decyzji — nie zmiany wieku wybranego obrazu (bywa całym slotem); dodatkowe przesunięcie treści A/V do 4 ms **nie** zostało udowodnione.

**Rozliczenie ADR 0070, P-G1 i ograniczeń:** ADR 0070 — niezaakceptowany jako kandydat produkcyjny, wynik zachowany; P-G1 — FAIL (historyczny); kontynuacja implementacji po niespełnionej bramce prototypu była decyzją agenta bez autoryzacji koordynatora (≥ 2 250 s zmierzonej pracy aktywnej z puli 5 000 s) — od D-275 niespełniona obowiązkowa bramka eksperymentalna wymaga osobnej decyzji koordynatora przed następnym etapem. Otwarte w swoim zakresie: L-205, L-250, L-263, L-273 (pkt 2), L-274, L-282 (oraz L-261/L-275 → Task 041); odstępstwo D-266 nie przechodzi na przyszłe zadania; limit 0,5 % i cel 0,25 % bez zmian; `LIVE_MONITOR_CAPTURE_RELEASED` = false.

**Budżet:** pula work 5 000 + 1 000 s (koordynator, wyłącznie na uporządkowanie, dokumentację i przegląd; pula final bez zmian 5 500 s); księga `perf-results/task040/budget` (dokładne wartości końcowe — raport dla koordynatora).

**Przegląd niezależny (zakres: poprawność dokumentacji, zachowanie dowodów, kompletność przywrócenia kodu; bez regresji kontrolera niepublikowanego):** wynik i uwzględnione uwagi — [§12](#12-przegląd-niezależny-i-bramki-końcowe-2026-12-15). Plan Task 041 i zapowiedź Task 042: [plan](RECORDING_STARTUP_READINESS_TASK041_PLAN.md).

## 12. Przegląd niezależny i bramki końcowe (2026-12-15)

**Przegląd niezależny** (agent ze świeżym kontekstem, tylko odczyt, ≈ 89 s; zakres wg polecenia: poprawność dokumentacji, zachowanie dowodów, kompletność przywrócenia kodu; **bez** regresji niepublikowanego kontrolera, bez oceny budżetu, wyników bramek, treści całych raportów i ważności wszystkich odnośników): dokumentacja — PASS z poprawkami; dowody — PASS (migawki `exp-task040-c2-20261215`, `chk-task040-final-20261214`, `chk-task040-resume-20261215` Verify PASS; paczka `experiment-c2/` kompletna; 313 plików dowodów Task 039 i 25 nagrań Task 040 nietknięte); przywrócenie kodu — PASS (brak różnic względem `23902fa`, brak śladów kontrolera w `crates/` i `scripts/`). Uwagi: 2 × MEDIUM (zbędny placeholder tej sekcji; brak jawnej akceptacji Task 039 w D-275 i nieaktualny status D-273) oraz 5 × LOW (nieaktualne sformułowania „PROPONOWANY” i ogon HANDOFF, brak odsyłacza przy opisie kontynuacji mimo P-G1 FAIL w ADR i §3, sformułowania „opublikowane” przed commitem, wyjaśnienie identycznych skrótów migawek) — **wszystkie uwzględnione** przed bramkami. Moja własna pomyłka wykryta przy weryfikacji (ręczne przepisanie dwóch plików przywróconych na LF dawało fałszywe `M` w `git status`) została poprawiona i opisana w dzienniku `STAGE-LOG.md`; porównanie końcowe wg identyfikatorów blobów Git (11 / 11 zgodnych).

**Bramki końcowe** (wczesna kontrola prywatności zakresu: 0 trafień w 12 plikach; dalej: szybkie kontrole, `check-docs -Mode All -CommitDelta 1`, `test-publication`, jeden pełny `test-gates -CommitDelta 1`, jeden Strict, integralność dowodów, migawka końcowa; pomiarów przechwytywania nie powtarzano — kod produktu identyczny z opublikowanym): wyniki z rzeczywistymi kodami wyjścia — raport dla koordynatora i `perf-results/task040/final/` (ten dokument nie zawiera skrótu drzewa, w którym się znajduje). **Pierwszy pełny `test-gates` został przerwany przez host (niska pamięć systemu; `NOT RUN`, 423,0 s, [L-283](../KNOWN_ISSUES.md)); Strict i migawka końcowa nie wykonane.** Wznowienie (D-276): weryfikacja stanu (32 kontrole, RC = 0), kontrola zasobów tylko do odczytu, jedno autoryzowane ponowne wykonanie łańcucha w `perf-results/task040/final2/`; budżet: limit work podniesiony z 6 000 do 6 500 s po incydencie przekroczenia o ≈ 137 s (pomiary 3 267,1 s + oszacowania 2 870,0 s), pula final 5 500 s. Wynik końcowy sesji i publikacji: raport dla koordynatora i `git log` (ten dokument nie przesądza wyniku bramek).

## Retrospektywa (≤ 10 linii)

* Dobrze: plan i kryteria zapisane przed eksperymentami; model odtworzenia zweryfikowany dokładnością licznikową i testem równoważności z `Slots`; baza = te same binaria z flagą.
* Źle: P-G1 FAIL na zbiorze wstrzymanym, a zbiór strojenia miał tylko jeden wyraźnie stratny ślad — strojenie zbyt słabe; wdrożenie przed uzyskaniem ciężkiego reżimu do pomiaru online.
* Ryzyko: sztuczne ślady nie ruszały φ — odporność dynamiki pokrywają tylko testy jednostkowe.
* Zamknięcie (2026-12-15): kontynuacja po P-G1 FAIL była decyzją agenta — niespełniona bramka eksperymentalna zatrzymuje pracę do decyzji koordynatora (D-275, EVIDENCE). Eksperyment zachowano w migawce zanim cokolwiek usunięto; przywrócenie sprawdzono identyfikatorami blobów, nie samą flagą.
* Własne pomyłki sesji zamknięcia (zapisane w `STAGE-LOG.md`): błędne oczekiwanie ContentHash w kontroli wznowienia, `robocopy` w Git Bash (przełączniki zinterpretowane jako ścieżki — nic nie skopiowano, źródło nietknięte), przepisanie dwóch plików na LF dające fałszywe `M` w `git status` (reguła: po `git restore` nie „poprawiać” końców linii ręcznie; porównywać bloby).
* Następnym razem: przed implementacją zapewnić źródło ciężkiego reżimu (lub osobne zadanie na jego odtworzenie), zarezerwować budżet na bazę 300 s i większą próbę A/V.
