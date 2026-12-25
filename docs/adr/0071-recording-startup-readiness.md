# ADR 0071 — Rozruch nagrywania i gotowość: wspólny początek osi po rzeczywistej gotowości kodera, jawny kontrakt stanów i zmierzony przebieg rozruchu (D-277)

Status: **PROPONOWANY** (agent, Task 041, 2026-12-15; do oceny koordynatora). Dotyczy [L-261](../KNOWN_ISSUES.md) i [L-275](../KNOWN_ISSUES.md). Kryteria zamrożone przed implementacją: `perf-results/task041/PLAN.md` (skrót w `STAGE-LOG.md`). Nie zmienia modelu czasowego CFR, adaptacji fazy slotów ani stabilności 1080p60 w reżimie ciężkim (Task 042; L-205, L-250, L-263, L-273, L-274, L-282 pozostają otwarte).

## Kontekst

Do Task 041 interfejs pokazywał „Nagrywanie” po wierszu `CAPTURING first-picture` (pierwszy obraz z WGC), podczas gdy: (1) koder (proces FFmpeg) dopiero się otwierał, (2) oś wspólna obrazu i audio (`t0`, `origin`) jeszcze nie istniała, (3) w pliku znajdował się wyłącznie obraz rozgrzewający (slot 0). Rozruch w pliku widać jako przerwę numerów obrazów po slocie 0 (L-261, L-275). Zlecenie wymaga: stanu „Nagrywanie” równoważnego rzeczywistemu zachowywaniu treści na ustalonej osi, braku systematycznego odrzucania treści od zadeklarowanego początku z powodu niezakończonej inicjalizacji kodera, jawnego raportu przygotowania i obsługi Stop/błędów na każdym etapie.

## Fakty (poziom dowodu wg AGENTS.md §6a pkt 5: 4 = uruchomiony kod/skrypt)

| # | Fakt | Dowód |
|---|---|---|
| F1 | Koder (FFmpeg, rawvideo z potoku) **wymaga danych do inicjalizacji**: bez obrazu plik wyjściowy ma 0 bajtów przez ≥ 3000 ms, proces żyje. | E1, poziom 4 (`perf-results/task041/diag/e1-nvenc1080p60-a/e1.json`) |
| F2 | **Obraz usunięty przed koderem nie otwiera kodera** (`trim=start_frame=1`: nagłówek dopiero przy EOF, 814 bajtów, „Output file is empty”). Rozgrzewka obrazem, który nie trafia do pliku, nie istnieje; obraz rozgrzewający jest zawsze klatką pliku. | E1b, poziom 4 (`e1b-trim1-frames1/3`) |
| F3 | Zapis drugiego obrazu do potoku blokuje się do końca inicjalizacji kodera (np. 247 ms przy NVENC 1080p60 w izolacji) — **zapis do potoku i start procesu nie są dowodem gotowości**; dowodem jest nagłówek pliku wygenerowany przez kodera. | E1, poziom 4 |
| F4 | Czas od pierwszego zapisu do nagłówka: NVENC 150–260 ms w izolacji (bezczynne GPU), OpenH264 720p30 ≈ 17 ms; w rzeczywistym nagraniu 1080p60 z renderującym oknem testowym `arm_ms` ≈ 1480–1590 ms (30 przebiegów Task 040), w przebiegach `av` ≈ 225–340 ms; 2 przebiegi ≈ 900 ms. Czas inicjalizacji jest więc **nieprzewidywalny a priori** (zależy od obciążenia GPU/systemu); przyczyna różnicy izolacja ↔ nagranie nie została rozdzielona (hipoteza: rywalizacja o GPU z renderowaniem okna testowego; NIEZWERYFIKOWANE). | E1 + Task 040 `runs/*/out.txt`, poziom 4 |
| F5 | Dziś `t0` (początek osi, `origin` dla audio) powstaje **po** gotowości kodera i po wyrównaniu fazy slotów (8 obrazów; ≈ 130 ms przy 60 Hz, ≈ 270 ms przy 30 Hz): `t0` = początek slotu otwartego w chwili końca wyrównania (`grid_offset_ns`); obrazy odebrane między gotowością a `t0` są odrzucane jako rozgrzewka (policzone). Od `t0` treść jest zachowywana (ślad `s-01-base`: pierwszy wybrany obraz = obraz namalowany w chwili `Armed`). | kod (pipeline.rs `live_producer`) + ślad, poziom 2 + 4 |
| F6 | Slot 0 pliku = obraz rozgrzewający (pierwszy obraz po otwarciu źródła, wiek ≈ `arm_ms` + wyrównanie); slot 1 i dalsze = treść po `t0` (L-223: najnowszy obraz sprzed `t0` bywa slotem 1, tylko gdy nic nowszego nie jest gotowe). | kod + ślad, poziom 2 + 4 |
| F7 | Dziś mierzone: `arm_ms` (jedna liczba od `feed.begin` do gotowości), `warmup_discarded`, `warmup_carried`, ślad opt-in (`Arrive`, `Written`, `Armed`, próbnik). **Tylko zakładane/niemierzone**: moment przyjęcia Start w UI, uruchomienie procesu kodera, pierwsze potwierdzenie postępu kodowania, moment ogłoszenia „Nagrywanie” względem osi. Gotowość kodera = rozmiar pliku `.part` > 0 (odpytywanie co ≈ 3 ms), nie weryfikuje treści nagłówka. | kod, poziom 2 |

