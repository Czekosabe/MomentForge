# ADR 0060 — Wygładzanie wyboru slotów, rozliczenie pojedynczych obrazów (ślad) i weryfikacja historycznego manifestu (D-163…D-168)

Status: **PRZYJĘTY w ograniczonym zakresie** — zaakceptowany przez koordynatora 2026-12-10 z udokumentowanymi ograniczeniami (D-187…D-189; publikacja jako commit 26 wstrzymana — L-226, D-190; po uodpornieniu testów, D-191…D-193, ponownie wstrzymana — L-228, D-194; po decyzji D-195 publikowana po zaliczeniu ponownych bramek; wynik `cap-g6` 314 PASS / 1 FAIL z jawnym odstępstwem dla pary GDI 720p60 nr 6; dla źródeł GDI gwarancja od chwili dostarczenia obrazu, źródło → plik raportowane obowiązkowo; 1080p60 zweryfikowane tylko na kontrolowanym źródle D3D) (uzupełnienie rundy 2 na końcu dokumentu) — wpisany przez agenta wykonawczego 2026-12-09 w Task 028; ocena koordynatora i publikacja: dopiero po raporcie końcowym (agent nie wykonuje commita ani pusha).

## Kontekst

Task 027 zostawił otwarte L-205: przy 1080p60 nagranie traciło 0,2–30 % obrazów okna testowego, a przyczyny nie ustalono. Task 028 zaczął od **diagnozy z rozliczeniem pojedynczych obrazów** (seria bazowa ≥ 12 przebiegów przed jakąkolwiek optymalizacją, dwa niezależne źródła: okno GDI i okno DXGI z flip model), dopiero potem naprawiał.

Ustalona przyczyna (dowód: `docs/phases/CAPTURE_PERFORMANCE_1080P60.md`): polityka slotu z Task 027 — „w slocie wygrywa najnowszy obraz”, bez marginesu fazy, gdy częstotliwość źródła równa się częstotliwości wyjścia. Jitter ścieżki wyświetlania (≈ 11 ms rozstępu przy slocie 16,67 ms) powodował, że **dwa różne obrazy trafiały do jednego slotu**: jeden obraz niepowtarzalny ginął, a sąsiedni slot był pusty (powtórzenie CFR). Nie była to wina WGC, kompozytora, kolejki ani kodera (rozliczenie etapów: po dostarczeniu obraz tracony był wyłącznie w etapie wyboru slotu).

## Decyzje

