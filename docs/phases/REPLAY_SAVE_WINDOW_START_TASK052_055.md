# Task 052–055 — szybki zapis klipu, okno Windows, odporność, koszt w tle i nowy ekran Start (raport fazy)

Status: **kod, testy i dokumentacja gotowe do bramek; funkcja Instant Replay nadal niedostępna użytkownikowi (`INSTANT_REPLAY_RELEASED = false`, `LIVE_MONITOR_CAPTURE_RELEASED = false`).** Cele czasowe zapisu 300 s i dwóch zapisów **nie są osiągnięte** (FAIL, zostają otwarte). Próba 8 h **nie została uruchomiona** (brak autoryzacji; `NOT RUN`). Sekcja Task 055 zawiera zmianę priorytetów właściciela (wydajność w tle, nowy ekran Start), która ma pierwszeństwo przy konflikcie z poleceniem 052–054.

Źródła dowodu (nigdy nie mieszane): **generator syntetyczny** (silnik bez okna) ≠ **własne okno WGC** (`mf-capwin`, GDI lub D3D) ≠ **kontrolowane źródło tylko**. Żadnej gry, prywatnej aplikacji, pulpitu, monitora, mikrofonu, dźwięku systemu, pętli zwrotnej ani EXCLUDE; dźwięk testowy generowany w potoku (3 rozróżnialne strumienie). Dowody w `perf-results/task052…055/` (poza Git).

## 1. Task 052 — czas zapisu

Cele zamrożone w `perf-results/task052/plan.md` przed pomiarem (1080p60 H.264 NVENC 20 Mb/s + 3×AAC): przyjęcie/odmowa ≤ 100 ms, informacja w panelu ≤ 250 ms, klip 30 s ≤ 5 s, klip 300 s ≤ 15 s, dwa zapisy 300 s w odstępie 10 s ≤ 30 s każdy od własnego T.

| Miara (seria C, 3 rundy, 18 zapisów, wszystkie 18 000 obrazów zweryfikowane) | Czasy pojedyncze [ms] | Mediana | Maks | Cel | Wynik |
|---|---|---|---|---|---|
| 30 s, tryb `PerTrack` | 4189 / 3820 / 3791 | 3,82 s | 4,19 s | ≤ 5 s | **PASS** |
| 300 s pojedynczy, `PerTrack` | 28371 / 35207 / 30406 | 30,4 s | 35,2 s | ≤ 15 s | **FAIL** |
| 300 s pojedynczy, `Combined` (stary tryb) | 56050 / 54787 / 55260 | 55,3 s | 56,1 s | — | referencja |
| 2×300 s w odstępie 10 s, pierwszy, `PerTrack` | 19127 / 31267 / 19780 | 19,8 s | 31,3 s | ≤ 30 s | maks. FAIL |
| 2×300 s w odstępie 10 s, drugi, `PerTrack` | 29388 / 85398 / 41531 | 41,5 s | 85,4 s | ≤ 30 s | **FAIL** |