**Cykliczne oczekiwanie.** Inicjalizacja kodera wymaga obrazu (F1, F2), a start osi czasu wymaga gotowości kodera. Cykl byłby możliwy, gdyby producent czekał na gotowość **przed** przekazaniem pierwszego obrazu. Obecny kod (i kontrakt poniżej) przekazuje obraz rozgrzewający **zanim** zacznie czekać na gotowość; oczekiwanie jest ograniczone czasem (pierwszy obraz ≤ 15 s; nagłówek ≤ 20 s → błąd inicjalizacji kodera) i przerywane przez Stop (flaga sprawdzana co ≈ 1–20 ms). Niezmiennik „obraz rozgrzewający zostaje przekazany przed oczekiwaniem na gotowość” jest chroniony testem (K9 / M4).

## Rozważone warianty

| Kryterium | A. Wcześniejsze przygotowanie kodera | B. Start kodowania z zachowaniem pierwszych danych (oś od pierwszego obrazu) | C. Ograniczone buforowanie podczas inicjalizacji | D. **Wspólny początek osi po rzeczywistej gotowości (wybrany)** |
|---|---|---|---|---|
| Czas reakcji Start → „Nagrywanie” | bez zysku: F1/F2 — sam proces startuje w ≈ 20–34 ms (E1) i już dziś startuje przy `Started`; inicjalizacja wymaga danych | natychmiast (po pierwszym obrazie) — ale komunikat nieprawdziwy, jeśli treść nie jest zachowywana | natychmiast, ten sam zarzut | = czas przygotowania (0,2–1,8 s), **raportowany**, komunikat prawdziwy |
| Utrata początkowej treści | n/d | treść z okresu inicjalizacji = strata lub bufor | strata = (init − rozpiętość bufora); bufor 8 obrazów (kolejka) pokrywa ≈ 133 ms przy 60 Hz, a init ≈ 1,5 s (F4) | 0 po `t0`; okres przed `t0` = przygotowanie, nie materiał (policzone) |
| Synchronizacja A/V | bez zmian | oś od pierwszego obrazu: audio musi być buforowane/przesunięte | oś od pierwszego obrazu + bufor audio | **bez zmian** (`origin` = `t0`, ADR 0061/0062) |
| Dodatkowa pamięć | + utrzymywany koder (zakazane bezterminowo) | duża (init × fps × 8,3 MiB ≈ 1 GiB przy 1,5 s 1080p60) | stała, ale nieograniczalna do rozmiaru wymaganego (75–130 MB w izolacji, ≈ 0,75 GiB pod obciążeniem) | **0** (kolejki bez zmian) |
| Przewidywalność rozruchu | bez zmian | zmienna strata | zmienna strata | zmienny czas (zależny od GPU), stała gwarancja treści; granice czasu 15 s / 20 s |
| Obsługa błędów | jak dziś | błąd w trakcie init = utrata zbuforowanej treści już „zapisanej” | jw. | błąd przed `t0` = nic nie zapisano, czysty koniec; po `t0` — istniejące reguły odzyskiwania |
| Instant Replay | bezużyteczne bez „zawsze włączonego” kodera | początek klipu nieokreślony | bufor segmentów ≠ bufor rozruchu; mylenie pojęć | kompatybilny: Replay utrzymuje koder gotowy z góry, więc problem rozruchu go nie dotyczy; D nie zamyka drogi |