1. **(D-163) Mała, ograniczona kolejka wygładzająca zamiast komórki „najnowszy wygrywa”** (`Slots` w `crates/recording-core/src/pipeline.rs`): `MAX_PENDING = 3`; slot bierze **najstarszy** obraz wyprodukowany przed jego końcem (stempel decyduje, nie chwila odczytu); drugi obraz tego samego slotu czeka na następny slot (opóźnienie ≤ 1 slot, kolejność zachowana). Obrazy odrzucane wyłącznie, gdy gotowe są **więcej niż dwa różne** obrazy (źródło szybsze niż wyjście albo zatrzymanie nagrywarki) lub gdy kolejka przekroczyłaby granicę; każdy taki obraz jest liczony (`frames_superseded` = zamierzony wybór / przerzedzenie).
2. **(D-164) Scalanie identycznych dostaw** (`fingerprint`: rzadki skrót FNV po ≤ 64×64 słowach; rozmiar jest częścią skrótu): kompozytor dostarcza niezmieniony obraz ponownie przy każdym odświeżeniu; kopia identyczna z oczekującym obrazem **zastępuje dane** (zostaje najnowsza kopia), a **zostaje pierwszy znacznik** (chwila powstania obrazu). Licznik `frames_identical_merged`; nie jest stratą. Test: kolejne numery obrazów 0…2999 nie dzielą skrótu.
3. **(D-165) Wyrównanie fazy z obrazów różnych, nie z dostaw** (blok wyrównania `live_producer`): kolejne identyczne dostawy są scalane w buforze wyrównania (ograniczony: `ALIGN_PICTURES = 8`), do slotu 1 przechodzą co najwyżej dwa najnowsze obrazy, starsze są liczone jako `warmup_discarded`. Przeliczenie fazy na `t0` wydzielono do `grid_offset_ns` (testy: dodatnie i ujemne przesunięcia, dokładne granice, skrajne wartości; 6 mutantów zabitych).
4. **(D-166) Kompletne rozliczenie dostaw**: `delivered = offered + superseded + identical_merged + warmup_discarded + pending_at_end + refused` we wszystkich wyjściach producenta (nowe pola `frames_identical_merged`, `frames_pending_at_end`, `frames_refused`). `SyntheticReport::complete()` wymaga teraz co najmniej jednej klatki; `is_degenerate()` (< 2 klatek) oznacza sesję zakończoną przed uruchomieniem zegara — plik jest spójny (długość = liczba klatek, które zegar wytworzył), ale nie jest „pełnym nagraniem”.
5. **(D-167) Ślad pojedynczych obrazów jako wyłączona domyślnie, ograniczona i tania instrumentacja** (`recording_core::trace`, `capture_win::clock`, `trace_report`): bufor o stałej pojemności (przepełnienie jest liczone, nie rośnie), jedna wspólna oś czasu (QPC), numer obrazu odczytywany z pikseli (nie liczba wywołań rysowania), etapy: dostawa → przekazanie → kopia GPU→CPU → oferta → przerzedzenie → wybór → kolejka → zapis do kodera → uzbrojenie. Okno testowe zapisuje własny dziennik (czasy rysowania, `Present`, statystyki ramek DXGI). Złączenie: `trace_report` (los każdego obrazu: w pliku / nie dostarczony / przerzedzony w slocie / utracony w kolejce / zapisany, ale nieobecny w pliku / inny). Bez śladu koszt = jeden odczyt flagi atomowej na zdarzenie.
6. **(D-168) Weryfikacja historycznego manifestu**: `scripts/measure-manifest.ps1 -Action Verify -AllowAncestorHead` akceptuje HEAD będący **przodkiem** bieżącego HEAD (manifest wykonany na niezatwierdzonym kodzie, który później zatwierdzono bez zmian); dokładne sprawdzenie pozostaje domyślne, a każdy zmieniony skrót, HEAD spoza historii lub nieznany commit nadal kończy się niepowodzeniem (testy N83–N87 w `test-gates.ps1`). Manifest historyczny nie został zmieniony.

## Odrzucone alternatywy

* **Zwiększenie marginesu fazy / zmiana taktowania zegara** — nie usuwa kolizji dwóch obrazów w jednym slocie przy jitterze większym niż margines.
* **Powielanie obrazów, by „zamaskować” brak** — ukryta strata; zabronione przez zadanie.
* **Zero-copy (współdzielona tekstura do kodera)** — dane nie uzasadniają (kopia GPU→CPU ≈ 2,4 ms mediany przy budżecie 16,67 ms; strata powstawała w wyborze slotu, nie w kopiowaniu).
* **Obniżenie jakości/rozdzielczości lub ciche 30 FPS** — zabronione.
* **Usunięcie kontroli HEAD z manifestu lub zmiana manifestu `cap-g1`** — osłabia dowód.

## Konsekwencje i ograniczenia

* Opóźnienie wyboru: obraz może czekać do jednego slotu dłużej (mierzone: `offer_to_slot_close` mediana ≈ 20 ms przy slocie 16,67 ms); to cena stabilnego wyboru. Opóźnienie szkło→plik nadal **nie jest mierzone** (L-206 częściowo).
* Przy ostrym przeciążeniu nagrywarki (wątek producenta wstrzymany o > 2 sloty) obrazy są przerzedzane i **liczone** — nie ma ukrytej straty.
* Źródło GDI w badanym stanie wyświetlania gubi 25–30 % obrazów **przed** wywołaniem zwrotnym przechwytywania (nagrywarka po dostarczeniu nie gubi nic); przyczyna (źródło czy kompozytor) otwarta — KNOWN_ISSUES.
* Statystyki prezentacji DXGI (`GetFrameStatistics`) były dostępne w części serii i niedostępne w późniejszej (zmiana stanu środowiska, nie kodu): dowód prezentacji jest więc raportowany tam, gdzie istnieje; nie zastępujemy go liczbą wywołań rysowania.
* Nowe `unsafe`: `capture-win/src/clock.rs` (QPC; 2 bloki) oraz malarz D3D i dziennik DWM w narzędziu testowym `mf-capwin` (nie jest uruchamiane przez produkt); zob. `docs/UNSAFE_INVENTORY.md`. Nowe cechy `windows-sys`: `Win32_Graphics_Dwm`, `Win32_System_Performance` (bez nowych pakietów).

