# ROADMAP — fazy, zależności, kryteria akceptacji

Źródło prawdy dla planu faz i kolejności. Bieżący stan: [PROJECT_STATE.md](PROJECT_STATE.md) (tu tylko jednozdaniowy status fazy). Bramki: [QUALITY_GATES.md](QUALITY_GATES.md). Wymagania: [REQUIREMENTS.md](REQUIREMENTS.md). Pełna dawna treść (statusy historyczne każdego zadania, zakresy i kryteria faz zakończonych): [archiwum](archive/2026-12-11/ROADMAP-to-2026-12-11.md).

**Reguły przekrojowe**
- Kolejna faza lub krok startuje **wyłącznie** na osobne zadanie zatwierdzone przez właściciela lub koordynatora. Ukończenie fazy nie uruchamia następnej.
- Pomiary wydajności i testy odporności są wykonywane od Phase 01; Phase 08 je pogłębia (długotrwałe, stres, regresje).
- Krok kończy się raportem w `docs/phases/`, aktualizacją `PROJECT_STATE.md`/`HANDOFF.md` i zaliczeniem bramek (PASS lub uzasadnione `BLOCKED`/`N/A` zaakceptowane przez koordynatora).
- Kolejność jest propozycją; wyniki PoC i decyzje koordynatora mogą ją zmienić. Historycznych zakresów zaakceptowanych zadań się nie zmienia.
- Rozróżniamy: **wymaganie produktowe** (REQUIREMENTS) · **plan implementacji** (ten dokument) · **funkcja zweryfikowana** (raport fazy z dowodem).

| Faza | Nazwa | Zależy od | Status |
|---|---|---|---|
| 00 | Project Foundation | — | **ZAMKNIĘTA 2026-11-30** ([raport](phases/PHASE_00_FOUNDATION.md)) |
| 01 | Technical Proof of Concept | 00 + zgoda na instalację Rust (udzielona, D-010) | **W TOKU** (status historyczny bez zmian) — wykonane jako checkpointy: P01-0/0R/A/AR/D/G/H; P01-B/C/E/F nierozpoczęte, żaden etap nie usunięty (D-036, D-044); część ich zakresu realizują kroki Phase 06 (np. P01-B ↔ 06-C/06-E) bez formalnego zamknięcia Phase 01 ([raporty `PHASE_01_*`](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)) |
| 02 | Media Core & Library | 01 | checkpointy rozwojowe 02-A/02-B + UX i organizacja (Task 017–023); otwarte FAIL historyczne LIB-14R ([raport 02-B](phases/PHASE_02_B_LIBRARY_RELIABILITY.md), [Task 023](phases/ADVANCED_LIBRARY_ORGANIZATION.md)) |
| 03 | Media Player | 02, 01-G | checkpoint rozwojowy 03-A/A2/B; seek dopracowany w Task 020–022 ([raport 03-A](phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md)) |
| 04 | Clip Editor | 03 | checkpoint rozwojowy 04-A/04-B; UX Task 017–019 ([raport 04-B](phases/PHASE_04_B_ACCURATE_SAVE_RELIABILITY.md)) |
| 05 | Export Engine | 02, 04 | checkpoint rozwojowy 05-A/05-B; HEVC jako źródło (Task 024); smart rendering tylko eksperyment ([raport 05-B](phases/PHASE_05_B_EXPORT_COMPLETION.md)) |
| 06 | Recording Engine | 01, 02 | **W TOKU** — 06-A…06-D wykonane jako checkpointy (Task 026–030; uzupełnienie jakości audio Task 031); kroki źródeł, mikrofonu i integracji — niżej |
| 07 | Instant Replay | 06 (06-F obowiązkowo; tryb danego źródła po jego kroku) | NOT STARTED |
| 08 | Performance & Reliability | 02–07 | NOT STARTED |
| 09 | Release & Integrations | 08 | NOT STARTED |