* Zmiana kodu o udowodnionym zysku: `DEFAULT_AUDIO_MODE = PerTrack` (trzy ścieżki kodowane równolegle z fragmentów zawierających tylko audio). Wszystkie cztery tryby dają identyczne sumy md5 strumieni; mediana 300 s spadła z 55,3 s do 30,4 s. Dominuje kodowanie AAC (5–14 s CPU na ścieżkę, zależne od treści); `-aac_coder fast` **odrzucone** (skraca wynik o 20 %).
* Seria B unieważniona (koder zatrzymał się pod obciążeniem eksportu, zapis w `plan.md`); seria C dodała dziennik stanu silnika co sekundę i weryfikację na końcu.
* Ciągłość: trzeci klip 15 s zamówiony po dwóch eksportach gotowy w 2,8 s, nowy materiał (numery od 21041), `fragments_accepted` 350→368, ten sam PID kodera, `encoder_starts = 1`. Dwa zapisy 300 s ukończone po 37,4 s i 34,6 s (kolejność ukończenia: pierwszy, drugi).
* Dokładność `[T−X, T)` w arytmetyce całkowitej (300 s × 60 = 18 000 obrazów): sędzia niezależny (`tests/common/judge.rs`) z mutacjami (pominięty obraz, przesunięte T, zła ścieżka audio). Tolerancja końca audio **jedna ramka AAC (1024 próbki, 21,3 ms)** — wprowadzona po pierwszym FAIL próby dymnej (27 próbek za krótko), pierwszy FAIL zostaje zapisany jako ustalenie.
* Rezerwa miejsca eksportu zmieniona na `sum(bajtów) + 64 MiB` (było `bajty/8 + 64 MiB`): zmierzone 724 MB fragmentów → 760 MB zapisu (L-345).
* L-334/L-338 — podzbiór domykający na kodzie końcowym: `failures_it` ×4 (uszkodzony fragment, utrata indeksu i init, niezapisywalny katalog, zamknięcie w trakcie eksportu), `exact_it` ×4 (luka, niepełna historia, utrata ścieżki audio, utrata źródła), `engine_it` ×2 (limit miejsca, polecenie z przeszłości), testy mutacji sędziego: **PASS**. **NOT RUN** (limit wywołań): pełny zestaw procesowy Task 050 (`first_clip`, `probe`, `short-cases`, `decisive`, `strategies`), diagnostyczny przypadek remux uszkodzonego fragmentu, mutacja „brak kontroli integralności”, porównanie bajtów kopiowanych fragmentów, PSNR względem pierwszego pokolenia, warianty edit-list.
* Wywołania FFmpeg/ffprobe: **395 / 400**. Pula `work`: wykorzystane 7 121 z 12 000 s, `final` 0 z 7 000 s.

## 2. Task 053 — wybrane okno Windows

* Adapter produkcyjny WGC → silnik (`crates/library-app/src/replay_window.rs`): obraz przypisany do slotu wg chwili przechwycenia ≤ początek slotu, wygrywa najnowszy; kody `Lost(...)`; liczniki fresh / repeated / received / superseded; zmiana źródła rozpoczyna nową historię; **tylko za blokadą** (cel niedystrybuowany `--bin mf-library`, wstrzyknięcie zależności).
* Własne okno WGC, dwa klipy 30 s, obraz po obrazie względem niezależnych zakresów slotów: **720p60 PASS** (po 1800 obrazów; gotowość 10,0 s i 4,0 s po poleceniach; trzy ścieżki audio na swoich miejscach, przesunięcia 0,0), **1080p60 PASS** (10,0 s i 4,2 s). Slots 3084, fresh 3033, repeated 51, received 3047, superseded 3. Powtórzenia numeru okna w 1080p ≈ 24 % (przyczyna **nieudowodniona**, prawdopodobnie tempo okna GDI; L-346).
* Panel na prawdziwym silniku w PL i EN: dwa klipy po 900 obrazów, stany preparing / buffering / history-available / saving-clip / disabled — **PASS**.
* `collect_saves` zachowuje każdy wynik (po jednym na przyjęty identyfikator, posortowane wg chwili zakończenia, ograniczona lista 8). Błąd znaleziony i naprawiony: `saves_running` liczył przypięcia bufora (8 dla 4 zapisów) zamiast poleceń; test wielu zapisów: 4 wyniki, kolejność ukończenia 2 s, 20 s, 25 s, 30 s (odwrotna do kolejności poleceń) — PASS.
* Skróty: tylko własne kombinacje testowe Ctrl+Alt+Shift+F22 / F23 (rejestracja, jednokrotna obsługa, odmowa konfliktu 1409, zwolnienie z potwierdzeniem) — **PASS**; fizyczne naciśnięcie klawisza **NOT RUN**; F11 nie rejestrowany.
* **NOT RUN:** okno zminimalizowane z dwoma zapisami, restart aplikacji w trakcie, przebieg aplikacji natywnej w obu językach z weryfikacją `mf.*` na prawdziwym oknie systemowym (zakres: panel i kontroler, nie okno systemowe — L-336 pozostaje).
* Wywołania: **124 / 320**; `work` wykorzystane 229 s według księgi (zapis niedoszacowany względem rzeczywistego czasu — zob. L-349).