**Odrzucone cechy:** sztuczne powielanie obrazu, wstawianie ciszy w celu ukrycia strat, przesuwanie `pts`, pomijanie początku w ocenie, nieograniczone buforowanie, bezterminowo aktywny koder/GPU/źródło w stanie oczekiwania.

## Decyzja

**D — wspólny początek osi po rzeczywistej gotowości.** Zmiany względem stanu dotychczasowego (silnik czasowy, CFR, kolejki i `Slots` bez zmian):

1. **Rzeczywista gotowość kodera** = proces pomocnika żyje **i** plik `.part` rozpoczyna się poprawnym nagłówkiem (pierwsze 8 bajtów: rozmiar + `ftyp`) — nie sam start procesu, nie pierwsza klatka, nie udany zapis do potoku (F3). Czas oczekiwania ograniczony 20 s → błąd „encoder-init-timeout”.
2. **Kontrakt faz** (jedno źródło prawdy w silniku; UI i skrót tylko odczytują): `PreparingSource` → `InitializingEncoder` → `Ready` (wewnętrzny, chwilowy) → `Recording` → `Stopping` (finalizacja). Faza `Recording` ogłaszana **dokładnie wtedy, gdy oś wspólna jest opublikowana** (`origin.set(t0)`), czyli gdy silnik zaczyna zachowywać treść na ustalonej osi i audio zaczyna być kładzione względem `t0`. Nie oznacza: rozpoczęcia przygotowań, pierwszej klatki WGC, uruchomienia procesu, oczekiwania na gotowość potoku. Silnik wywołuje `FrameFeed::phase(..)` (metoda domyślna, no-op); worker zamienia fazy na wiersze protokołu (`ENCODER-READY ms=…`, `RECORDING ms=…`); UI mapuje wiersze na stany. `CAPTURING first-picture` pozostaje informacją o źródle (pierwszy obraz) i przełącza UI na `InitializingEncoder`.
3. **Znaczniki rozruchu w raporcie** (zawsze włączone, ≈ 10 `Instant`, brak kosztu na ścieżce gorącej): `spawn`, `begin`, `first_picture`, `first_write_done`, `helper_ready`, `t0_published` (= `recording_notified`), `first_slot_written`; pochodne: `init_us` (`helper_ready − first_picture`: od pierwszego obrazu, czyli obrazu rozgrzewającego, do nagłówka kodera; `first_write_done` pokazuje osobno, ile obraz czekał na wejście do potoku), `align_us` (`t0_published − helper_ready`), `prepare_us` (= `t0_published`), `prime_slots` (1, gdy obraz rozgrzewający trafił do potoku; 0, gdy Stop nastąpił wcześniej). Wiek obrazu rozgrzewającego wynika ze śladu (numer obrazu slotu 0 względem początku zakresu), nie z osobnego pola silnika. `arm_ms` pozostaje bez zmian (zgodność).
4. **Polityka danych w przygotowaniu:** (a) przed `helper_ready` — wyłącznie obraz rozgrzewający (slot 0, 1 sztuka) trafia do kodera; obrazy z WGC w tym czasie są odrzucane przez ograniczoną kolejkę własną źródła i **liczone** (`warmup_discarded`), nie jako zachowany materiał; (b) między gotowością a `t0` — obrazy fazy wyrównania są odrzucane jako rozgrzewka (policzone, ≤ 8 + 1); (c) od `t0` — każdy obraz jest kandydatem slotu (istniejąca polityka, limity 0,5 % / 0,25 % bez zmian). Cały czas od Start do `t0` jest raportowany jako **czas przygotowania**, nigdy jako zapisany materiał.
5. **Slot 0 = obraz rozgrzewający** (F2: nieunikniony): zadeklarowany (`prime_slots` = 1), jego wiek odczytywany ze śladu (ocena: `slot0_id` wobec `span_first`), **nie wykluczany z oceny**; nie jest ukrywany ani zastępowany powieleniem.
6. **Zatrzymanie, anulowanie, błędy** na każdym etapie: flaga `stop` sprawdzana we wszystkich oczekiwaniach rozruchu; Stop przed `Recording` kończy bez „Recording” i bez pliku przedstawionego jako sukces (UI: „start anulowany”, niezależnie od kodu wyjścia procesu; plik jednego obrazu rozgrzewającego jest zachowany, oznaczony `degenerate`, nigdy nie usuwany automatycznie); zgon kodera i przekroczenie czasu rozruchu (osobny limit `encoder_ready_ms`, domyślnie 20 s od wejścia obrazu rozgrzewającego do potoku, plus ostateczna granica z `started`) → błąd z komunikatem; **utrata źródła w przygotowaniu** podlega istniejącej regule utraty (oś czasu już istnieje, utrata przekazana od razu, okres karencji, koniec „źródło zniknęło”, plik jednego obrazu oznaczony `degenerate`) — kolejność linii jest wtedy `RECORDING`, `STATE lost`, bez udawania, że źródło było obecne; skrót globalny jest w całym przygotowaniu (źródło i koder) przejściem ignorowanym, przycisk Stop anuluje w każdym stanie; drugi dowód osi czasu (`reached_recording` w `ENDED`) chroni przed utraconą linią `RECORDING`; helper kończony przez Job Object; istniejące reguły odzyskiwania `.part` bez zmian.
7. **Opóźnienie powiadomienia:** wiersz `RECORDING` ≤ 50 ms po publikacji `t0`; UI ≤ 250 ms po wierszu (odpytywanie).

