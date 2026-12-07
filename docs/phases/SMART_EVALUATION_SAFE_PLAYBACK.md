# Task 022 — Smart Rendering Final Evaluation, Safe Playback & Validation Efficiency

> Raport fazy. Status: **zamknięty i opublikowany** jako commit 19 `a3d701c` (`fix(media): harden exact seeking and smart render verification`); wyniki poniżej są historyczne (stan na dzień Task 022). Poprzednik: [SAFE_SMART_RENDERING.md](SAFE_SMART_RENDERING.md) (Task 021).
> Smart rendering **nie jest funkcją produktu** (D-120, D-125). Nie zmieniono zapisu szybkiego ani dokładnego, nie dodano opcji w interfejsie.
> Statusy wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A. Wszystkie liczby pochodzą z plików wyników w `perf-results/task022/official/` (katalog ignorowany przez Git; dane prywatnych kopii nie są publikowane).

## 1. Stan początkowy i uzgodnienia (punkt A)

* `main` = `origin/main` = `4abeb61` (commit 18), migawka startowa `chk-task022-start-20261207`.
* **Status raportu Task 021** w `SAFE_SMART_RENDERING.md` był nieaktualny („w toku”) — poprawiony na „zamknięty; wyniki historyczne”.
* **13 vs 14 kontroli poziomu plikowego (uzgodnione z surowego wyniku `neg-v2-g1-filelevel.json`):** plik zawiera 19 przypadków = **14 `NEG-*`** + 4 `E1-*` + 1 `S1`. Spośród 14 przypadków `NEG-*` **13 było skutecznych**, a jeden (`NEG-nothing-measured-is-a-FAIL`) miał źle zbudowane dane i został poprawiony oraz powtórzony jako kontrola logiczna (`neg-v2-g3-logic`, 6/6). „13/13” z raportu Task 021 oznaczało więc 13 skutecznych z 14 uruchomionych; wcześniejsze FAIL (Q-07, S2, F2, F4, SMART-AUD-R) pozostają zapisane bez zmian.
* Budżet Task 022: jedna pula 7 200 s (`perf-results/task022/budget/`), wszystkie kategorie; rozliczone także szacunki (oznaczone `estimated`) i nieudane/odrzucone przebiegi.

## 2. Przebieg pracy i generacje

| Generacja | Powód | Wynik |
|---|---|---|
| `task022-final-g1` | pierwsza zamrożona | seek 8/8 PASS, VERIFY-NEG 38/38, odzyskiwanie: **P4 FAIL** (wada sterownika testowego: atrapy walidatora bez modułów pomocniczych, więc plomba nie była osiągana) |
| `task022-final-g2` | poprawka wyłącznie skryptu `task022-smart-recovery.py` (binaria bajt w bajt identyczne z g1) | odzyskiwanie/publikacja 14/14 PASS; synteza PASS; **R03: walidator odrzucił wynik** (zob. §6) |
| `task022-final-g3` | poprawka walidatora (szum kodeka obok sygnału w cichym oknie) + 2 nowe kontrole ujemne (binaria identyczne z g1/g2) | wszystkie oficjalne przebiegi poniżej wykonane **na g3** |
| `task022-final-g4` | zmiany po g3 wyłącznie niefunkcjonalne: `cargo fmt` (formatowanie) i jedno usunięcie zbędnego `&` wskazane przez clippy (`mf-play`, `-D warnings`); po nich binaria **nie są bajt w bajt identyczne** z g3 (przebudowa) | tylko test końcowy CLI (opublikowany wynik po walidacji PASS); **pozostałe scenariusze NOT RUN na g4** — oficjalne wyniki w tym raporcie pochodzą z g3 |

Pierwszy przebieg `quality.ps1 -Mode full -Strict` (401 s) zakończył się **FAIL**: Q-05 (rustfmt) i Q-06 (clippy `needless_borrows_for_generic_args` w `mf-play`) — naprawione (g4), potem bramka powtórzona (wynik w §11).

