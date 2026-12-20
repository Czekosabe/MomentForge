# Task 051 — Instant Replay: aplikacja, odporność na awarie i koszt (raport fazy)

Status: **kod, testy i dokumentacja gotowe, publikowane jako commit 46.** Prawdziwy silnik (FFmpeg LGPL/NVENC, generator syntetyczny) pracuje pod panelem i kontrolerem aplikacji w obu językach; zapis klipu z okna własnego przez WGC został sprawdzony osobno; awarie na prawdziwych plikach, koszt zasobów i automatyzacja próby 8 h zostały wykonane w zakresie opisanym niżej. Blokada wydania pozostaje zamknięta (`INSTANT_REPLAY_RELEASED = false`, `LIVE_MONITOR_CAPTURE_RELEASED = false`); w produkcie nie ma przełącznika obejścia. Decyzja: [D-313](../DECISIONS.md). Ograniczenia: L-336…L-340.

Rozróżnienie źródeł dowodu (jak w poleceniu): **model** (`replay-buffer`, Task 046) ≠ **prawdziwy backend z generatorem** (testy poniżej, 1–4) ≠ **WGC własnego okna** (test 5) ≠ **działający interfejs** (panel `egui` bez okna systemowego, test 1) ≠ **dostępność dla użytkownika** (brak: blokada zamknięta, skróty globalne nie rejestrowane, autostart wyłączony).

## 1. Zakres wykonany

| # | Co | Wynik |
|---|----|-------|
| 1 | Panel + `ReplayController` + `EngineBackend` + prawdziwy silnik, PL i EN (`replay_ui::tests`, cel niedystrybuowany `--bin mf-library`, `#[ignore]`) | PASS |
| 2 | Awarie na prawdziwych plikach (`failures_it`, 4 testy) | PASS |
| 3 | Koszt: źródło, buforowanie, buforowanie z zapisami; nagranie ręczne (własne okno); okno samo | pomiar (§3) |
| 4 | Otwarcie klipu: ffprobe, pełne dekodowanie FFmpeg, VLC (bez ustawień użytkownika) | PASS |
| 5 | Pełna ścieżka na **własnym oknie WGC** (`capture-win/tests/wgc_replay_it.rs`), obraz po obrazie | PASS |
| 6 | Automatyzacja próby 8 h (`soak_it`, `scripts/run-replay-soak.ps1`, `scripts/sample-replay-cost.ps1`) + krótki test dymny | PASS (dym); próba 8 h **NOT RUN** (zgodnie z poleceniem) |

### 1.1 Panel i kontroler na prawdziwym silniku (PL i EN)

Historia 30 s, zapis 15 s, źródło: generator 640×360@60 z 3 ścieżkami audio (syntetyczne). Zdarzenia **z osobnego wątku** (kanał → `on_hotkey`): przełączenie bufora w 0 s, zapis w 34 s, zapis w 44 s. **To test sterownika ścieżki zdarzeń, nie fizyczne naciśnięcie klawisza**; żaden skrót systemowy nie został zarejestrowany, nie użyto `SendInput`.

- Zmiana języka podczas buforowania (12 s) i podczas zapisu drugiego klipu (46 s); okno **nierysowane** między 14 a 24 s (odpowiednik zminimalizowanego): przechwytywanie bez rysowania trwa, etykieta stanu zgodna z językiem w każdej narysowanej klatce.
- Stany widziane: `preparing`, `buffering`, `history-available`, `saving-clip`, `disabled`. Oba polecenia zapisu przyjęte (`SaveAccepted`, 15 000 ms, nie skrócone).
- Klipy (PL): obrazy 1069…1968 i 1667…2566; (EN): 1069…1968 i 1668…2567 — po 900 obrazów, 0 przerw / powtórzeń / nieczytelnych / zamienionych. W bibliotece testowej dokładnie 2 pliki `.mp4`, bez plików technicznych.
- Jeden koder na całą sesję (`encoder_starts = 1`) mimo dwóch zmian języka, dwóch zapisów i okresu bez rysowania.
- Zamknięcie: `TurnOff` → stan `Disabled`, katalog bufora pusty; nowy panel z tym samym katalogiem ustawień startuje **wyłączony** (brak autostartu), ustawienia 30/15 zachowane.
- Zwykły build: istniejące testy produkcyjnego panelu (sekcja „niedostępna w tej wersji”, odmowa z powodem, skróty replay nieaktywne bez `replay_released`) przeszły w `cargo test -p library-app` (146 pass).