## Konsekwencje

* Dodatnie: komunikat „Nagrywanie” zgodny z rzeczywistą osią; pełny, mierzony rozkład rozruchu; brak nowej pamięci; zgodność z A/V (ADR 0061/0062); brak zmian CFR.
* Ujemne / ryzyka: czas Start → „Nagrywanie” jest jawnie dłuższy w UI (0,2–1,8 s zamiast ≈ 0,2 s) — to korekta komunikatu, nie spowolnienie silnika; obraz rozgrzewający (slot 0) pozostaje „starszy” o `arm_ms` + wyrównanie (F2); ≈ 130–270 ms wyrównania fazy to przygotowanie (zmiana wymagałaby przebudowy czasu — Task 042); nowe wiersze protokołu `ENCODER-READY`/`RECORDING` wymagają jednoczesnej wersji UI i workera (dystrybuowane razem).
* Instant Replay: bez wpływu; wymagania rozruchu replay (koder zawsze gotowy) poza zakresem.

## Co NIE jest ustalone (ograniczenia)

Przyczyna 6–10-krotnie dłuższej inicjalizacji w nagraniu niż w izolacji (F4) — nieustalona; reżim ciężki WGC niewymagany i niepowtarzany; A/V na małej próbie; wynik jest zakresem zweryfikowanym wyłącznie na własnych oknach testowych i generatorach audio.

## Aktualizacja sesji 2 (2026-12-15; szczegół implementacyjny, decyzja D bez zmian)