Przebiegi g1/g2 zachowane jako wyniki historyczne (łącznie z FAIL P4 i odrzuceniem R03). Zamrożone skrypty i generacje Task 020/021 nietknięte (`freeze-measurement.ps1 -Action Check` PASS). Jeden przebieg (podwójne uruchomienie sterownika syntetycznego, kolizja katalogów) został odrzucony i rozliczony w budżecie (300 s, szacunek).

## 3. P0-B — L-150: dokładny seek na materiale z intra-refresh

**Przyczyna (ustalona w granicach dowodu).** Dekoder Media Foundation (Source Reader) po seeku w strumieniu H.264 z odświeżaniem stopniowym (punkty odzyskiwania SEI zamiast obrazów IDR) dostarcza niedokończone klatki, niezależnie od długości kroku wstecz (w Task 021: 6/240 seeków błędnych dla 0, 2500 ms i polityki produktu). Nie zmieniono silnika po cichu.

**Rozwiązanie ograniczone i jawne.**
* `edit_core::gop` rozpoznaje klasę dokładnego seeku (`ExactSeekClass`, w tym parser SEI punktów odzyskiwania).
* Dla klasy „odświeżanie stopniowe” odtwarzacz stosuje **dekodowanie sekwencyjne od klatki 0** w granicy `SEQUENTIAL_EXACT_MAX_HNS` = 30 s od początku (bez nowej pamięci podręcznej, ograniczone w czasie); dalej `SeekOutcome::ExactUnavailable` — **żadna klatka nie jest pokazywana jako dokładna**, UI wyświetla komunikat (`seek_notice`, kolor ostrzeżenia).
* Zwykłe odtwarzanie i podgląd nie są ograniczone; materiał z IDR/zamknięty GOP nie zmienia ścieżki.

**Wyniki (g1, `mf-play` zamrożony, `task022-seek-regression.py`):**

| Id | Kryterium | Status |
|---|---|---|
| SEEK-INTRA-R I1 | 0 błędnych dokładnych seeków sekwencyjnych (intra-refresh 12 s) | PASS (0) |
| I2 | 0 błędnych w całym zakresie ≤ 30 s | PASS (0) |
| I3 | poza granicą 30 s: tylko `ExactUnavailable`, nigdy błędna klatka | PASS (3 cele odmówione, 0 błędnych) |
| I4 | kontrola ujemna: wymuszone dawne zachowanie daje błędy | PASS (10 błędnych — kontrola skuteczna) |
| SEEK-SAFE-R2 S1–S3 | zamknięty IDR / otwarty GOP / fragmentowany, pliki 12 s i 45 s: 0 błędnych | PASS ×3 |
| S4 | kontrola ujemna: preroll wymuszony do 0 daje błąd | PASS (1) |

**SEEK-EDITOR-R (prawdziwe nagrania w oknie edytora, g3, 20 seeków/serię, `mf-library --editor-selftest`, kolejność naprzemienna A B A B):**

| Kopia | Wariant | p50 [ms] | p95 [ms] | max [ms] | odmowy / przekroczenia |
|---|---|---|---|---|---|
| R04 | polityka bieżąca (2 serie) | 465 / 469 | 1153 / 1159 | 1291 / 1167 | 0 / 0 |
| R04 | stały preroll 2500 ms (2 serie) | 885 / 890 | 1507 / 1514 | 1514 / 1521 | 0 / 0 |
| R03 | polityka bieżąca | 30 | 105 | 108 | 0 / 0 |
| R03 | stały preroll 2500 ms | 248 | 285 | 286 | 0 / 0 |

Status SEEK-EDITOR-R: **PASS** (wszystkie 6 serii). Wolny seek R04 (L-142) skrócony w oknie edytora ≈ 1,9× (p50) względem prerollu 2500 ms; p95 ≈ 1,15 s pozostaje wartością z obserwacji, bez obietnicy. PLY-03R: zwykłe odtwarzanie bez zmian (bez regresji w regresji seeków).