## 3. Task 054 — odporność

* Wzorzec obrazu v2: numer 24-bitowy + sesja 8-bitowa + CRC-8 (koniec zawinięcia na 65536); testy granic licznika na zegarze wirtualnym i testy harmonogramu 8 h na zegarze przyspieszonym — PASS.
* Sędzia niezależny + autoryzacja próby Full: wymaga wiersza `D-<cyfry>` w `DECISIONS.md`, zatwierdzonego i czystego pliku oraz zgodnego znacznika skrótu planu; odmowy dla fikcyjnego, niezgodnego, wygasłego i braku — testy na atrapach, **PASS**. Autoryzacji nie wpisano (agent nigdy nie wpisuje decyzji właściciela).
* Nadzór zewnętrzny: `Invoke-MfSupervised` w `run-replay-soak.ps1` (limit twardy = czas planu + 420 s dla dymu / + 3600 s dla Full, tętno z `soak.csv`); `scripts/test-trial-guards.ps1` — ALL PASS. Strażnicy planu: ≥ 20 GiB wolnego, pamięć < 80 %, brak gry/pełnego ekranu, 1,25× bufora = wyłącznie awaryjne zatrzymanie.
* Test restartu i awarii na prawdziwych procesach (`restart_it`, ~80 s): zabicie hosta w trakcie eksportu, uszkodzony bufor, drugi host, zabicie kodera po PID (→ `Fault("encoder-exited-1")`, `starts = 1`), jawny restart po > 36 s; wcześniejsze klipy nienaruszone, **0 sierot** (procesów, pinów, plików technicznych). Naprawiony defekt: `.export-*.part` nie był rozpoznawany jako własny plik, więc folder sesji po awarii w eksporcie nie był sprzątany (`guard.rs`). Kontrakt: stare pliki możliwie działającej instancji są chronione 30 s po awarii.
* Próba dymna 135 s (4 zapisy, w tym jeden nakładający się, sędzia dla obrazu i trzech ścieżek audio): **PASS** po powtórzeniu; szczyty: model 103,8 MB, katalog bufora 103,8 MB, biblioteka 205,6 MB (limit normalny 629 MB). Pierwszy bieg: FAIL sędziego (audio 27 próbek za krótko) → tolerancja jednej ramki AAC (zob. wyżej).
* **NOT RUN:** próba 8 h i dowolna seria krótszych zastępująca ją; „po rzeczywistym ponownym skanie biblioteki”; zapis na papierze z 68 zapisami co 7 min — zob. [INSTANT_REPLAY_STABILITY_8H.md](../procedures/INSTANT_REPLAY_STABILITY_8H.md).
* Wywołania: **165 / 260**; `work` 3 739 z 12 000 s.

## 4. Task 055 — wydajność w tle i ekran Start (zmiana priorytetów)

Pakiet: `work` 7 200 s, `final` 5 500 s, 120 wywołań FFmpeg/ffprobe (osobny od 052–054). Wykorzystane do chwili tego raportu: wywołania 72 / 120; `work` zob. księga.

### 4.1 Koszt aplikacji (rzeczywisty build release, okno 1360×820, izolowany profil, bez miniatur/audio/obserwatora)

