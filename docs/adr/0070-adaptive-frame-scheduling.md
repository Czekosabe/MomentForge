# ADR 0070 — Adaptacyjne harmonogramowanie klatek: model czasowy i ograniczona adaptacja fazy decyzji slotu przy stałej osi prezentacji CFR (D-274)

Status: **NIEZAAKCEPTOWANY JAKO KANDYDAT PRODUKCYJNY — wynik badawczy zachowany** (proponowany przez agenta w Task 040, 2026-12-14; decyzja koordynatora 2026-12-15, [D-275](../DECISIONS.md): eksperyment przyjęty, kandydat C2 odrzucony jako zmiana produkcyjna). **To nie jest definitywne odrzucenie koncepcji adaptacyjnego harmonogramowania** — obecna implementacja C2 nie ma wystarczających podstaw do wdrożenia (patrz „Rozliczenie i decyzja koordynatora”). Kod C2 **nie jest** w produkcie: `crates/` odpowiada commitowi `23902fa` (zweryfikowane skrótami), eksperyment jest odtwarzalny z migawki `exp-task040-c2-20261215` (`perf-results/task040/experiment-c2/REPRODUCE.md`). Zakres kandydata: wyłącznie etap slotu w `recording-core::pipeline` (źródła na żywo); nie zmieniał modelu CFR, osi audio ani kolejek. Dowody: `perf-results/task040/` (poza Git: `PLAN.md`, `PLAN-ADD1.md`, `STAGE-LOG.md`, `dev/`, `experiment-c2/`).

## Kontekst

Task 039 (D-273) ustalił, że 93 % strat obrazów w ciężkim reżimie dostarczania WGC to przerzedzenie w etapie slotu (więcej niż dwa gotowe obrazy na slot), a 7 % — odrzucenia w kanale przekazania. Strata silnie zależy od **fazy siatki slotów** względem rozkładu przybycia obrazów (najlepsza stała faza: 105 → 8 pominiętych obrazów na 10 śladach), lecz faza wyznaczana z ≈ 8 obrazów na starcie jest zawodna. Głębszy bufor (D-265) usuwa straty kosztem trwałego +1 slotu opóźnienia treści i został odrzucony. Polecenie Task 040 (§3): oddzielić **adaptacyjną decyzję** od **stałej osi prezentacji** i sprawdzić, czy faza lub termin zamknięcia slotu da się adaptować bez zmiany częstotliwości wyjściowej, długości nagrania i wspólnej osi A/V.

## Model czasowy (co rzeczywiście istnieje; poziom dowodu wg AGENTS.md §6a pkt 5)

| Znacznik | Co oznacza | Czy istnieje w silniku | Propagowany do `Slots` | Dowód |
|---|---|---|---|---|
| (1) czas wygenerowania obrazu | chwila namalowania przez źródło | tylko w naszych oknach testowych (`fixture.csv`, linie `P`) | **nie** (wyłącznie ocena po fakcie) | poziom 4 (ślady) |
| (2) czas wyrenderowania przez kompozytor | `Direct3D11CaptureFrame.SystemRelativeTime` — „QPC time at which the compositor rendered the frame”, `TimeSpan` 100 ns | odczytywany w `wgc.rs` **wyłącznie przy włączonym śladzie** | **nie** | poziom 2 (kod) + dokumentacja pierwotna (Microsoft Learn, strona i klasa, odczyt w całości 2026-12-14; strona nie podaje epoki ani relacji do prezentacji, odsyła do QPC) |
| (3) czas dostarczenia przez WGC | `Instant::now()` w wywołaniu `FrameArrived` (Instant = QPC w Windows) | tak — **jedyny znacznik używany** (`FeedEvent::Picture.at`) | **tak** | poziom 2 + 4 |
| (4) czas skopiowania i przekazania | koniec kopii GPU→CPU, `offer` do `Slots` | tylko w śladzie (`Offered`) | `Slots::offer` mierzy chwilę wywołania | poziom 4 |
| (5) moment zamknięcia decyzji dla slotu | termin `D_k` (+ spóźnienie wybudzenia wątku) | `deadline = t0 + frame_start_ns(k)` | tak | poziom 2 |
| (6) docelowy czas prezentacji klatki | pts klatki k = `k · dt` na osi o początku `t0` | tak (CFR, `Fps::frame_start_ns`) | niezależny od `Slots` | poziom 2 + 4 (odchylenie pts ≤ 0,001 ms w plikach) |
| (7) wspólna oś audio/wideo | początek `t0` publikowany jako `origin` (`OnceLock`) dla ścieżek audio | tak | niezależna | poziom 2 |