* **Anulowanie rozruchu:** pomocnik, który nie dowiódł gotowości (brak ważnego nagłówka) w chwili końca przygotowania (Stop, koniec lub utrata źródła, błąd), nie jest czekany jak koder opróżniający nagranie: po zamknięciu wejścia ma `CANCEL_FINISH_MS` = 5 s, potem Job Object kończy jego i jego procesy potomne. Pomocnik gotowy — bez zmian (60 s). Powód: test na rzeczywistych procesach pokazał 60,06 s od Stop do końca przy niegotowym pomocniku.
* **Dowód braku sierot:** tożsamość procesu (PID + czas utworzenia) uchwycona w trakcie życia i sprawdzona po powrocie silnika; test negatywny dla detektora i mutant M5 (Job Object niczego nie kończy) wykryty.
* **Slot 0 w ocenie:** `mf-cap-run::analyse` liczy zakres i procent strat wyłącznie z obrazów po slocie 0; przerwa slot 0 → slot 1 jest czasem przygotowania (raportowana osobno w raporcie sesji 2, §13.1), nie utraconą treścią.
* Status ADR bez zmian (PROPONOWANY): kandydat nie jest zaakceptowany ([L-286](../KNOWN_ISSUES.md)).
* **Sesja 3:** slot 0 (jedyny obraz rozgrzewający, `prime_slots` = 1) jest tymczasowym, jawnie oznaczonym ograniczeniem wersji deweloperskiej — [L-287](../KNOWN_ISSUES.md), do rozliczenia przed Instant Replay; koszt CPU rozruchu: kandydat czyta źródło podczas inicjalizacji kodera (+≈ 0,05 s CPU na nagranie), K7-CPU stanu ustalonego — [L-288](../KNOWN_ISSUES.md).
* **Sesja 4 (review końcowy):** (1) oś audio (`origin`) jest publikowana wyłącznie po gotowości kodera — źródło, które kończy się w przygotowaniu, jej nie tworzy; (2) kod wyjścia workera: start anulowany przed osią czasu nie jest sukcesem; (3) kolejność wierszy przy utracie źródła w przygotowaniu: `STATE lost`, potem `RECORDING` (oś czasu jest publikowana po gotowości także przy utracie; nie przy Stop i nie przy końcu źródła); (4) skrót klawiszowy jest ignorowany w stanach Starting / EncoderInit / Stopping; przy utraconym źródle w przygotowaniu działa jak Stop ([L-289](../KNOWN_ISSUES.md)) — **poprawione w sesji 5**: skrót jest ignorowany w całym rozruchu (do chwili osi czasu), także po utracie źródła (`toggle_action`).

## Aktualizacja sesji 5 (2026-12-15; D-283; szczegół implementacyjny, decyzja D bez zmian)
(1) Zatrzymanie w rozruchu przy koderze, który nie czyta wejścia: limit zastoju zapisu (15 s) jest skracany do `CANCEL_FINISH_MS` = 5 s, gdy rozruch kończy się lub jest anulowany przed gotowością kodera (nie dotyczy kodera gotowego); zmierzone 14,50 s → 4,49 s. (2) Błąd kodera przed osią czasu jest opisany tekstem `rec.ended.start-failed` („nagrywanie nie rozpoczęło się; to nie jest nagranie”), nigdy „Nagrywanie zakończone”. (3) Kontrakt cyklu życia UI jest sprawdzany przez `measure-ui-picker.ps1` v3 (tabela przejść, `encoder-init` obowiązkowe, kolejność linii workera, brak przedwczesnego `recording`). (4) Ograniczenie [L-291](../KNOWN_ISSUES.md): plik jednego obrazu po anulowanym starcie jest w bibliotece zwykłym klipem.

## Aktualizacja sesji 6 (2026-12-15; D-285, D-286; L-291, L-289; szczegół implementacyjny, decyzja D bez zmian)

**Decyzja produktowa właściciela:** anulowany rozruch, który nie osiągnął rzeczywistego stanu Recording, nie tworzy zwykłego klipu użytkownika. Rozróżnienie klas materiału:

| klasa | jak rozpoznana | co z plikami |
|---|---|---|
| materiał przygotowawczy (obraz rozgrzewający, `seg-000000.mp4.part`, ewentualne `.pcm`) | manifest sesji `phase=preparing` | nie jest klipem; sesja go usuwa wyłącznie, gdy dowiedzie, że nie nagrywała |
| anulowana sesja bez nagrania | `phase=never-recorded` w manifeście; raport `startup.reached_recording() == false` | **brak publikacji** pod nazwą nagrania: bez remuksu do `seg-000000.mp4`; usunięte wyłącznie pliki utworzone przez tę sesję (`create_new`, folder sprawdzony przed startem — obcy lub wcześniejszy plik nigdy nie jest na liście), po zapisaniu manifestu; zostają `manifest.txt` i dzienniki |
| prawidłowo zakończone nagranie | manifest bez linii `phase` (= Recording, także manifesty sprzed Task 041), segment zamknięty | bez zmian |
| częściowy materiał do odzyskania po błędzie | `phase` Recording (linia znika **przed** ogłoszeniem „Recording”, w wątku producenta), segment otwarty | `.part` i `.pcm` zostają; `recovery::scan` → `Unfinished`/`RemuxPart`; `recover_dir` odbudowuje |