Czego ten test **nie** obejmuje: prawdziwego okna systemowego aplikacji (minimalizacja systemowa), rejestracji skrótów w systemie, restartu procesu aplikacji (odpowiednik: nowy panel w tym samym procesie), otwarcia klipu w edytorze własnym — **NOT RUN** (brak sterownika UI aplikacji; nie ruszano projektów prywatnych).

### 1.2 Awarie na prawdziwych plikach (`failures_it`)

| Awaria | Zachowanie (zmierzone) | Wynik |
|--------|------------------------|-------|
| Uszkodzone bajty fragmentu 12 (ta sama nazwa, ten sam rozmiar) | zapis, który go potrzebuje: `failure = "fragment-changed: the bytes differ from what was verified"`, przyczyna `ExportFailed` (nie „niepełny bufor”), nic nie opublikowane, 0 przypięć; kolejny zapis zakresu bez fragmentu — obrazy 900…1499, 600, 0 przerw; jeden koder | PASS |
| Skasowany plik indeksu + uszkodzony `init.mp4` na dysku | sesja działa dalej (silnik używa własnej, zweryfikowanej kopii init), indeks zapisany ponownie, zapis 8 s obrazy 480…959 dokładnie; stop: 0 plików resztkowych | PASS |
| Odmowa zapisu (katalog wyjściowy pod zwykłym plikiem) | `failure` ustawione, brak ścieżki, 0 przypięć / aktywnych zapisów, biblioteka bez śmieci; następny zapis OK | PASS |
| Zamknięcie podczas zapisu (stop z łaską 300 ms) | eksport przerwany: `export-audio-timeout-or-cancelled`, 0 plików resztkowych, brak plików technicznych w bibliotece, liczba procesów `ffmpeg.exe` równa stanowi sprzed testu | PASS |

Wada znaleziona przez te testy i naprawiona: **uszkodzony fragment o niezmienionym rozmiarze nie był wykrywany** (eksport sprawdzał tylko rozmiar). Teraz obserwator zapisuje sumę FNV-1a bajtów zweryfikowanych przy przyjęciu fragmentu (`SegFile.hash`), a każdy podawany do FFmpeg fragment jest porównywany z nią przed użyciem. Po dodaniu sumy kontrolnej **nie powtórzono** w całości testów procesowych Task 050 ani testu panelu (§1.1, wykonany przed zmianą); po zmianie przeszły: koszt (2 przebiegi), test dymny, WGC, uszkodzony fragment, a po przeglądzie także `first_clip` (remux) i uszkodzony fragment (L-338).

Wcześniej (Task 049, nie powtarzane): awaria samego kodera i restart, brak miejsca przez kwotę, niemożliwy do usunięcia fragment, zamiatanie resztek.

### 1.3 Klipy otwierane niezależnie

Klip 30 s z testu kosztu (1920×1080@60, H.264 + 3×AAC 48 kHz): `ffprobe` (duration 30,000000, 4 strumienie), `ffmpeg -xerror -map 0 -f null -` kod 0, **VLC** (`-I dummy --ignore-config --vout=dummy --aout=dummy`, bez zapisu ustawień): wideo (D3D11VA) i audio (faad) zdekodowane do końca, kod 0, brak procesu po zakończeniu. Ostrzeżenia VLC: `elst box found`, `decoded zero sample` (pierwszy pakiet AAC — priming), błędy mieszania nakładek `dummy` vout (bez znaczenia). Test oglądu wizualnego i **edytor własny: NOT RUN**. Inne odtwarzacze (WMP, mpv, Resolve, Premiere): NOT RUN.

### 1.4 Własne okno WGC, obraz po obrazie (wynik osobny od syntetyki)