Zakresy, produkty i kryteria akceptacji faz 00–05 (niezmienione, potrzebne przy ich formalnym zamknięciu): [archiwum ROADMAP](archive/2026-12-11/ROADMAP-to-2026-12-11.md#phase-00--project-foundation) (sekcje Phase 00–05).

Poza numeracją: Game Discovery — silnik i CLI (Task 025, [raport](phases/GAME_DISCOVERY.md), ADR 0057), bez integracji z UI i nagrywaniem; rzeczywisty test gry ([instrukcja](MANUAL_GAME_DETECTION_TEST.md)) jest warunkiem integracji (D-149).

## Phase 06 — Recording Engine

- **Zakres:** pełny silnik nagrywania (obraz + audio wielościeżkowe), konfiguracja źródeł, profile gier/aplikacji, kontrola rozmiaru + estymator, odporność na zmiany/utratę źródeł, wykrywanie gier.
- **Zależności:** Phase 01 (PoC), 02.
- **Akceptacja:** REQ-CAP-*, REQ-AUD-*, REQ-SIZE-*, REQ-SRC-*, REQ-HKY-*; scenariusze: odłączenie mikrofonu, restart Discorda/gry, zmiana urządzenia, zmiana rozdzielczości — bez restartu aplikacji; brak podwójnego nagrywania; brak niejawnej zmiany źródła.
- **Ryzyka:** R-01, R-02, R-03, R-04, R-07.

| Krok | Zakres | Stan |
|---|---|---|
| 06-A | `recording-core`: automat sesji, fragmentowany zapis, recovery, polityki miejsca; źródła syntetyczne (Task 026, ADR 0058) | wykonany, commit 24 |
| 06-B | WGC okna **własnego procesu testowego** + stabilizacja 1080p60 na kontrolowanym źródle D3D (Task 027–028, ADR 0059–0060) | wykonany z ograniczeniami (L-205, L-221), commit 25–26 |
| 06-C | dźwięk własnych procesów testowych, process loopback INCLUDE, osobne ścieżki (Task 029, ADR 0061) | wykonany warunkowo (D-203), commit 27 |
| 06-D | zegar audio, korekcja dryfu (zegary symulowane), odporność źródeł; (Task 030, ADR 0062) | wykonany z ograniczeniami, commit 28; uzupełnienie Task 031 (jakość na lukach L-240, ADR 0063 proponowany; L-241, L-242), commit 29 |
| 06-E | **mikrofon** — pierwsze rzeczywiste niezależne źródło audio i rzeczywisty zegar urządzenia (Task 032) | **odroczony** (D-238): do dostępności aktywnego fizycznego mikrofonu i osobnej autoryzacji; bez Sonar jako urządzenia zastępczego, bez włączania wyłączonych mikrofonów i zmian ustawień Windows |
| 06-F | **wspólny model źródła przechwytywania** (REQ-SRC-04, 07, 10–11): jeden typ opisu źródła (gra / okno / monitor) z tożsamością, stanem dostępności, wyborem, zgodą i zasadami utraty, konsumowany przez ten sam `recording-core` (Task 033, ADR 0065) | wykonany (Task 033, commit 31, D-242): model + backend okna testowego zweryfikowane; monitor i gra — kontrakty bez backendu |
| 06-G | **ręczny wybór okna** (REQ-SRC-05, 06, 12): lista okien bez przechwytywania, rozróżnianie okien jednej aplikacji, scenariusze cyklu życia okna; L-234 dotyczy tylko audio, tożsamość okna z Task 027 jest punktem wyjścia. **Warunki wstępne:** decyzja/ADR zmieniająca regułę tożsamości źródła (dziś nonce + klasa okna testowego w `capture-win/src/identity.rs`, test `source_rule.rs` `the_full_identity_control_precedes_every_route_to_a_picture`) dla okien wskazanych przez użytkownika; osobna zgoda właściciela na odczyt listy okien jego pulpitu (tytuły prywatnych okien — dziś nieautoryzowane) | wykonany (Task 034, commit 32, D-243/D-244/D-246): Window Picker w `mf-library`, `UserSelectedWindowPolicy`, zweryfikowany na własnych oknach testowych (tryb `own:`); rzeczywiste aplikacje, DPI i monitory po osobnej zgodzie (L-254); L-252 warunkiem ogólnego użytku |
| 06-H | **przechwytywanie wybranego monitora** (REQ-SRC-08, 09; REQ-PRF-03, 04): wybór monitora, zmiany konfiguracji, blokada sesji, bez automatycznego przełączania | **Task 036 (2026-12-13) — zaakceptowany w zakresie kodu rozwojowego (D-256); kandydat do publikacji jako commit 34 (D-257):** ADR 0068 (D-253, D-254), lista monitorów (metadane), `UserSelectedMonitorPolicy`, backend WGC `CreateForMonitor` **zablokowany w kodzie** przed utworzeniem sesji; testy modelu, UI i silnika ze źródłem syntetycznym; rzeczywiste przechwytywanie monitora `NOT RUN` — wymaga środowiska izolowanego albo osobnej, precyzyjnej autoryzacji właściciela ([plan](phases/MONITOR_CAPTURE.md#11-plan-rzeczywistej-weryfikacji)) |
| 06-I | **konfigurowalne skróty globalne** (REQ-HKY-01…08): konfiguracja, rejestracja, konflikty, główny przełącznik; najpierw start/stop nagrywania | **Task 035 zaakceptowany** ([ADR 0067](adr/0067-configurable-global-hotkeys.md), D-247…D-249; publikacja wstrzymana do decyzji koordynatora — L-263, D-251): konfiguracja, rejestracja `RegisterHotKey`, konflikty, główny przełącznik, Start/Stop nagrywania wybranego okna; tryb wysyłania `WM_HOTKEY` z zewnątrz usunięty z produktu (L-260); fizyczne naciśnięcie i gry NOT RUN (L-259) |
| 06-J | **automatyczne nagrywanie gier**: integracja Game Discovery (źródło typu gra) z modelem 06-F, profile, blacklista (REQ-GDI-*, REQ-PRF-*, REQ-SWT-*) | zaplanowany; warunek D-149 i L-234 |

## Phase 07 — Instant Replay

- **Zakres:** bufor kołowy zakodowanych segmentów, globalne skróty (REQ-HKY), pinning segmentów, odzyskiwanie po awarii, zachowanie przy pełnym dysku, wykrywanie gier; **każdy z trzech rodzajów źródła** (gra, okno, monitor) przez wspólny model 06-F (REQ-SRC-11), tożsamość źródła w buforze (REQ-SWT-04).
- **Zależności:** Phase 06 (06-F obowiązkowo; 06-G/06-H dla odpowiednich źródeł; 06-I dla skrótu zapisu); diagnostyka stabilności nagrywania L-205/L-250/L-261/L-263 (pkt 5a kolejności; przerwa po pierwszej klatce — początek klipu i ciągłość bufora); LOC-1 (nowe ekrany Instant Replay od razu przez mechanizm tłumaczeń, REQ-LANG-*).
- **Akceptacja:** REQ-REP-01…06, REQ-SRC-11 — **etapami według trybu źródła**: okno i monitor po 06-G/06-H, tryb gry po 06-J (warunek D-149); faza jest zamknięta dopiero, gdy wszystkie trzy tryby spełniają kryteria; 8-godzinny test bez trendu wzrostu pamięci ([PERFORMANCE.md §5](PERFORMANCE.md#5-metodologia-wykrywania-wycieków)); 100× zapis klipu pod rząd; zapełnienie dysku → przewidywalne zachowanie; zmiana źródła nie miesza nagrań różnych źródeł.

## Phase 08 — Performance & Reliability

- **Zakres:** testy długotrwałe, stres, symulacje awarii, profilowanie pamięci/GPU, optymalizacja, regresje; wszystkie scenariusze z [PERFORMANCE.md](PERFORMANCE.md#6-scenariusze); zgodność skrótów i przechwytywania z trybami pełnoekranowymi i grami (REQ-HKY-08) — tylko na podstawie testów.
- **Zależności:** Phase 02–07.
- **Akceptacja:** budżety zatwierdzone na podstawie pomiarów lub świadomie zmienione (ADR); brak otwartych błędów krytycznych w [KNOWN_ISSUES.md](KNOWN_ISSUES.md). Przyszłe optymalizacje — metodologia: [EVIDENCE.md](procedures/EVIDENCE.md#przyszła-metodologia-optymalizacji-zapis-kierunku-bez-wdrożenia-inspiracja-karpathyautoresearch).

## Phase 09 — Release & Integrations

- **Zakres:** dystrybucja Windows, instalator, wersjonowanie, kontrolowane aktualizacje, **powrót do poprzedniej stabilnej wersji**, opcjonalne integracje z portalami (Discord, YouTube) — wyłącznie opt-in; końcowa integracja i dopracowanie interfejsu (zasobnik, autostart REQ-TRY-*); kompletne tłumaczenie i dopracowanie językowe (LOC-2, REQ-LANG-*); lista plików dystrybucji bez narzędzi testowych (`mf-hotkey-post`, `mf-capwin` i inne; L-260).
- **Zależności:** Phase 08; decyzja licencyjna aplikacji (ADR 0003, D-011).
- **Akceptacja:** instalacja/aktualizacja/rollback przetestowane na czystym Windows; audyt licencji pakietu; brak telemetrii w buildzie (test sieciowy: brak połączeń bez opt-in).

## Lokalizacja interfejsu (przekrojowo; REQ-LANG-01…06, D-250)

Wymaganie właściciela z 2026-12-12 ([REQUIREMENTS §X](REQUIREMENTS.md#x-język-interfejsu-i-lokalizacja-wymaganie-właściciela-2026-12-12)): pełna obsługa polskiego i angielskiego, automatyczny wybór według języka interfejsu Windows, ręczny wybór w ustawieniach, rozszerzalność. Fundament powstaje **przed** rozbudową końcowego interfejsu (każdy kolejny ekran bez mechanizmu tłumaczeń zwiększa koszt późniejszej migracji); kompletne tłumaczenie i dopracowanie — w etapie UI.

| Krok | Zakres | Stan |
|---|---|---|
| LOC-1 | **fundament lokalizacji**: ADR (analiza bibliotek i formatów zasobów — licencje, liczba mnoga, parametry, zapas, koszt; D-013); wykrywanie języka interfejsu Windows za wstrzykiwalnym interfejsem (testy bez zmiany systemu); ustawienie Automatyczny / Polski / English z trwałością; zasoby angielskie (bazowe) i polskie; zapas angielski; automatyczna kontrola kompletności kluczy i parametrów; stabilne identyfikatory kontrolek, akcji, stanów i błędów (L-262) i przeniesienie skryptów UI na nie; przeniesienie tekstów istniejących ekranów do zasobów; zmiana języka bez restartu, o ile architektura UI pozwala na to bez przerywania nagrywania i edycji | zaplanowany; wyłącznie na osobne polecenie; **przed Phase 07 etap 1** |
| LOC-2 | **kompletne tłumaczenie i dopracowanie**: przegląd językowy obu wersji, układ dla dłuższych tekstów, dostępność, kreator pierwszego uruchomienia, teksty zasobnika i instalatora | zaplanowany w Phase 09 |

Zasada: od LOC-1 każdy nowy ekran i komunikat powstaje od razu przez mechanizm tłumaczeń w obu językach; do LOC-1 nowe teksty pozostają polskie w kodzie (dług jawny, L-262).

## Kolejność realizacji (D-238)

Propozycja agenta z 2026-12-11 (D-235) przyjęta przez koordynatora z modyfikacją (D-238): 06-F przed 06-E; 06-E odroczona do dostępności fizycznego mikrofonu i osobnej autoryzacji (wtedy wraca jako kolejny krok audio). Numerów historycznych zadań nie zmienia się (Task 032 = 06-E, Task 033 = 06-F).

1. **06-F wspólny model źródła (Task 033)** — przed jakimkolwiek nowym źródłem obrazu; zapobiega trzem osobnym silnikom (jedna sesja `recording-core`; kierunek — różni dostawcy klatek za wspólnym interfejsem — do potwierdzenia w ADR 06-F). Zawiera ręczny start/stop i stan „co jest nagrywane”.
2. **06-E mikrofon (Task 032)** — odroczona (D-238); niezależna od źródeł obrazu, wraca po dostępności urządzenia i autoryzacji.
3. **06-G ręczny wybór okna** — najbliżej istniejącego fundamentu (Task 027: tożsamość okna, WGC `CreateForWindow`, brak przełączania po utracie); daje użytkownikowi nagrywanie dowolnej aplikacji bez klasyfikacji jako gra.
4. **06-I skróty globalne (minimum: start/stop nagrywania)** — równolegle z 06-G lub zaraz po nim; podstawowa obsługa nie jest odkładana do końcowego dopracowania UI.
5. **06-H wybrany monitor** — Task 036: implementacja z blokadą (ADR 0068); rzeczywista weryfikacja i zwolnienie blokady wyłącznie po osobnej autoryzacji ([plan](phases/MONITOR_CAPTURE.md#11-plan-rzeczywistej-weryfikacji)); zmiana testu `source_rule.rs` tylko w ramach decyzji/ADR tego kroku.
5a. **Diagnostyka stabilności nagrywania: L-205, L-250, L-261, L-263** (D-252; rozszerza dawny pkt „diagnostyka L-261”, D-249) — przed Phase 07 etap 1 (pkt 6) albo wcześniej, jeśli ujawni się rzeczywista regresja lub utrata danych; wyłącznie na osobne polecenie, bez szerokiej optymalizacji silnika. Bez założenia wspólnej przyczyny — każde ograniczenie rozliczane osobno. Cele: (1) miejsca utraty i powtarzania klatek na całej trasie (rysowanie źródła → dostarczanie WGC → kopia/porównanie → kolejka → harmonogram wyjścia → koder) z liczeniem na każdym etapie; (2) rozliczenie przerwy 0,4–2,6 s po pierwszej klatce (L-261); (3) rozróżnienie problemów źródła, dostarczania klatek, kolejek, harmonogramu i kodera; (4) pomiary w porównywalnych warunkach (ta sama generacja, zapisane tempo dostarczania i obciążenie, naprzemienne serie — [EVIDENCE: lista kontrolna wiarygodności](procedures/EVIDENCE.md#lista-kontrolna-wiarygodności-pomiaru-uzupełnienie-2026-12-11-inspiracja-pstack-benchmark-checklist-opis-własnymi-słowami)); (5) wykazanie stabilności z marginesem względem obowiązujących progów (np. 0,5 % dla 1080p60), a nie wyniku na granicy. Metoda: [DIAGNOSE](procedures/DIAGNOSE.md), lista kontrolna wiarygodności pomiaru i ograniczona metodologia eksperymentalna ([EVIDENCE — przyszła metodologia](procedures/EVIDENCE.md#przyszła-metodologia-optymalizacji-zapis-kierunku-bez-wdrożenia-inspiracja-karpathyautoresearch): jeden cel i metryka, zamrożony punkt odniesienia, stały budżet, zapis każdego wyniku, bez zmiany ewaluatora w serii), bez instalowania narzędzi. Punkt wyjścia (korelacja, nie przyczyna): w każdym przypadku `REG-34-I` liczba pominiętych obrazów odpowiada liczbie obrazów zastąpionych przez nagrywarkę, a tempo dostarczania WGC różniło się między `pick-g1` a przebiegami Task 035 (L-263).
5b. **LOC-1 fundament lokalizacji** (REQ-LANG-01…06, D-250) — po 06-H, przed Phase 07 etap 1; LOC-2 w Phase 09.
6. **Phase 07 Instant Replay — etap pierwszy: okno i monitor** (06-F + 06-G/06-H + skrót zapisu z 06-I); faza zamknięta dopiero po etapie dla gier (pkt 7).
7. **06-J automatyczne nagrywanie gier** — po D-149 i L-234; następnie etap Phase 07 dla gier (ten sam model i bufor).
8. **Integracja interfejsu** (wybór źródła, stan, ustawienia skrótów w oknie i zasobniku) — przyrostowo w krokach 06-F…06-J, dopracowanie w Phase 09.

Zależności: 06-G, 06-H, 06-J i Phase 07 zależą od 06-F; skrót zapisu Instant Replay zależy od 06-I; 06-J zależy od D-149; przechwytywanie dźwięku rzeczywistych aplikacji zależy od L-234/ADR 0063; wybór źródła obrazu **nie** obejmuje zgody na mikrofon ani dźwięk systemu (REQ-SRC-10).
