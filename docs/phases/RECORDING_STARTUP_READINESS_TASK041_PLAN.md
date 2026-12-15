# Task 041 — Recording Startup and Readiness: plan ograniczony (NIEROZPOCZĘTY) i zapowiedź Task 042

**Status: wyłącznie plan.** Nie rozpoczynać implementacji, pomiarów, ADR ani zmian kodu bez osobnego polecenia właściciela/koordynatora ([D-275](../DECISIONS.md), pkt 7). Dokument jest propozycją agenta do decyzji koordynatora — wymienione kryteria i budżet są **PROPOZYCJĄ**, a nie zatwierdzonym zakresem. Dotyczy: [L-261](../KNOWN_ISSUES.md), [L-275](../KNOWN_ISSUES.md), [ROADMAP pkt 5c](../ROADMAP.md#kolejność-realizacji-d-238).

## 1. Cel

Rozruch nagrywania ma być **poprawny i jawny**: materiał jest zachowywany od chwili, w której silnik rzeczywiście potrafi go zachować; interfejs nie deklaruje „Nagrywanie” przed tą chwilą; obraz i dźwięk są ciągłe względem siebie od tej chwili; zatrzymanie w dowolnym stanie rozruchu kończy się poprawną finalizacją. Dziś (L-261, L-275): obraz z rozruchu kodera jest odrzucany jako rozgrzewka, plik zawiera pierwszy obraz (slot 0), a następnie treść późniejszą o `arm_ms` + 70–100 ms (≈ 0,4 s przy 720p30, 1981 ms przy 1080p60 NVENC); pts i dźwięk są ciągłe od `t0`; UI pokazuje „Nagrywanie” po pierwszym potwierdzonym obrazie (`PICK-34-A`: 278 ms po żądaniu), **przed gotowością kodera**. Zachowanie zgodne z obecnym projektem, lecz nieuznane za docelowe (D-266).

## 2. Zakres (do akceptacji)

1. **Kontrakt pięciu stanów** (ROADMAP 5c): przygotowanie źródła → inicjalizacja kodera → rzeczywista gotowość (silnik zachowa materiał) → aktywne nagrywanie → zatrzymywanie i finalizacja; jedno źródło prawdy o stanie, widoczne dla UI i skrótów; UI nie deklaruje nagrywania na podstawie pierwszej klatki.
2. **Inicjalizacja kodera:** pomiar składników `arm_ms` (uruchomienie procesu pomocniczego, otwarcie sesji kodera, pierwszy pakiet) dla 720p30 i 1080p60; ocena wariantów **bez wyboru z góry**: wcześniejsze otwarcie kodera, ograniczony wstępny bufor materiału (z jawnym limitem i polityką przepełnienia — AGENTS.md §5), stan „Przygotowanie” do gotowości kodera.
3. **Zachowanie treści od faktycznej gotowości:** zdefiniowany moment `ready` i reguła pierwszej zachowanej klatki; brak niejawnej luki po `ready`; początek pliku odpowiada `ready`, a nie żądaniu startu — albo jawnie udokumentowana różnica.
4. **Ciągłość A/V przy rozruchu:** wspólna oś (`t0`, początek audio) bez nowych przesunięć; sprawdzenie pierwszych sekund pliku (numery obrazów/znaczniki, błysk/kliknięcie).
5. **Stop i finalizacja:** stop w każdym ze stanów 1–4 (także przed `ready`), utrata źródła w rozruchu, błąd inicjalizacji kodera — plik poprawny albo jawnie brak pliku z komunikatem; bez osieroconych procesów.

**Poza zakresem:** model czasowy CFR i VFR (Task 042), adaptacja fazy slotu i stabilność 1080p60 w reżimie ciężkim (L-205, L-250, L-263, L-274), Instant Replay, LOC-2, monitor, nowe eksperymenty WGC, zmiana limitów 0,5 % / 0,25 %.

## 3. Proponowana metoda i etapy (każdy kończy się zapisem w dzienniku; brak przejścia bez spełnionej bramki)

| Etap | Treść | Bramka |
|---|---|---|
| S0 | wznowienie wg `CLAUDE.md`, migawka, budżet; odczyt dokumentacji pierwotnej (D-013) dla inicjalizacji kodera i startu WGC, zapisany w `RESEARCH.md` | migawka Verify PASS |
| S1 | pomiar stanu wyjściowego na niezmienionym kodzie: czas żądanie → pierwszy obraz → gotowość kodera → pierwsza zachowana klatka; ≥ 10 nagrań 720p30 i ≥ 10 nagrań 1080p60 (własne okno testowe), z audio (process loopback INCLUDE własnego generatora) w podzbiorze | kryteria zapisane **przed** pomiarem |
| S2 | ADR kontraktu stanów i wybór wariantu; kryteria PASS/FAIL/BLOCKED zapisane przed implementacją | zatwierdzenie koordynatora |
| S3 | ograniczona implementacja (maszyna stanów w `recording-core`, UI tylko odczytuje stan) | testy jednostkowe i mutanty maszyny stanów |
| S4 | weryfikacja rzeczywista (te same scenariusze co S1, naprzemiennie z bazą), scenariusze negatywne (stop przed `ready`, utrata źródła, błąd kodera) | wg kryteriów z S2 |
| S5 | niezależny przegląd (dwie osie), bramki końcowe, dokumentacja | wg `QUALITY_GATES.md` |

**Reguła bramki eksperymentalnej (D-275):** niespełnione kryterium prototypu lub S1/S2 zatrzymuje pracę do decyzji koordynatora; nie przechodzić do S3 „na własną odpowiedzialność”.

## 4. Kryteria (PROPOZYCJA, do zamrożenia w S2 przed implementacją)

* Moment `ready` jest mierzalny (znacznik w śladzie), a UI „Nagrywanie” nie poprzedza go (0 przypadków w ≥ 20 nagraniach).
* Po `ready` nie ma luki treści większej niż 1 slot (wg dekodowania numerów obrazów) w ≥ 20 nagraniach; początek pliku względem żądania startu raportowany jako rozkład (min/mediana/p95), bez jednej liczby.
* A/V w pierwszych 2 s nie gorsze niż baza o więcej niż 1 klatkę (16,7 ms) na mediany ≥ 24 par błysk/kliknięcie, z jawną rozdzielczością oceniającego; mała próba nie jest dowodem.
* Stop/utrata/błąd w każdym stanie rozruchu: 0 plików uszkodzonych, 0 osieroconych procesów, komunikat zgodny z kontraktem.
* Zasoby: pamięć wstępnego bufora (jeśli wybrany) ograniczona stałą i mierzona; opóźnienie zatrzymania nie gorsze niż baza.

## 5. Autoryzacja, budżet, zagrożenia

* Przechwytywanie wyłącznie we własnych oknach testowych i własnych procesach audio (≤ 300 s), zgodnie z `CLAUDE.md`; pulpit, cudze okna, mikrofon, dźwięk systemu — bez osobnej autoryzacji nigdy.
* Budżet — propozycja do decyzji koordynatora (np. work ≈ 5 000 s, final ≈ 5 500 s); brak samodzielnego przyznawania.
* Ryzyka: zależność czasu rozruchu od stanu kompozytora i sterownika (zmienność jak w L-263 — raportować warunki każdego nagrania); wcześniejsze otwarcie kodera zwiększa zużycie zasobów w stanie „Przygotowanie”; wstępny bufor musi mieć jawny limit; interakcja ze skrótami (stan „Przygotowanie” a ponowne naciśnięcie).

## 6. Zapowiedź Task 042 — Capture Timing Architecture Feasibility (wyłącznie po Task 041, bez planu szczegółowego i bez przebudowy)

Porównanie na poziomie architektury (studium wykonalności; bez implementacji produkcyjnej bez osobnej decyzji):

1. **Obecny model CFR** — jedna wspólna oś, decyzja slotowa wybiera obraz dla każdego `k·dt`; ograniczenia: przerzedzanie przy rozrzucie przybycia (93 % strat w Task 039), powtórzenia, wpływ fazy siatki, kompromis głębokości bufora (D-265, L-274).
2. **Indywidualne znaczniki czasu klatek** (VFR przy zapisie, np. na podstawie czasu kompozytora `SystemRelativeTime` i QPC).
3. **Źródłowa oś czasu przy zapisie i wyrównanie CFR przy eksporcie** (retiming w edytorze/eksporterze).
4. **Uzasadniona synchronizacja harmonogramu z kompozytorem** (np. zbieżność z odświeżaniem 144 Hz, kolejka `FramePool`) — po lekturze dokumentacji pierwotnej (D-013).

Dla każdej opcji ocenić wpływ na: audio (wspólna oś, dryf, korekcja — ADR 0061/0062), format zapisu (fragmentowany MP4/MKV, recovery, VFR w kontenerach), odtwarzanie (zegar odtwarzacza, seek), edycję (zakresy, szybki zapis bez przekodowania, dokładny zapis), eksport (limit rozmiaru, kodery), przyszły Instant Replay (bufor segmentów, początek klipu); koszty migracji, ryzyka A/V i dowody wymagane przed jakąkolwiek decyzją. **Nierozwiązana stabilność 1080p60 nie jest automatycznie zaakceptowana przed Instant Replay** (D-275).