| Biblioteka | Faza | CPU (rdzeń) | Przełączenia kontekstu/s | Pamięć |
|---|---|---|---|---|
| pusta | otwarcie 18–20 s | ≤ 0,9 % | ~220 | WS ≈ 430 MB, prywatna ≈ 475 MB |
| pusta | bezczynność | 0,00 % (jedna próba z 4: 0,46 % — impuls ≈ 9 s, nieznana przyczyna) | ~200 | j.w. |
| pusta | zminimalizowane | 0,00 % | ~175 | j.w. |
| 1 000 rekordów | bezczynność / zminimalizowane | 0,00 % / 0,00 % | ~215 / ~190 | WS ≈ 433 MB |

* L-64 (≈ 500 MB prywatnej pamięci pustego okna) **potwierdzone na bieżącym buildzie**; wartość nie wynika ze zmian Task 052–055. Wcześniejszy odczyt WS 325 MB nie powtórzył się (WS 430 MB w 4 pomiarach przeplatanych) — rozrzut pomiaru WS między sesjami, prywatna pamięć stabilna.
* Interfejs jest rysowany na żądanie: **bezczynne okno nie kosztuje CPU** (0,00 %), więc koszt „w tle” nie leży w warstwie UI.
* Nowy ekran Start vs poprzedni widok (przeplot przed/po × 2 rundy, pusta biblioteka): CPU 0,00 / 0,00 %, pamięć prywatna 473 / 475 MB, WS 430 / 431 MB, przełączenia 197 / 197 na s — **różnica w granicach szumu**.

### 4.2 Scena własnego okna D3D 1080p60 (lekka, ≈ 5 % silnika 3D) — przeplot scena / bufor / bufor+zapis, 3 rundy po 36 s

| Wariant | Śr. FPS | 1 % low FPS | p99 klatki | Najgorsza klatka | Spóźnione malowania (> 4 ms) |
|---|---|---|---|---|---|
| scena sama | 60,0 | 46,3–47,1 | 20,9 ms | 27,8–34,7 ms | 14–19 |
| bufor (przechwytywanie okna + koder) | 59,9–60,0 | 35,9–41,4 (mediana 37,8) | 21,0 ms | 27,8–62,5 ms | 969–1301 |
| bufor + zapis 10 s | 59,5–59,9 | 25,7–30,0 | 27,8 ms | 62,5–111,2 ms | 1053–1293; porzucone 2–12 |

Koszt procesów podczas buforowania (mediana): proces aplikacji 9,9 % rdzenia, FFmpeg 16,4 % rdzenia, silnik Video Encode 37,7 %, silnik 3D procesu aplikacji **19,7 %** (kopia GPU→CPU), zapis na dysk ≈ 2,5 MB/s (≈ 9 GB/h), pamięć FFmpeg WS ≈ 220 MB (do 517 MB podczas zapisu).

**Diagnoza (przebieg `diag1`: scena / pełny bufor / „encode” = ten sam silnik, ten sam koder i dysk, ale źródło z generatora zamiast przechwytywania okna):**

| Wariant | 1 % low FPS (mediana) | Spóźnione malowania (mediana) | CPU procesu aplikacji | 3D procesu aplikacji |
|---|---|---|---|---|
| scena sama | 47,1 | 15 | 0 % | 0 % |
| encode (bez WGC) | **45,7** | 143 | 2,0 % rdzenia | 0 % |
| bufor (z WGC) | **41,3** | 1049 | 12,6 % rdzenia | 18,9 % |

Wniosek z pomiaru: strona kodowania (NVENC + FFmpeg + dysk) kosztuje scenę ≈ 3 % 1 % low (w granicach roboczego celu ≤ 5 %), a **ścieżka przechwytywania okna (WGC + kopia GPU→CPU 8 MiB/klatkę, ≈ 475 MiB/s) odpowiada za resztę (−12 % 1 % low, ≈ 20 % silnika 3D, ≈ 10 pp rdzenia)**. Robocze cele (średni spadek FPS ≤ 2 %, 1 % low ≤ 5 %): średnie FPS **spełnione** (0,1 %), 1 % low **niespełnione** (−12 % przy buforze, −44 % w chwili zapisu). Zapis 10 s (eksport) dodatkowo obniża 1 % low o 25–30 %.