Źródło: `mf-capwin` (własne okno 640×360, numer obrazu w każdej klatce) uruchomione przez test, przejęte przez **istniejący łańcuch modelu źródła** (`start_own_test_window`: wybór → autoryzacja `OwnTestWindowsPolicy` → start; tożsamość PID + czas utworzenia + nonce). Nic innego nie jest przechwytywane. **Audio: trzy ścieżki syntetyczne (generowane, nie przechwytywane) — brak autoryzowanego wejścia audio.** Adapter testowy (`WindowSlots`) bierze dla każdego slotu najnowszy obraz okna i **odczytuje numer z tego samego obrazu**, który trafia do silnika; klip jest potem odczytany niezależnie (`video_facts`) i porównany **obraz po obrazie** z numerami zapisanymi dla slotów.

| | Klip 1 | Klip 2 |
|---|---|---|
| Żądanie | 30 s, T = 52,376 s od początku sesji (375 ms w fragmencie) | 30 s, 10 s później: T = 62,382 s (382 ms w fragmencie) |
| Zakres slotów | 1343…3142 (1800) | 1943…3742 (1800) |
| Numery okna | 1441…3240 | 2041…3840 |
| Odczytane z pliku | 1800 = zapisane dla slotów (porównanie obraz po obrazie) | 1800 = zapisane |
| Powtórzenia / pominięcia numerów okna | 3 / 3 | 2 / 2 |
| Wstecz | 0 | 0 |
| Czas do gotowości | 6,2 s | 6,2 s |

Początek klipu 2 jest o 600 slotów (10 s) po początku klipu 1; numeracja okna ciągła; jeden koder (`encoder_starts = 1`), 68 fragmentów przyjętych / 0 odrzuconych, 2 pliki w bibliotece, 0 resztek. Slotów bez nowego obrazu okna: 24 z 4115 (0,58 % całego przebiegu, w tym rozruch) — to powtórzenia obrazu przy okresowym opóźnieniu rysowania okna testowego, **nie jest** pomiarem straty nagrania gry i nie jest porównywane z limitem 0,5 % (limity 1080p60 pozostają otwarte). Jakość audio w tym teście nie była analizowana (ścieżki syntetyczne sprawdzone w Task 050).

## 2. Próba 8 h — automatyzacja (próba rzeczywista NOT RUN)

`replay-engine/tests/soak_it.rs`: prawdziwy silnik na generatorze, zapisy wg harmonogramu, każdy klip weryfikowany wg zamrożonej reguły (pierwszy i ostatni obraz obliczone z `T` i `X`, 0 przerw), strażnicy planu: twardy limit czasu, wolne miejsce ≥ 20 GB, bufor ≤ 1,25 × limit, jeden koder, brak odrzuconych fragmentów, 0 przypięć na końcu, 0 resztek. Dwa **różne** harmonogramy (jak wymagało polecenie): `Every` — zapis co 7 min (≈ **68 zapisów** w 8 h: 300 s + k·420 s ≤ 28 800 s ⇒ 68) i `Count` — **100 zapisów** rozłożonych równomiernie (co 288 s); co 10. zapis nakłada się na poprzedni (wydawany 1 s po nim), długości rotują 15/30/60/120/300 s. Czas: bez `MF_SOAK_FULL=<id decyzji>` odmowa dla przebiegu > 600 s; twardy limit 8 h 30 min dla każdego przebiegu. `scripts/run-replay-soak.ps1 -Mode Full` bez `-DecisionId` kończy się odmową (test negatywny: kod ≠ 0, katalog wyjściowy nie utworzony, nic nie uruchomione).

- Testy jednostkowe harmonogramu i strażników (5, zwykły przebieg): PASS. **12 mutantów KILLED** (po dodaniu testów brzegowych; 3 przeżyły w pierwszej serii: granica końca przebiegu, granica wolnego miejsca, rozstaw równomierny — dodano `the_edges_of_the_schedule_and_the_guards_are_exact`).
- **Test dymny** (135 s, historia 40 s, 1080p60, 4 zapisy co 25 s z nakładaniem zapisów 2 i 3): 4/4 klipów wg reguły (obrazy 2143…2742, 3075…4274, 1912…4311, 6673…7272), 0 przerw, gotowość 3,7–5,9 s, jeden koder, 0 resztek: PASS.
- **Nie zautomatyzowane** (lista zdarzeń planu 8 h): zmiana źródła co 2 h, zabicie kodera po 3 h, zabicie procesu aplikacji po 5 h, brak miejsca po 6 h, strażnik gier/pełnego ekranu — każde pokryte osobnym testem krótkim (Task 049/051) lub NOT RUN; skrypt tych zdarzeń nie wywołuje. Warunek A/B (30 min bez Instant Replay) — NOT RUN.
- Próbnik `scripts/sample-replay-cost.ps1` (CPU, pamięć, uchwyty, I/O, GPU 3D/Copy/Encode/Decode, VRAM — dla całego drzewa potomków procesu) jest tym samym narzędziem, którym zmierzono koszt (§3).