QPC (Microsoft Learn, odczyt 2026-12-14): monotoniczny, od uruchomienia systemu, częstotliwość stała od startu, niezależny od czasu systemowego; wartości z różnych wątków/procesów spójne (±1 tick). `Instant` i `SystemRelativeTime` leżą więc na jednej osi i można je porównywać (dowód 4: w śladach `capture_timestamp_to_callback` mediana −2,28 ms, p95 +0,54 ms — znacznik kompozytora jest kwantowany do odświeżania 144 Hz i **poprzedza o ≈ 2 ms** wywołanie zwrotne). Ocena: znacznik (2) jest ostrzejszy co do chwili kompozycji, ale **nie dał lepszej siatki** (Task 040, zbiór TUNE: 264 zdarzeń wobec 258 dla znacznika (3) przy tych samych parametrach, wariant niewykonalny wobec ograniczenia wieku treści — kryterium planu „≥ 30 % mniej” niespełnione), więc **nie jest propagowany** (bez zmiany interfejsu `FeedEvent`).

## Rozważone architektury

| Wariant | Opis | Ocena |
|---|---|---|
| A. Obecny | siatka slotów ustalona raz na starcie (faza z ≈ 8 obrazów), `D_k = t0 + k·dt` | punkt odniesienia; 93 % strat ciężkiego reżimu |
| B. Głębszy bufor | `keep_ready` 3 / `max_pending` 4 | **odrzucony** (D-265): trwałe +1 slot opóźnienia treści, wymaga kompensacji A/V, kolejka większa |
| C. **Adaptacja terminu decyzji `D_k = t0 + k·dt + φ_k`** przy stałym pts `k·dt` | `φ` w ograniczonym przedziale, ograniczona szybkość zmian, wyłącznie z przeszłości | **wybrany do implementacji kandydata** — nie rusza częstotliwości, długości, pts, początku audio, kolejek |
| D. Stała faza z początku nagrania | dłuższe okno startowe (N = 300…600 obrazów) | odrzucone w Task 039: ≈ 1–10 s opóźnienia startu, niewystarczające dla 300 s |
| E. Znacznik kompozytora zamiast chwili wywołania | `SystemRelativeTime` jako `at` | odrzucone na danych (wyżej) |
| F. Indywidualne pts klatek (VFR) | pts = chwila powstania obrazu | **nie autoryzowane** (osobny ADR; zmienia model CFR, odtwarzacz, edycję, eksport) — **nie proponowane** |

## Decyzja (wariant C, ograniczony)