## 4. P0-C — walidator v2.1 (`scripts/task022-verify.py`)

Nowy plik; skrypty Task 020/021 nietknięte. Obejmuje: L-151 (zakresy krótkie, cisza cyfrowa), wszystkie 11 pozycji L-154, dowód związany z operacją, wykrywanie zmian i zapis atomowy.

| Pozycja L-154 | Rozwiązanie w v2.1 / CLI | Kontrola |
|---|---|---|
| (a) `.work-*` po zabiciu procesu | marker `owner.json` (pid + czas startu); `recover_stale` przy starcie usuwa wyłącznie własne martwe foldery | K1–K6 PASS |
| (b) kontrola E1 przechodzi pozornie / brak kontroli pozytywnej | kontrola pozytywna uruchamiana pierwsza; jej brak PASS ⇒ BLOCKED (nie „wszystkie skuteczne”) | VERIFY-NEG-R |
| (b) kontrole audio bez numeru ścieżki | każda kontrola audio jest per ścieżka (`A2 track k`, `A4 track k`) i porównuje numer/tożsamość | przypadki ścieżek 1/2 |
| (b) PPS `transform_8x8` bez `more_rbsp_data` | parser PPS z rzeczywistym `more_rbsp_data` | LOGIC-pps |
| (b) `T21_ONLY_LOGIC` nie raportuje pominięć | flaga usunięta w v2.1 (0 wystąpień w nowych skryptach) | — |
| (b) brak `au_packet_mismatch` → `KeyError` | brak pola = FAIL kontroli S1; wyjątek ogólny = FAIL `X0` | LOGIC / obcięte pliki |
| (c) sterownik: `TimeoutExpired`/wyjątek bez `finally` | `try/finally` w `task022-smart-official.py`, prywatne kopie robocze usuwane | oficjalne przebiegi R01/R03 |
| (c) brak porównania liczby wierszy seeków MF | liczba wierszy i dostarczona klatka porównywane z celem (`bad`) | 38–40 seeków/przypadek |
| (d) D11 liczy wystąpienia tekstu | nie używam D11 jako dowodu; zastępuje go zestaw kontroli ujemnych wykonywanych naprawdę | VERIFY-NEG-R |

Dodatkowo (uwagi koordynatora, punkt C zadania): dowód związany z operacją (`op_id`, SHA-256 źródła i wyniku przed i po, skrót planu, wersja i skrót skryptu oraz modułów pomocniczych, pełny zbiór wymaganych kontroli: 14 stałych + 3 na ścieżkę); zapis atomowy (`mkstemp` + `fsync` + `replace`) i plik `.seal` dla Rust; dekodowanie WSZYSTKICH wymaganych strumieni wyniku (obraz + każda ścieżka audio), błąd dekodera = FAIL; łączenia sprawdzane treścią (framemd5), cisza cyfrowa i niepewne okna (INCONCLUSIVE / QUIET_UNRESOLVED) nie liczą się jako pomiar; w publicznych dokumentach brak prywatnych nazw, ścieżek i skrótów. Kontrole: E1-* (7 przypadków), NEG-* i LOGIC-*.

**L-151.** Liczba wymaganych okien = min(3, okna informacyjne); ścieżka cicha w źródle przechodzi wyłącznie, gdy wynik jest dokładnie cichy, ma tę samą długość i tożsamość. Zakres 1,1 s (S-short-1.1s) i R01 z dwiema cyfrowo cichymi ścieżkami: **PASS** w v2.1 (w v2: FAIL — L-151 zachowany jako historia).