## 3. Koszt (generator 1080p60 H.264 NVENC 20 Mb/s, historia 60 s; maszyna: AC, Ultimate Performance, GPU NVIDIA RTX 3060 Laptop)

Próbnik zewnętrzny co ≈ 1 s; **aplikacja/worker** = proces testowy (generator + wątki silnika), **koder** = potomkowie (FFmpeg). Wartości CPU: % **jednego** rdzenia (w nawiasie % z 12 wątków logicznych). GPU: sumy dla drzewa procesów (liczniki `GPU Engine`), z kontrolą krzyżową `nvidia-smi dmon` (cały system).

| Scenariusz | App/worker CPU | Koder CPU | RAM app / koder | GPU Video Encode | GPU Copy | GPU 3D | VRAM | Zapis na dysk |
|---|---|---|---|---|---|---|---|---|
| Samo źródło (generator, bez nagrywania), 58 s | 1 % (0,1 %) | — | 19 MB / — | 0 | 0 | 0 | 0 | 0 |
| Buforowanie, 58 s | 2 % (0,2 %) | 19 % (1,6 %) | 20 MB / 198 MB | avg 37,8 %, max 41,6 % | avg 10,9 % | 0 | 146 MB | 2,42 MB/s |
| Buforowanie + 4 zapisy po 30 s co 25 s, 99 s | 3 % (0,2 %) | 27 % (2,2 %) | 21 MB / 209 MB (max 337) | avg 33,5 %, max 41,6 % | avg 9,3 % | 0 | 139 MB (max 146) | + ≈ 77 MB na klip |
| Nagranie ręczne (okno własne 1280×720@60, 8 Mb/s, **inny profil**), okres aktywny 55 s | worker+koder+okno: 7 % (0,6 %) | (razem) | — / 253 MB | avg 17,0 %, max 19,0 % | avg 5,6 % | avg 4,9 % | 137 MB | 1,0 MB/s (60,2 MB/60 s) |
| Okno własne samo (720p60, GDI, bez przechwytywania) | 2 % | — | 9 MB / — | 0 | 0 | 0 | 0 | 0 |

- **Kontrola krzyżowa `nvidia-smi dmon`** (cały system, bez procesów użytkownika w tle): kodowanie `enc` avg 38,7 % (max 42) przy buforowaniu i 33,9 % z zapisami; `sm` avg 17,3 % (czyli konwersja koloru w CUDA, której licznik 3D drzewa nie widzi), pamięć 147 MB.
- **Bajty zapisane na godzinę, a zajęte miejsce:** koder zapisuje bufor ≈ 2,58 MB/s (154,7 MB na 60 s) ⇒ ≈ 8,7 GiB/h zapisu (zużycie nośnika), przy zajętym miejscu ograniczonym historią: ≈ 155 MB dla 60 s (≈ 0,78 GB dla 5 min wg tej samej gęstości). Odczyt: koder pobiera 475 MB/s surowych klatek przez potok (nie dysk). Zapisy klipów dodają ≈ 77 MB na 30 s klipu (nośnik zapisu poza buforem).
- **Czas do gotowości klipu 30 s (zapisy co 25 s):** 5,2–8,0 s (poprzedni przebieg: 5,2–8,2 s); 4 procesy FFmpeg na zapis.
- **Utracone / powtórzone obrazy, kolejki:** generator nie traci obrazów (3588 slotów w 58 s); silnik: 0 odrzuconych fragmentów, jeden koder, 0 przypięć na końcu; liczby klatek zapisanych zgodne z liczbą slotów (3600 w 60 s). Kolejek wewnętrznych silnik nie eksponuje poza statystykami (granice stałe: potok jedna klatka na raz); nagranie ręczne: 3600/3600 klatek zapisanych, 1 powtórzona, 0 w kolejce, 0 strat źródła, kolejka maks. 1.
- **Anomalia 3D z Task 047** (silnik 3D procesu D ≈ 2 %): w Task 051 licznik 3D drzewa procesów kodera wynosi **0 %** we wszystkich fazach (buforowanie, zapisy); **nie odtworzono**. Pierwszy przebieg pomiaru dał „3D 487 %” — to **defekt przyrządu** (separatory tysięcy `N1` rozsunęły kolumny CSV), wykryty przez test negatywny analizatora (asercja liczby pól), przebieg unieważniony i powtórzony (`samples-run1-INVALID.csv`). Różnicy w stosunku do Task 047 nie wyjaśniono (inny potok: ciągły koder i eksport bez GPU).
- **Nie przeliczać użycia Video Encode na utratę FPS gry** (polecenie): pomiar dotyczy generatora, nie gry; wpływ na grę — NOT RUN.
- Nagranie ręczne ma **inny profil** (720p60, 8 Mb/s, przechwytywanie WGC okna) niż bufor (1080p60, 20 Mb/s, generator) — porównanie jakościowe, nie 1:1. Bufor w profilu 720p60 nie był mierzony (limit wywołań).
- Próbnik pierwszego przebiegu nagrania ręcznego liczył tylko bezpośrednie dzieci (koder jest wnukiem sterownika): przebieg unieważniony (`samples-run1-direct-children-only.csv`), próbnik poprawiony (wszyscy potomkowie), przebieg powtórzony. Wartości w tabeli pochodzą z powtórzenia.