1. **Oddzielenie decyzji od prezentacji.** Obraz wybrany dla slotu `k` zawsze dostaje pts `k · dt`. Zmienia się wyłącznie **chwila**, w której etap slotu zamyka slot `k` i **które obrazy są dla niego „gotowe”** (`stamp < D_k`). Frakcja wyjściowa, długość nagrania (`total_frames`), początek `t0` ścieżek audio i kolejka kodera pozostają bez zmian.
2. **Kontroler** `phase::PhaseController` (czysty moduł, `forbid(unsafe)`, bez I/O): co `U = 60` slotów symuluje regułę etapu slotu (ta sama co `Slots`: kolejka ≤ `MAX_PENDING` = 3, głębokość 2, brak gotowych = powtórzenie) na **zapisanych** obrazach ostatnich `W = 300` slotów (chwila oferty, znacznik, spóźnienie wybudzenia) dla 33 kandydatów `φ` ∈ [−4, +4] ms (krok 0,25 ms); wybiera kandydata z najmniejszą liczbą zdarzeń (przerzedzenia + powtórzenia), remis: najmniejsze |φ|, potem najbliższy bieżącemu; przesuwa cel tylko gdy zysk ≥ 2 zdarzenia względem bieżącej fazy (histereza). Faza dąży do celu o co najwyżej **0,1 ms na slot**.
3. **Jawne ograniczenia:** |φ| ≤ **4 ms**; |Δφ| ≤ **0,1 ms / slot** (6 ms/s); dodatkowe opóźnienie decyzji = φ ≤ 4 ms (zawsze ≤ 1 slot); głębokość kolejki i `MAX_PENDING` bez zmian; pamięć kontrolera stała (≈ 10 KiB: 300 rekordów slotów + 320 rekordów obrazów po 16 B); koszt jednego przeglądu ≈ 33 × 600 kroków, raz na ≈ 1 s (mierzony); **utrata źródła**: okno jest czyszczone, φ zostaje (zamrożona) i nie jest zmieniana przez co najmniej 60 slotów po powrocie; **zatrzymanie**: kontroler nie zatrzymuje ani nie opóźnia zamknięcia, obrazy oczekujące są liczone jak dotąd (`frames_pending_at_end`); wyłączenie: `SyntheticConfig::phase_adaptation = false` (zachowanie dokładnie obecne).
4. **A/V (jawnie, bez ukrywania; sprostowane 2026-12-15):** **ograniczone jest przesunięcie fazy decyzji `φ` (|φ| ≤ 4 ms), a nie zmiana wieku wybranego obrazu.** Zmiana `φ` o `x` przesuwa moment zamknięcia slotu o `x`, co nominalnie zmienia wiek treści obrazów wybieranych przez slot o `−x`, ale **gdy granica slotu przechodzi przez gęste skupisko przybyć, obraz może przejść do sąsiedniego slotu: rzeczywista zmiana wieku wybranego obrazu bywa wtedy całym slotem (±1 slot = ±16,7 ms)**, mimo |φ| ≤ 4 ms. Nie udowodniono, że dodatkowe przesunięcie treści względem audio jest ograniczone do 4 ms i **nie wolno tego twierdzić**. Zmierzono wyłącznie w odtworzeniu (nie rzeczywiste przechwytywanie) wartości **uśrednione na ślad**: zbiór TUNE — kandydat C1 (tropiciel największej luki, bez oceny strat) przesuwał średni wiek o 13 ms i został odrzucony; wybrany C2 przesuwa średni wiek treści o ≤ 1,6 ms na ślad (TUNE) i ≤ 0,94 ms na ślad (HELD-OUT); rozkład zmian wieku pojedynczych obrazów (maksimum) nie był kryterium ani nie został udowodniony. Znaczników pts ani audio **nie zmienia się** i **nie opóźnia się dźwięku**. Rzeczywisty pomiar A/V (`mf-audio-drive av`, baza vs kandydat): 2 pary naprzemiennie, 4/4 PASS, |Δ mediany| 0,5 i 11,0 ms wobec progu 16,7 ms (jedna klatka = rozdzielczość oceniającego), 24 pary błysk/kliknięcie na przebieg — mała próba, nie dowodzi braku skutku poniżej kilkunastu ms.
5. **Kanał przekazania (7 % strat):** poza tą zmianą — osobne rozliczenie (kolejka `HANDOFF_CAPACITY` w `wgc.rs`, `dropped_full`); zmiana slotu nie jest zakładana jako jego naprawa.

## Wyniki prototypu deterministycznego (odtworzenie zarejestrowanych zdarzeń przez regułę `Slots`; NIE przechwytywanie)

Zbiór HELD-OUT użyty raz, konfiguracja zamrożona skrótem przed oceną (`dev/chosen.json`, SHA-256 `affd2b6d…`):
* seria B Task 039 (10 × 30 s, ciężki reżim): przerzedzenia 105 → 35 (−67 %); brak + przerzedzenie na ślad 0,83 0,56 0,22 0,00 0,06 0,89 0,83 1,28 1,33 0,28 % → 0,44 0,17 0,17 0,00 0,06 0,22 0,22 0,44 0,50 0,17 %; **bramka P-G1: FAIL** (7/10 ≤ 0,25 % wobec ≥ 8 wymaganych; B9 = 0,5006 % wobec limitu 0,5 %) — kryterium nie było zmieniane po wyniku;
* 300 s (cap-g5): 77 → 16 przerzedzeń (0,089 %) — P-G2 PASS; lekkie reżimy bez zmian — P-G3 PASS; wiek treści (średni |Δ| ≤ 0,94 ms, p99 nie wyższy niż w bazie), |φ| ≤ 4,00 ms, |Δφ| ≤ 0,100 ms/slot — P-G4 PASS; sztuczne ślady odpornościowe w modelu odtworzenia — nie wymusiły ruchu fazy (P-G6 w modelu: brak szkody, dynamika sprawdzana testami kodu produkcyjnego).
* Retrospektywna najlepsza stała faza (B1, **nie** mechanizm działający online): 0–2 przerzedzeń na ślad.

(Treść historyczna; **rozliczona jako błąd procesowy w sekcji „Rozliczenie i decyzja koordynatora”, D-275**.) Decyzja o kontynuacji mimo niespełnienia P-G1 opiera się na warunkach zatrzymania ze zlecenia (§9: brak istotnej poprawy, nieakceptowalne opóźnienie, pogorszenie A/V, niestabilność, przebudowa silnika), z których żaden nie zachodzi; niespełnione kryterium pozostaje zapisane jako FAIL, a rozstrzygającym dowodem są rzeczywiste nagrania wg limitu 0,5 % i celu 0,25 %.

## Wynik rzeczywistej weryfikacji (Task 040, 2026-12-14)