**VERIFY-NEG-R (g3, `verify-neg-g3.json`): PASS — kontrola pozytywna PASS jako pierwsza, 40 przypadków, wszystkie skuteczne, 0 BLOCKED, 187 s.** Zawiera m.in. usuniętą/zdublowaną/zamienioną klatkę, powielone/zamienione PTS, przesunięcie obrazu, uszkodzony ładunek, obcięcie, różny późniejszy SPS, utratę/zamianę ścieżek audio, przesunięcia 5/22/23 ms, przesunięcie tylko ścieżki 2, utratę sygnału w krótkim fragmencie, szum w ścieżce cichej, szum w środku ścieżki cichej (nowy), skrócenie ścieżki cichej, E1-* oraz przypadki logiczne (m.in. reguła dozwolonego rozlewu kodeka — nowa).

## 5. P0-D — kontrakt publikacji CLI (`mf-smartrender`)

Plan → praca w `.work-<id>` → zamknięty kandydat → wymagana walidacja → wynik zweryfikowany albo odmowa → publikacja. Kandydat jest artefaktem roboczym (`candidate.work`); publikacja `fs::hard_link` bez nadpisywania (numer przy kolizji nazwy); narzędzia przypięte (`HelperTools::verify`, `FFPROBE_SHA256`), procesy w Job Object (`proc_job::spawn_in_job`/`run_helper`, kill-on-close, limity czasu, 8 MiB ogona stderr); walidator zewnętrzny jest tylko laboratoryjny — aplikacja nie wymaga Pythona (brak walidatora = odmowa, kod 4, nic nie opublikowano).

**SMART-RECOVERY-R / SMART-PUBLISH-R (g3): PASS 14/14.** K1–K5 zabicie w etapach encode/copy/mux/validate/prepublish; K6 zabicie przy działającym walidatorze (brak procesów po operacji, jeden folder usunięty przy odzyskiwaniu); P1 normalna publikacja (skrót = raport, 23 kontrole); P2 anulowanie (kod 3); P3 odrzucający walidator (4); P4 sfałszowana plomba (4); P5 kandydat zmieniony po walidacji (4); P6 źródło zmienione w trakcie (4); P7 brak walidatora (4); P8 istniejący plik nienaruszony. Oryginały i kopie R01–R05 nie były usuwane.

## 6. P1-E i F — koszt weryfikacji oraz ocena końcowa (SMART-COST-R, SMART-REAL-R2)

Walidacja v2.1: 4 niezależne dekodowania w ograniczonej puli (3 wątki), cache skanu źródła (klucz: SHA-256 treści + wersja analizy), te same kontrole (14 + 3 na ścieżkę).

| Przypadek (g3) | Zakres | v2 [s] | v2.1 zimny [s] | v2.1 ciepły [s] | Przyspieszenie (zimny) |
|---|---|---|---|---|---|
| Syntetyczny B-frames, zamknięty GOP | 25,5 s | 36,3 | 9,2 | 8,2 | 3,9× |
| Syntetyczny 3 ścieżki | 25,5 s | 37,7 (FAIL w v2: L-151) | 9,5 | 8,4 | 4,0× |
| Syntetyczny krótki | 1,1 s | 4,0 (FAIL w v2) | 3,0 | 1,9 | 1,4× |
| R01 | 72,6 s | 131,8 (FAIL w v2) | 30,0 | 26,6 | 4,4× |
| R03 | 75,5 s | 66,3 | 17,2 | 16,4 | 3,9× |

**Cel ≥ 2× na zakresach długich: PASS (3,9–4,4×).** Zakres krótki: 1,4× — wąskie gardło to stały koszt uruchomienia ffmpeg/ffprobe (nie obniżono liczby kontroli). Odmienne wyniki v2 są zachowane jako dane (v2 pozostaje zamrożony).

**Praktyczne wyniki zapisu (g3; zapis smart vs dokładny; kolejność naprzemienna smart-first/exact-first; ten sam zakres):**