## 4. Wady znalezione i naprawione w trakcie

1. Uszkodzony fragment o tym samym rozmiarze był akceptowany przez eksport (§1.2) — suma kontrolna.
2. Przyrząd kosztu: format `N` w próbniku (tysiące) psuł CSV; analizator nie sprawdzał liczby pól. Naprawione (`F`, asercja) i potwierdzone testem negatywnym na unieważnionym pliku.
3. Przyrząd kosztu: próbnik nie śledził wnuków (§3).
4. Harmonogram próby: nakładający się zapis przesuwał ostatnie zapisy poza siatkę; test oczekiwał innego — poprawiono test (wynik zamierzony: nakładający się zapis idzie 1 s za poprzednim). Trzy mutanty początkowo przeżywały — dodano testy brzegowe.
5. `common::work_dir` pisał do katalogu Task 050; teraz `MF_REPLAY_IT_TASK` (domyślnie `task051`).

(Wyniki niezależnego przeglądu kodu — §6.)

## 5. Ograniczenia, FAIL, BLOCKED, NOT RUN

- **FAIL:** brak w testach Task 051 (dwa przebiegi pomiaru kosztu unieważnione z powodu defektu przyrządu — nie są wynikami).
- **NOT RUN:** próba 8 h i warunek A/B; rzeczywiste okno systemowe aplikacji (minimalizacja), rejestracja skrótów w systemie i fizyczne naciśnięcie klawisza (sterownik zdarzeń ≠ klawisz); restart procesu aplikacji; edytor własny i inne odtwarzacze; ręczne nagrywanie w profilu 1080p60 i bufor w 720p60; audio z WGC / mikrofon / dźwięk systemu (brak autoryzacji); wpływ na grę; zmiana źródła na poziomie silnika; uszkodzony init przy **restarcie** sesji i brak miejsca przez kwotę (Task 049 pokrył kwotę); zdarzenia planu 8 h.
- **Czas do gotowości klipu 5-minutowego** nadal niewyjaśniony (L-332); w Task 051 mierzono klipy ≤ 40 s (3,7–8,0 s).
- **Licznik wywołań FFmpeg/ffprobe: ≈ 143 przy limicie 120** (szczegóły §7); **rezerwa 30 % (156) wykorzystana jednorazowo**, bez jej przekroczenia (L-340).
- Wynik syntetyczny i okno własne nie rozstrzygają wydajności w grze (limity 1080p60: strata ≤ 0,5 %, cel 0,25 % — bez zmian).

## 6. Niezależny przegląd kodu (`/code-review medium`, 8 uwag)