## Uzupełnienie — Task 028 runda 2 (2026-12-09; D-170…D-175)

* **Wątek kopiujący (D-170):** kopiowanie GPU→CPU (≈ 3 dostawy na obraz ze źródła D3D flip model) wykonuje osobny wątek `CopyStage`; producent zegara slotów odbiera gotowe zdarzenia z ograniczonego kanału (3). Kanał przekazania z wywołania zwrotnego (2), kolejka wygładzająca (3) i kolejka kodera (8) bez zmian — **nie** zwiększano żadnej kolejki (opóźnienie malowanie → wejście kodera bez zmiany konstrukcyjnej). Alternatywy odrzucone: większa kolejka z dobieraniem zaległości (przerzedzenie dalej na wątku, który się spóźnia, a koszt to opóźnienie i pamięć), zero-copy, zmiana priorytetów/zegara systemowego (poza zakresem, bez dowodu).
* **Start (D-171):** odporne opróżnianie rozgrzewki (znaczniki czasu, ograniczone czasem i liczbą odczytów); test regresyjny.
* **Pomiar (D-172, D-173):** tryby próbkowania `off`/`light`/`full`, próbnik wewnątrzprocesowy `probe.rs` (tylko przy włączonym śladzie), scenariusze z kontrolowanym pomocnikiem `mf-slowpipe` (CAP-28-H).
* **Ograniczenia:** L-220 (odrzucenie dostawy przy zbieżnym skrócie rzadkim — wymaga naprawy przed treścią rzeczywistą), L-221 (kryterium pary GDI); dowód skuteczności poprawki L-214 jest pośredni (stan z `cap-g3` nie został odtworzony starym kodem). Status ADR bez zmian: przyjęty w ograniczonym zakresie; decyzja o akceptacji należy do koordynatora.

## Uzupełnienie — Task 028 runda 3 (2026-12-09; D-176…D-180)

* **L-220 (D-176):** rzadki skrót jest filtrem wstępnym, a o tożsamości dostaw decyduje dokładne porównanie bajtowe (3 miejsca), z prywatną kopią ostatnio wziętego obrazu (jeden bufor). Odrzucone: zagęszczenie siatki, skrót pełny (probabilistyczny, koszt podobny), zero-copy/GPU (poza zakresem). Skutek uboczny: koszt na wątku zegara slotów (L-224).
* **Ograniczenia:** L-223 (obrazy z rozgrzewki — zmiana D-171 wymaga decyzji), L-224, L-221. Status ADR bez zmian: przyjęty w ograniczonym zakresie.

## Uzupełnienie — Task 028 runda 4 (2026-12-09; D-182…D-186)

* **L-225 (D-182):** dokładne porównanie = `a == b` na wycinkach (semantyka D-176 bez zmian).
* **L-223 (D-183, uzupełnienie D-171):** najnowszy obraz z rozgrzewki może zająć slot 1 — tylko raz, tylko gdy żaden obraz po uzbrojeniu nie jest gotowy dla slotu 1 i różni się od slotu 0; reszta obrazów z rozgrzewki jest odrzucana i liczona jak dotąd.
* **Wynik:** `cap-g6` 314 PASS / 1 FAIL (para GDI 720p60, L-221). Status ADR bez zmian: przyjęty w ograniczonym zakresie.

## Uzupełnienie — Deterministic Test Hardening (2026-12-10; D-191…D-193)

* Decyzja projektowa ADR bez zmian. Weryfikacja harmonogramu slotów uzupełniona o deterministyczną powtórkę na wirtualnym zegarze (`pipeline::tests`): bez przestoju wątku producenta — 0 przerzedzeń i 0 powtórzeń dla harmonogramu z jitterem 0…22 ms i powtórzeniami; przerzedzenie wyłącznie przy przestoju, policzone i ograniczone przez ceil(g/slot).
* Niestabilność testu integracyjnego wynikała z kosztu rysowania obrazów przez źródło testowe na wątku producenta (L-225, D-192); scenariusz końca aktywnego nagrywania liczony od sygnału gotowości kodera (L-226, D-191). `cap-g6` pozostaje dowodem dla niezmienionego kodu (D-193).