| Przypadek | Rozmiar smart / dokładny | Oszczędność | Kopiowane / kodowane klatki | Czas zapisu smart | Walidacja v2.1 | Całość smart | Zapis dokładny | Całość smart / dokładny | Szczytowy WS (dolna granica) smart / dokładny |
|---|---|---|---|---|---|---|---|---|---|
| R01 (3 ścieżki, 2 cyfrowo ciche) | 89,5 / 151,2 MB | **40,8 %** | 4000 / 353 | 13,0 s | 30,6 s | 43,6 s | 28,6 s | **1,53×** | 649 / 408 MiB |
| R03 | 26,9 / 45,3 MB | **40,7 %** | 2100 / 163 | 9,5 s | 17,9 s | 27,4 s | 14,8 s | **1,86×** | 612 / 403 MiB |
| Syntetyczny B-frames (zamknięty GOP) | 56,5 / 52,5 MB | −7,6 % (większy) | 600 / 164 | 9,3 s | 9,4 s | 18,7 s | 8,5 s | 2,20× | 477 / 403 MiB |
| Syntetyczny 3 ścieżki | 56,8 / 52,8 MB | −7,7 % (większy) | 600 / 164 | 8,9 s | 9,7 s | 18,6 s | 8,6 s | 2,15× | 477 / 409 MiB |
| Zakres 1,1 s | 5,0 / 2,8 MB | −75,7 % (większy) | 0 / 33 | 3,4 s | 3,1 s | 6,5 s | 3,2 s | 2,03× | 225 / 67 MiB |

(Wszystkie wiersze z przebiegów g3: `smart-synth-g3.json`, `smart-real-g3.json`.) Jakość obrazu: **PSNR segmentu ≥ 45 dB i każda klatka ≥ 38 dB — PASS** (najgorsza klatka R01 49,3 dB, R03 52,5 dB; synteza 46,2 dB). Synchronizacja audio: kontrole A1–A4 PASS dla wszystkich ścieżek, także cyfrowo cichych. Seek przez łączenia (`mf-seekprobe`, 38–40 seeków): 0 błędnych.

**Cel badawczy** (długie zakresy: oszczędność ≥ 30 % rozmiaru przy całości ≤ 125 % zapisu dokładnego): oszczędność **spełniona** (≈ 41 %), czas **niespełniony** (1,5× i 1,9×). Źródłem jest koszt pełnej walidacji (≈ 70 % całości); sam zapis smart jest szybszy od dokładnego (13,0 vs 28,6 s; 9,5 vs 14,8 s). Historyczne G1/G-size zachowane. Przypadki, w których smart jest większy niż dokładny (krótki zakres, zakodowany materiał o niskim bitrate), nie spełniają „nie większy niż źródło/dokładny” — plan nie zaleca ich ścieżki.

### R03 — odrzucenie w g2 (zachowane) i poprawka v2.1
W g2 walidator odrzucił wynik R03 (kontrola `A2 track 1`: `SILENT_BROKEN=1`) i nic nie opublikował — poprawna odmowa. Diagnoza z pomiaru ścieżka po ścieżce: w oknie cichym źródła tuż obok sygnału (początek/koniec) AAC rozlewa szum kwantyzacji na kilkadziesiąt ms; reszta okna była dokładnie cicha. Zmiana (g3): pierwsze/ostatnie 50 ms cichego okna nie jest oceniane **wyłącznie** gdy źródło ma sygnał tuż poza oknem po tej stronie (również przez granicę sąsiedniego odcinka); szum w środku okna lub przy krawędzi bez sygnału nadal = SILENT_BROKEN. Nowe kontrole: `NEG-audio-noise-burst-inside-the-silent-track`, `LOGIC-silent-window-codec-spill-rule`. Zmiana kryterium po obejrzeniu wyniku jest zapisana jawnie (nowa generacja g3, wszystkie oficjalne przebiegi powtórzone na g3; g2 zachowane).