**Co NIE zostało zrobione (otwarte, L-347):** zmiana architektury odczytu klatki. Zbadane i wykluczone dowodem: koszt interfejsu w tle (0,00 %), miniatury (wyłączone poza biblioteką), strona kodowania (≈ 3 %). Kandydaci do eksperymentu odwracalnego, nieprzetestowani w budżecie: (a) konwersja BGRA→NV12 na GPU (`ID3D11VideoProcessor`; odczyt 3 MiB zamiast 8 MiB, brak `swscale` w FFmpeg), (b) wariant „odrzuć po kopii” rozdzielający koszt kompozycji DWM od kosztu odczytu, (c) pierścień dwóch obrazów pośrednich z zapytaniem zdarzenia (bez blokującego `Map`), (d) kolejka kopii D3D12. Żaden nie został wdrożony — **brak deklaracji zysku**. Bufor w pamięci / hybrydowy względem dysku: **NOT RUN** (zapis na dysk to tylko zakodowany strumień ≈ 2,5 MB/s; brak pomiaru różnicy).

Porównanie z OBS Replay Buffer i SteelSeries GG Moments: **NOT RUN** — nie zweryfikowano izolowanej kopii testowej ani autoryzowanego, izolowanego ustawienia; nie uruchamiano prywatnych profili. Scenariusz (scena D3D, analizator `scene-metrics.csv`, przeplot) jest gotowy w `scripts/measure-scene-cost.ps1`. Wynik z oknem testowym nie dowodzi wpływu na grę.

### 4.3 Ekran Start (Rust/egui, bez WebView)