| Uwaga | Ocena | Działanie |
|---|---|---|
| Suma kontrolna sprawdzana tylko w ścieżce `Exact`; ścieżka remux (`WholeFragments`, diagnostyczna) czyta fragmenty bez sprawdzenia | **ważna, słuszna** | sprawdzenie dodane również w remux; `first_clip` (remux) PASS po zmianie; remux **nie był** testowany na uszkodzonym fragmencie (NOT RUN) |
| `hash == 0` jako „nie sprawdzaj” | słuszna (drobna) | `Option<u64>`; `Some(0)` jest sprawdzane |
| Suma liczona pod wspólnym zamkiem obserwatora | słuszna (drobna) | liczona zaraz po odczycie pliku, przed zamkiem |
| Fragmenty graniczne (`Cut`) rzekomo bez sprawdzenia | **niesłuszna** | źródła graniczne mają sumę (`exact.rs`, wejście „boundary”); ponownie czytany plik granicy to wyjście własnego kodera, nie fragment bufora |
| Próbnik: dwa `Get-Counter` na pętlę (okres ≈ 2–3 s, nie 1 s), pętla po liczbie iteracji | słuszna (drobna) | jedno wywołanie obu liczników, pętla do terminu. **Pomiary w §3 wykonano wersją sprzed poprawki: rzeczywisty okres próbkowania ≈ 2,3 s** (liczone z `t_ms`; średnie CPU/I/O liczone z różnic liczników, GPU — średnie z ok. 26 próbek na 58 s) |
| `Set-Content` bez `-LiteralPath` w próbniku | słuszna (drobna) | poprawione |
| Domyślny cel `engine` uruchamia także `soak_it` i `cost_it` | słuszna (drobna) | cele `-Target cost` i `-Target soak`; domyślny `engine` bez nich |
| Test panelu: `outcomes[0]` bez sprawdzenia liczby zdarzeń | słuszna (drobna) | asercja liczby zdarzeń z komunikatem przed indeksowaniem |

Dodatkowo `clippy -D warnings` dla całego obszaru roboczego: jeden błąd (`manual_is_multiple_of`) w nowym teście — poprawiony, mutanty harmonogramu powtórzone (12/12 KILLED).

## 7. Budżet i dowody

- Budżet (księga `task051`, poza Gitem): `work` ≈ 3 000 s z 9 000 s przy zamknięciu dokumentacji; `final` — bramki końcowe (wg księgi); rezerwa D-302 nie użyta dla czasu.
- **Wywołania FFmpeg/ffprobe: ≈ 143 przy limicie 120** (133 w dziennikach testów — z czego 18 w unieważnionym przebiegu kosztu i 12 w powtórzeniu po przeglądzie — plus ≈ 10 ręcznych: ffprobe/ffmpeg otwarcia klipu i dwa nagrania ręczne). Przekroczenie mieści się w jednorazowej rezerwie 30 % (156) — L-340.
- Dowody (poza Gitem): `perf-results/task051/` — `it/*/calls.log`, `cost/` (próbki CSV, `phases.csv`, `aggregate.py`, dmon), `manual/`, `open/` (VLC), `mutants/results.json`, `soak-smoke/`, `wgc/`, `plan.md`, `resume/RESUME.md`. Migawki: `chk-task051-start-20261220` (początek, baza commit 45), `chk-task051-end-20261220` (koniec).
- Pliki repozytorium: `crates/replay-engine` (`session.rs`, `exact.rs`, `export.rs`, `isobmff.rs` — suma kontrolna fragmentu; nowe testy `failures_it`, `cost_it`, `soak_it`; `common`), `crates/library-app/src/replay_ui.rs` (test panelu na prawdziwym silniku), `crates/capture-win` (dev-zależności, test `wgc_replay_it`), `scripts/` (`test-replay-engine.ps1` cele `app|soak|wgc|cost`, `run-replay-soak.ps1`, `sample-replay-cost.ps1`), `Cargo.lock`, dokumentacja.

## 8. Co dalej (nie rozpoczynać bez polecenia)

Kolejne kroki wymagają osobnej decyzji: adapter produkcyjny WGC → silnik (dziś tylko adapter testowy w teście), próba 8 h (`scripts/run-replay-soak.ps1 -Mode Full -DecisionId …`), wyjaśnienie czasu do gotowości klipu 5-min (L-332), autoryzacja audio (mikrofon/system), decyzja o zdjęciu blokady wydania.