## 7. Niezależny przegląd kodu
Przed zamrożeniem g1 wykonano przegląd niezależny (subagent): poprawiono — nieaktualny stan serii seeków (`seek_refused_target_s` + dopasowanie celu), seria bez możliwości FAIL (`timed_out`), dopasowanie `startswith` wymaganych kontroli (teraz równość), niedokończona pętla `seek_list` (limit 30 s i EndOfStream), kanoniczne ścieżki `\\?\` i bezwzględne ścieżki walidatora, wiązanie skrótu modułów pomocniczych walidatora, niepoprawne `MF_EDITOR_SEEKS`, `__pycache__` w `.gitignore`. Po przeglądzie jedyna zmiana kodu walidatora to poprawka z §6 (z kontrolami).

## 8. P2 i pozycje NOT RUN

| Pozycja | Status |
|---|---|
| L-148 (diagnostyka seeków) | NOT RUN (budżet; priorytet P2) |
| ABOUT-KEY-R (F1/Esc w oknie) | NOT RUN |
| MEM-DIAG-R | NOT RUN |
| HEVC/AV1/HDR/Main10/VFR | N/A (poza zakresem; plan je odrzuca) |

## 9. Rekomendacja dla smart renderingu: **B**
Moduł jest poprawny i bezpieczny w testach (walidator niezależny z 40 skutecznymi kontrolami ujemnymi, kontrakt publikacji i odzyskiwanie PASS, jakość i synchronizacja PASS, 0 błędnych seeków przez łączenia), ale **nadal zbyt kosztowny i ograniczony**: całość 1,5–1,9× zapisu dokładnego (cel ≤ 1,25× niespełniony), brak oszczędności dla krótkich zakresów i materiału o niskim bitrate, pełna walidacja wymaga zewnętrznego Pythona i ffmpeg. Pozostaje **eksperymentalnym CLI** (`mf-smartrender`), bez opcji w UI, bez zmiany zapisu szybkiego/dokładnego. Kierunek na przyszłe osobne zadanie: tańsza (próbkowana, ale równie rygorystyczna) walidacja w Rust, aby zbliżyć się do ≤ 125 %.

## 10. Jedna zweryfikowana komenda demonstracyjna
`pwsh -File scripts/launch-editor-demo.ps1` (okno z danymi syntetycznymi; `-SelfCheck` = test uruchomienia). Eksperymentalne CLI wyłącznie laboratoryjnie: `mf-smartrender --ffmpeg-dir <ffmpeg> --src <plik> --ranges 3500-17250,22100-33800 --experimental-dir <katalog> --validator-python <python> --validator-script scripts/task022-verify.py` (zweryfikowane w g3: opublikowany wynik, 23 kontrole PASS).

## 11. Bramki, generacje, budżet
* `quality.ps1 -Mode full -Strict -CommitDelta 1` (po naprawie fmt/clippy): **PASS 18/18** (0 FAIL, 2 N/A); pierwszy przebieg FAIL zachowany (§2). Binaria `target/release` po bramce bajt w bajt identyczne z `task022-final-g4`.
* `test-gates.ps1 -CommitDelta 1`: **PASS** (exit 0, 962 s); `test-publication.ps1`: **PASS** (exit 0, 108 s); `check-docs.ps1 -Mode All -CommitDelta 1`: PASS 8/8; `check-no-workflows.ps1`: PASS; `freeze-measurement.ps1 -Action Check`: PASS (245 artefaktów, 55 generacji).
* Testy modułu `smart-render`: 6 PASS (plomba 15 przypadków, publikacja bez nadpisania, odzyskiwanie własnych folderów, SHA-256).
* Budżet: jedna pula 7 200 s; łącznie zużyto ≈ 6 700 s przed publikacją (w tym ≈ 1 900 s szacunków dla niezaksięgowanych przebiegów deweloperskich i przebiegu odrzuconego); publikacja (migawka, Authorize, commit, push) zaplanowana w pozostałych ≈ 500 s. Przekroczenia nie zgłoszono; dokładne rozliczenie w `perf-results/task022/budget/ledger.jsonl` i w zewnętrznym rekordzie dowodów po publikacji.
* Oficjalne wyniki: g3 (scenariusze), g4 (końcowa kompilacja; test końcowy CLI). Przebiegi po zamrożeniu g4 nie zmieniają wyników — zapisane poza drzewem (rekord zewnętrzny).