* Nowy pasek (≈ 76 pt: ikona i nazwa po lewej, „Start / Biblioteka / Nagrywanie” pośrodku, Ustawienia z menu po prawej), ekran Start z panelem Instant Replay (stan, nagłówek, wybory okno/jakość/audio, jedna główna akcja i cicha druga, tarcza MM:SS z faktycznie dostępną historią, wybrana długość osobno, statyczna fala liczona raz na rozmiar) i trzema ostatnimi klipami (miniatury 16:9, czas, menu „⋯”, „Zobacz wszystkie”), paleta zimnego grafitu (#101115 / #1A1B21 / akcent #FFA332).
* Uczciwy stan w zwykłym buildzie: „Niedostępne w tej wersji”, główna akcja „Otwórz Bibliotekę”, żadnego „Bufor aktywny”, żadnego skrótu. Skrót pokazywany **tylko**, gdy rzeczywiście zarejestrowany (`HotkeyPanel::active_binding_text`). Nic nie startuje samo.
* Filtry, foldery, skan, odświeżanie, szukanie → ekran Biblioteka; skróty i język → menu Ustawienia; edytor działa jak dotąd (otwarcie klipu przełącza na Bibliotekę). Obraz ekranu Nagrywanie: żaden obraz nie jest zachowany jako dowód — lista okien pokazuje tytuły cudzych okien (obrazy usunięte).
* Animacja tylko przy zmianie ekranu (150 ms, zanik + 5 pt przesunięcia; brak, gdy czas animacji stylu = 0); zegar odświeżany raz na sekundę tylko gdy trwa przechwytywanie; ozdoba liczona raz na rozmiar (test).
* Testy (`start_ui::tests`, 10): stany prawdziwe w PL i EN (zablokowany build, zbieranie z realną ilością, pełny bufor, zapis, utrata źródła/miejsca/błąd), małe okna (1280×720, 1920×1080, 900, 560, 420 pt), identyfikatory `mf.*` w drzewie dostępności, **Tab dochodzi do głównej akcji i Enter ją uruchamia**, wzór fali (wykryty i naprawiony NaN), ozdoba raz na rozmiar, przejście. Testy kontrastu motywu przeszły na nowej palecie; asercja koloru akcentu zmieniona z `#FD941F` na `#FFA332` **na polecenie właściciela** (logo bez zmian).
* Obrazy: przed (`perf-results/task055/ui/before-…`) i po (`…/after3-…`, `after4-…`): 1360×820 PL i EN, 1280×720, 1920×1080, 700×800, 480×800, skale 100 / 125 / 150 %. **NOT RUN:** obrazy aktywnych stanów (zablokowane wydanie; brak trybu pomijającego blokadę), czytnik ekranu (sprawdzono tylko drzewo dostępności), zmiana języka i minimalizacja w trakcie kontrolowanego źródła na prawdziwym oknie.

## 5. Zmiany w kodzie (skrót)

`replay-engine` (tryb audio, rezerwa miejsca, `guard.rs`, `isobmff.rs`, sędzia i testy), `proc-job` (`Job::accounting`, jedyny nowy `unsafe`: `QueryInformationJobObject`, zob. UNSAFE_INVENTORY), `capture-win` (`mf-capwin --gpu-load`, test WGC), `library-app` (`start_ui.rs`, `replay_window.rs`, `test_evidence.rs`, `app.rs`, `recorder_ui.rs`, `replay_ui.rs`, `hotkey_ui.rs`, motyw), lokalizacja (klucze `nav.tab.*`, `start.*`), skrypty pomiarowe i strażników (`scripts/*`). `cargo fmt --all` i `clippy --workspace --all-targets -D warnings` bez uwag (poprawione: `type_complexity`, `enum_variant_names`, `identity_op`, `unwrap_used`, `collapsible_if`).

## 6. Retrospektywa

1. Najdroższy defekt przyrządu: licznik klas procesów (nazwa po stałej) — `task()` z `MF_APP_IT_TASK` rozwiązał rozdział rejestrów.
2. Pomiar tego samego procesu dwa razy (scena jako dziecko testu) zafałszował kolumny — wykluczenie grupy `mf-capwin*` w próbniku.
3. Rozdzielenie przyczyn wymagało wariantu z generatorem w tym samym silniku (`encode`) — tani i rozstrzygający; warto było dodać go na początku.
4. Zapis czasu (księga) bez znaczników oczekiwania grozi niedoszacowaniem (L-349).
5. Ekran Nagrywanie nie może być dokumentowany obrazem bez ukrycia listy okien.

## 7. Bramki końcowe i publikacja (stan na koniec sesji)

| Krok | Wynik |
|---|---|
| quality -Mode quick (po poprawkach fmt / Q-11 / DOC-09) | Q-01, Q-05, Q-11 PASS po poprawkach; pozostałe PASS w przebiegu poprzedzającym (Q-07 1397 testów) |
| check-docs -Mode All -CommitDelta 1 | PASS przy deklaracji 47 (po decyzji o niepublikowaniu przywrócono 46) |
| 	est-publication | PASS (101 przypadków, 0 niezgodnych); pierwsze uruchomienie przez ukryty Start-Process unieważnione (zawieszone na interaktywnym Approve, bez werdyktu) |
| 	est-gates próba 1 | **FAIL** 166/167 — P0: czasowy test autosave pod obciążeniem (L-351) |
| 	est-gates próba 2 (D-302) | **FAIL** 166/167 — P0: trzy czasowe testy ecording-core pod obciążeniem (L-351); te same testy PASS w izolacji |
| quality -Mode full -Strict | **NOT RUN** (wymaga wcześniejszego PASS test-gates) |
| Publikacja (Prepare/Authorize/commit/push) | **NOT RUN** — commit 47 nieutworzony, nic nie wypchnięte; zakres lokalnie |

Dowody: `perf-results/task055/final/`. Asercji nie osłabiono, bramek nie powtarzano do skutku.