10 par × 30 s + 300 s, 1080p60, własne okno testowe: wszystkie 21 nagrań w reżimie lekkim (D/U 1,00), baza 4/17 980, kandydat 9/17 985 brakujących obrazów (≤ 0,25 % każde); A/V: 4/4 PASS, |Δ mediany| ≤ 11 ms; przegląd ≤ 249 µs. **Reżim ciężki nie wystąpił → skuteczność niedowiedziona** (status ADR po decyzji koordynatora: patrz „Rozliczenie i decyzja koordynatora”); patrz [raport](../phases/ADAPTIVE_FRAME_SCHEDULING_TASK040.md), L-282.

## Rozliczenie i decyzja koordynatora (2026-12-15, D-275)

**Przyjęte:** eksperyment badawczy i jego udokumentowane wyniki (zachowane w całości, w tym P-G1 FAIL).

**Niezaakceptowane:** kontroler C2 jako zmiana produkcyjna. Powody:
1. P-G1 FAIL (7/10 ≤ 0,25 % wobec ≥ 8 wymaganych; B9 = 0,5006 % wobec limitu 0,5 %) — historyczny wynik pozostaje FAIL, kryterium nie zmieniano;
2. brak rzeczywistej weryfikacji reżimu ciężkiego (D/U ≥ 1,5 i pasmo ≥ 12 ms nie wystąpiły w żadnym z 21 nagrań);
3. brak wykazanej korzyści w reżimie lekkim (baza 4/17 980, kandydat 9/17 985 brakujących obrazów; kierunek niekorzystny, różnica nieistotna);
4. niewystarczająca weryfikacja wpływu na A/V (2 pary, rozdzielczość jedna klatka; rzeczywista zmiana wieku obrazu może wynosić cały slot — pkt 4 decyzji);
5. brak długiego porównawczego przebiegu bazowego (300 s tylko dla kandydata);
6. brak mutantów kontrolera i niezależnego przeglądu jego kodu;
7. brak oficjalnej generacji dowodów (`freeze-measurement`; dowody deweloperskie).

**Nie rozstrzygnięto:** czy koncepcja adaptacyjnego harmonogramowania jest błędna — nie jest odrzucona definitywnie; nie ma natomiast podstaw do wdrożenia obecnej implementacji ani do twierdzenia o stabilizacji 1080p60 (L-205, L-250, L-263, L-273 pkt 2, L-274 i L-282 pozostają otwarte w swoim zakresie).

**Rozliczenie procesowe:** implementacja produkcyjna została podjęta po niespełnieniu bramki P-G1 prototypu na decyzji agenta (zapis „PROCEED-DECISION” w dzienniku i D-274 pkt 2 powoływał się na warunki zatrzymania §9 zlecenia, nie na decyzję koordynatora); koszt po tej decyzji — kod, testy, 21 nagrań, A/V — to co najmniej 2 250 s zmierzonej pracy aktywnej z puli 5 000 s (bez nieewidencjonowanego czasu pisania kodu). Od D-275 obowiązuje: **niespełniona obowiązkowa bramka eksperymentalna (kryterium prototypu zapisane przed pomiarem) zatrzymuje pracę agenta; przejście do następnego etapu (implementacja w drzewie produktu, pomiary rzeczywiste) wymaga osobnej, jawnej decyzji koordynatora.**

**Do rozważenia w przyszłości (Task 042, bez decyzji):** indywidualne znaczniki czasu klatek, źródłowa oś czasu przy zapisie z wyrównaniem CFR przy eksporcie, synchronizacja harmonogramu z kompozytorem — poziom architektury ([raport §10](../phases/ADAPTIVE_FRAME_SCHEDULING_TASK040.md), [plan Task 041 i zapowiedź Task 042](../phases/RECORDING_STARTUP_READINESS_TASK041_PLAN.md)).

## Konsekwencje i ryzyka (z oryginalnego wniosku; kontekst historyczny)

* Zysk ograniczony: kontroler online nie osiąga retrospektywnej fazy optymalnej; część strat (przerzedzenie wywołane krótkimi seriami, 7 % kanału przekazania) pozostanie.
* Dodatkowy kod w ścieżce czasowej (≈ 300 linii, bez `unsafe`); reguła symulacji powielona względem `Slots` — test zgodności modelu z rzeczywistym `Slots` (losowe wejścia) jest obowiązkowy.
* (Historyczne, drzewo eksperymentalne) Zmiana była wyłączalna konfiguracją; zachowanie z `phase_adaptation = false` miało być tożsame z `23902fa` (test w drzewie C2). W produkcie nie ma ani kontrolera, ani przełącznika.
* Nie rozwiązuje L-261/L-275 (rozruch kodera) — osobne zadanie (Task 041).