Odzyskiwanie: dla manifestu `preparing`/`never-recorded` `.part` jest `PreparationOnly` (tylko raport), a `recover_dir` odmawia odbudowy (po awarii w przygotowaniu nic nie staje się klipem). Brak manifestu, manifest uszkodzony albo bez linii `phase` → zachowanie jak dotąd (bezpieczny kierunek: zachować). Nieznane słowo fazy = manifest uszkodzony (nigdy zgadywane jako „recording"). Sesje nieżywe (syntetyczne) bez zmian. Biblioteka bez zmian: skaner nie indeksuje `.part` ani plików bez rozszerzenia nośnika; test `crates/library/tests/cancelled_recording.rs` (pierwsze skanowanie, ponowne skanowanie i „restart" na tej samej bazie) + kontrola negatywna (stary plik byłby klipem). Okno nagrywania mówi: „Nic nie zostało zapisane jako klip" (`rec.ended.cancelled`, `rec.ended.start-failed`).

Skrót Start/Stop w przygotowaniu (A4; zastępuje regułę sesji 5 „skrót ignorowany w całym rozruchu"): celowe naciśnięcie anuluje przygotowanie (ta sama ścieżka co przycisk Stop, także po utracie źródła); powtórzenie naciśnięcia startującego (auto-repeat, drganie styków) odfiltrowuje istniejąca reguła `HOTKEY_MIN_INTERVAL` 500 ms (rejestracja `MOD_NOREPEAT`); naciśnięcie w stanie `Stopping` lub przy odmowie z żywą sesją nic nie zmienia; naciśnięcie bezpośrednio po zakończeniu sesji (≤ 500 ms: spóźnione zdarzenie, drugie naciśnięcie anulowania) niczego nie startuje; bez sesji toggle startuje wyłącznie źródło wybrane przez użytkownika.

## Aktualizacja 057M (2026-12-25; D-332; L-384; decyzja D bez zmian, zmieniona kolejność kroków)

**Problem:** oś czasu i `origin` były ustalane przed przepisaniem manifestu (odczyt, zapis, `sync_all`, zmiana nazwy). W tym czasie producent nie czytał źródła. Przy zapisie dłuższym niż ok. 100 ms krótka kolejka źródła (3 obrazy) gubiła początek, a Stop lub koniec źródła nie był już sprawdzany.

**Kolejność po gotowości kodera:**

1. `EncoderReady`; manifest `Recording` zapisany i zsynchronizowany jako `manifest.txt.writing` (prawdziwy nadal mówi `preparing`);
2. opróżnienie rozgrzewki (≤ 250 ms) i pomiar fazy siatki (≤ 500 ms), jak dotąd;
3. zmiana nazwy manifestu; w krokach 1 i 3 dysk pracuje w krótkim wątku `mf-manifest`, a producent cały czas czyta źródło;
4. opróżnienie źródła (≤ 100 ms), `t0` = najbliższa **następna** granica siatki; producent czyta źródło aż do niej. Jeżeli wątek obudzi się później niż slot po niej, wybiera następną (najwyżej 8 prób);
5. ostatni odczyt źródła rozstrzyga: Stop lub koniec → bez osi i bez `Recording`, manifest wraca do `preparing`, a zamknięcie sesji zapisuje `never-recorded` i usuwa wyłącznie własne pliki; w przeciwnym razie `origin` → `T0Published` → `Recording`, bez pracy dyskowej pomiędzy.

**Skutki:** przygotowanie trwa dłużej o najwyżej ok. slot i czas opróżnienia źródła; obraz ze znacznikiem sprzed `t0`, który dotrze, gdy slot 1 jest otwarty, jest rozgrzewką. Obcy plik `manifest.txt.writing` w folderze oznacza odmowę startu. Utrata źródła, L-371, CFR i limity kolejek bez zmian. `FrameFeed::start_step` jest wyłącznie punktem dla testów (domyślnie nic nie robi).

**Granice:** awaria między krokiem 3 a pierwszym zapisanym obrazem zostawia materiał z jednym obrazem, klasyfikowany jako nagranie do odzyskania (bezpieczny kierunek, jak dotąd). Jeżeli cały wątek nagrywarki stoi, źródło może zgubić ostatnią zmianę nieruchomiejącego okna; dotyczy to każdej chwili nagrania, nie tylko startu.
