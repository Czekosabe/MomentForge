# Phase 03-A2 — Playback Accuracy, Real-World Audio & HEVC Integration (Task 012)

**Status:** w toku (Task 012, lokalnie, **niepublikowane**; commit/publikacja wyłącznie po przeglądzie koordynatora i zgodzie właściciela).
Część A (rozliczenie dowodów Task 011, publikacja Task 011, GitHub About) jest wykonana — zob. [Phase 03-A, rozliczenie](PHASE_03_A_MEDIA_PLAYER_AUDIO.md).

> Zasada: kryteria poniżej zarejestrowano **przed** pomiarem (narzędzie `mf-playtool` drukuje je w wyniku; wartości progowe są stałymi w kodzie, zamrożonymi razem z buildem i manifestem). Kryteria nie są zmieniane po obejrzeniu wyników. Wyniki surowe leżą lokalnie (`perf-results/task012/`, poza Git).

## 1. Zakres i zgody (Task 012)

Zgody właściciela: commit/push wyłącznie Task 011 (wykonane); GitHub About (wykonane); materiał syntetyczny i okna, pomiary do 20 min; niesłyszalny punkt końcowy audio (tryb współdzielony, cyfrowa cisza); ponowny odczyt/dekodowanie ≤ 5 klipów z biblioteki GG wraz z lokalną referencją FFmpeg/ffprobe (osobne 10 min); do 30 min pomiarów backendu HEVC — **zgoda na zależność HEVC wymaga osobnego pytania z konkretnym wariantem**. Brak zgody: nowe narzędzia, biblioteki natywne, zrzuty okien, rozszerzenie zakresu, mikrofon, gry, moduł przechwytywania, słyszalny dźwięk prywatny.

## 2. Zmiana zależności poza Task 011 (udokumentowana)

`pin-project-lite` 0.2.18 → 0.2.19 (wycofana wersja yanked; zgoda właściciela; zmiana wyłącznie tego pakietu w `Cargo.lock`). Szczegóły: [DEPENDENCIES.md](../DEPENDENCIES.md), [KNOWN_ISSUES L-68](../KNOWN_ISSUES.md).

## 3. Część B — semantyka seek (PLY-03R)

### 3.1 Projekt

Moduł `crates/player/src/seek.rs` (czysty, bez `unsafe`, niezależny od backendu) definiuje trzy tryby:

| Tryb | Co dostarcza | Zastosowanie |
|---|---|---|
| `Fast` | pierwszą klatkę dostarczoną przez backend po ustawieniu pozycji (zwykle punkt dostępu przed celem); **rzeczywisty PTS jest raportowany** | przewijanie |
| `ExactAtOrAfter` | pierwszą klatkę o PTS **nie wcześniejszym** niż cel; gdy takiej nie ma — **żadnej** klatki (`NoFrameAtOrAfter`), nigdy wcześniejszej „po cichu” | granica cięcia (początek fragmentu) |
| `ExactInEffect` | ostatnią klatkę o PTS **nie późniejszym** niż cel (klatka widoczna w tej chwili); przed pierwszą klatką — pierwsza klatka z jawnym `BeforeFirstFrame` | edytor: „co widać w chwili t” |

* Selektor (`SeekSelector`) widzi wyłącznie PTS w kolejności prezentacji; **nie używa nominalnej liczby klatek**, więc VFR/nieregularne odstępy działają. Trzyma co najwyżej **jedną** klatkę (pamięć ograniczona); klatki przed celem są odrzucane w wątku dekodera.
* Tolerancja porównań: 1 µs (`EXACT_TOLERANCE_HNS` = 10 jednostek 100 ns) — podstawy czasu kontenerów (np. 1/90000 s) nie dzielą 100 ns.
* `SeekReport` zwraca: cel, tryb, PTS dostarczonej klatki, klasę wyniku (`Exact`/`Satisfied`/`Landed`/`BeforeFirstFrame`/`NoFrameAtOrAfter`/`InEffectAtEnd`), liczbę pominiętych klatek i czas od żądania.
* Przestarzałe klatki: nowe żądanie podnosi generację; wątek dekodera porzuca stary seek (`seeks_cancelled`), a prezenter odrzuca klatki starszej generacji (`Stale`).
* API `Session::seek_mode` (bez marginesu 100 ms na końcu — cel za ostatnią klatką dostaje uczciwą odpowiedź), `Session::seek_report`; dotychczasowe `Session::seek(t, accurate)` zachowuje zachowanie i kryterium PLY-03 (przycięcie do `duration − 100 ms`).
* DTS/B-klatki/open GOP: backend dostarcza klatki w kolejności prezentacji (Media Foundation reorderuje); selektor zakłada kolejność prezentacji. Zgodność z niezależną referencją (inny demuxer) sprawdza PLY-03R.

### 3.2 Materiał i referencja

Skrypt `scripts/make-task012-media.ps1` (syntetyczny, deterministyczny; 1280×720, H.264 + 1 ścieżka AAC, 12 s; pasek z **indeksem klatki w kolejności prezentacji**): CFR 30 fps GOP 30 (indeks na końcu pliku), ten sam z indeksem na początku, CFR 60 fps GOP 240 (B=3), GOP 5, open GOP z 4 B-klatkami, VFR (jitter 4 ms + postój 700 ms, skala czasu 1/90000), przesunięcie wideo 400 ms. Referencja: `scripts/make-task012-seek-reference.ps1` — PTS pakietów wideo odczytane **lokalnym ffprobe LGPL** (`tools/ffmpeg-lgpl`; inny demuxer niż Media Foundation), bez dekodowania i bez odtwarzania.

### 3.3 Kryteria zarejestrowane przed pomiarem (PLY-03R)

<!-- T12-CRITERIA-BEGIN -->
1. Referencja = PTS pakietów wideo z ffprobe; tożsamość klatki = indeks z paska w obrazie.
2. 7 plików (lista wyżej); cele na plik: na klatce, ±1 ms wokół niej, między klatkami, 0, przed pierwszą klatką, ostatnia klatka, 1 ms po ostatniej, czas trwania, 75 %; trzy kolejności (rosnąco, malejąco, ustalona pseudolosowa).
3. `ExactAtOrAfter`: dostarczona klatka = pierwsza o PTS ≥ cel (|Δ| ≤ 2 µs względem referencji; 2 µs = zaokrąglenie referencji w µs); gdy brak — żadna klatka, koniec strumienia i raport `NoFrameAtOrAfter`.
4. `ExactInEffect`: ostatnia klatka o PTS ≤ cel (lub pierwsza przed początkiem), |Δ| ≤ 2 µs.
5. Indeks z paska dostarczonej klatki = indeks referencyjny (czytelny w ≥ 99 % seeków).
6. `Fast`: klatka dostarczona, a PTS z raportu = PTS prezentowanej; odchylenie od celu **raportowane** (p05/p50/p95/min/max), nie oceniane.
7. Szybkie seeki (12 żądań co 3 ms, 20 rund na plik): pierwsza klatka po ostatnim żądaniu = klatka ostatniego żądania.
8. Czas od żądania do pierwszej klatki (seeki dokładne): p95 ≤ 1000 ms, max ≤ 2000 ms.
9. Zasoby ograniczone: po 20 seekach rozgrzewkowych 300 seeków dokładnych dodaje ≤ 64 MiB pamięci prywatnej i ≤ 10 uchwytów.
<!-- T12-CRITERIA-END -->

Dotychczasowe kryterium PLY-03 (dokładny seek do klatki, `id = round(t·60)`) pozostaje bez zmian i nadal jest sprawdzane.

### 3.4 Wyniki (przebieg oficjalny 1, zamrożony build, manifest `task012-official`)

**PLY-03R: PASS** (Media Foundation, 7 plików syntetycznych, 3 kolejności): 1824 seeki dokładne, **0 niezgodności** z referencją `ffprobe`; indeks z paska odczytany w 1782 z 1782 seeków; czas do pierwszej klatki (seeki dokładne) **p50 166,5 / p95 439,7 / max 649,3 ms**; szybkie seeki (12 żądań co 3 ms × 20 rund × 7 plików): 0 rund z klatką starszego żądania; `Fast`: 912 seeków, w każdym raport zgodny z prezentowaną klatką, odchylenie od celu (raportowane): min −4000, p05 −2508, p50 −467, p95 +83, max +400 ms; zasoby przy 300 seekach: pamięć prywatna −0,2 MiB, uchwyty 703 → 700. EDIT-PRE-01: PASS (zob. [PHASE_03_B](PHASE_03_B_HEVC_BACKEND.md)).

**Odchylenia i poprawki w trakcie zadania (jawnie):**

* **PLY-08 (historyczny scenariusz Task 011) FAIL w przebiegu 1** — pierwsza klatka po seeku w trakcie odtwarzania miała id 325 zamiast 300. Przyczyna zdiagnozowana: dokładny seek z domyślnym 2,5 s „prerollem” trwa kilkaset ms; w tym czasie zegar odtwarzania biegnie, więc prezenter z pacingiem odrzucał klatkę seeku jako spóźnioną i obraz „wyskakiwał” za cel. Poprawka (`poc/playback-poc/src/player.rs`): **pierwsza klatka po seeku nie jest odrzucana jako spóźniona** (następne dogonią zegar). Po poprawce: PLY-01, 02, 05, **08** i HEVC-01, 04, 05 **PASS** w przebiegu 2 (manifest `task012-official-run2`). Scenariusze bez pacingu (PLY-03R, EDIT-PRE-01, HEVC-02/03) nie zależą od zmiany i nie były powtarzane.
* **Zmiana narzędzia po obejrzeniu wyników (ewaluacja PLY-13R-A):** w przebiegu 1 kontrola „okno przechwycone” nie przeszła dla jednego okna (seek do 75 % klipu gg-1 trwał ok. 1 s, a przechwytywanie miało stałe 3 s). Poprawka przechwytywania (czekaj na pełne okna, z limitem) w przebiegu 2 **zawierała mój błąd** (warunek spełniony od razu przez znacznik poprzedniego seeku) — przebieg 2 dla audio GG jest **nieważny** i zachowany tylko jako dowód; poprawiono warunek (wymaga znacznika resetu urządzenia **tego** seeku) i wykonano przebieg 3 (zamrożony ponownie, manifest `task012-official-run3`, referencja statyczna z przebiegu 1 na niezmienionych klipach). Progi i reguły ewaluatora nie zmieniły się. Pierwotne wyniki (przebieg 1 i 2) zachowane lokalnie.

## 4. Część C — diagnoza ciszy w rzeczywistych klipach GG (PLY-13R-V / PLY-13R-A)

Materiał: ≤ 5 wcześniej wybranych klipów (etykiety gg-1…gg-5; ścieżki wyłącznie w lokalnym, ignorowanym przez Git pliku listy; w wynikach i dokumentacji nie ma ścieżek, nazw ani surowych danych). Referencja niezależna: lokalny `ffprobe`/`ffmpeg` LGPL (inny demuxer i dekoder niż Media Foundation), tylko znaczniki czasu i poziomy (bez PCM i klatek, bez odtwarzania). Reguły ewaluatora zarejestrowane przed pomiarem (`scripts/eval-task012-gg-audio.ps1`): cisza ≤ −80 dBFS, zgodność ≤ 3 dB, klasy przyczyn jak w nagłówku skryptu.

**PLY-13R-A: PASS (przebieg 3)** — 5 klipów × 3 ścieżki × 3 punkty × 2 okna = 90 okien: **wszystkie OK** (klasy: MATCH 64, RECORDED_SILENCE_CONSISTENT 26; żadne okno nie wpadło w klasę błędu). Średnia różnica poziomu przy identycznym mapowaniu ścieżek względem referencji ≤ 0,04 dB. **Diagnoza ciszy:** ścieżki z ciszą w rzeczywistych klipach są **ciche w samych plikach** — referencja FFmpeg także widzi je jako ciszę (np. dwie ścieżki klipu gg-1 to cyfrowe zero przez cały klip), a MF dostarcza te same poziomy na ścieżkach z sygnałem (mapowanie ścieżek poprawne). To **nie jest usterka odtwarzacza ani mapowania**; wcześniejszy FAIL PLY-13 (Task 011) wynikał z braku niezależnej referencji.

**PLY-13R-V: FAIL (przebiegi 1 i 2)** — `ExactAtOrAfter`/`ExactInEffect` na rzeczywistych klipach względem PTS z `ffprobe`:

* gg-1, gg-2, gg-3, gg-5: **0 niezgodności** w 10 seekach każdy;
* **gg-4: 10 z 10 seeków różni się o stałe −65 µs** (zarejestrowana tolerancja 2 µs). Zdiagnozowano: klip H.264 z B-klatkami, `time_base` 1/15360 s, `start_pts` = 338 tyknięć; różnica to **dokładnie jedno tyknięcie** (1/15360 s ≈ 65,1 µs) — Media Foundation i FFmpeg inaczej interpretują przesunięcie kompozycji/początek osi. Ta sama klatka jest wybierana, różni się wartość PTS. **FAIL zachowany** (próg nie zmieniony); rozstrzygnięcie, która interpretacja jest referencyjna dla edytora, to decyzja Phase 04 (L-71);
* **czas do pierwszej klatki gg-1 (długi GOP, 1080p60, bez B-klatek, 302 s): 1049 ms w przebiegu 1 i 989 ms w przebiegu 2** wobec progu 1000 ms — wynik niestabilny wokół progu, w przebiegu 1 FAIL; dokładny seek w klipie z rzadkimi klatkami kluczowymi musi zdekodować cały GOP (koszt zależy od klipu). Pozostałe klipy ≤ 831 ms. Zob. L-72.

Diagnostyka ręczna (zarejestrowana): jednorazowy odczyt metadanych strumienia wideo klipów gg-4 i gg-1 lokalnym `ffprobe` (liczby: kodek, profil, `time_base`, `start_pts`, fps; bez ścieżek) w celu wyjaśnienia różnicy PTS.

## 5. Część E — LIB-14R2 (tanie kontrole; bez zmian kodu biblioteki)

**LIB-14R2 pozostaje FAIL** (826,6 MiB wobec progu 800 MiB, wynik Task 011; próg nie zmieniony). Sprawdzono przeglądem kodu (bez nowych pomiarów; nie wprowadzono poprawki wpływającej na ten zakres, więc **LIB-14R3 nie wykonano**): (1) dekoder miniatur jest zwalniany po 3 s bezczynności (`ThumbConfig::idle_release`, D-054); (2) odtwarzacz zamyka się z ograniczonym oczekiwaniem i zwalnia urządzenie; (3) kolejki i pamięci podręczne są ograniczone (strony biblioteki LRU 24 × 128 wierszy, limity pamięci i dysku miniatur); (4) nakładanie się pracy odtwarzacza i generatora miniatur **nie zostało zmierzone** (otwarte). Backend FFmpeg nie jest podłączony do okna biblioteki, więc nie wpływa na tę pamięć. Ryzyko pamięci okna zachowane do Phase 08.

## 6. Przebiegi, manifesty i budżety

| Przebieg | Manifest | Zakres | Czas |
|---|---|---|---|
| 1 | `task012-official` | wszystkie scenariusze (synteza + HEVC + GG) | 1257,5 s |
| 2 | `task012-official-run2` | PLY-01/02/05/08, HEVC-01/04/05, GG (audio nieważne) | 275,5 s |
| 3 | `task012-official-run3` | tylko PLY-13R-A (referencja statyczna z przebiegu 1) | 209,4 s |

Budżety (suma przebiegów): synteza **483 s** z 1200 s; HEVC **576 s** z 1800 s; klipy GG **519 s** z 600 s; łącznie ≈ 29 min z 60 min; pojedynczy scenariusz max 440 s (limit 1200 s); wolne miejsce 246,7 GiB (≥ 25). Przed i po każdym przebiegu: `Verify` manifestu PASS, kryteria/media/narzędzia referencyjne/metadane rzeczywistych klipów (rozmiar + czas zapisu) bez zmian, brak procesów pozostawionych. Zamrożone: `mf-playtool.exe`, `ffprobe.exe`, `ffmpeg.exe` (+ biblioteki DLL FFmpeg hashowane przez runner), 134 źródła, 5 plików konfiguracji, 8 skryptów.

## 7. Uruchomienie aplikacji przez właściciela (zweryfikowane)

Plik: `perf-results\task012\target-frozen\release\mf-library.exe` (budowany lokalnie: `. .\scripts\env.ps1`, następnie `cargo build --release --offline -p library-app --bin mf-library` z `CARGO_TARGET_DIR=perf-results\task012\target-frozen`). Zweryfikowane: start, tytuł okna „MomentForge — Biblioteka i odtwarzacz (Faza 03-A)”, praca na izolowanej syntetycznej bibliotece, zamknięcie przyciskiem okna — kod wyjścia 0, bez pozostałych procesów. Polecenie (PowerShell, z katalogu projektu):

```powershell
.\perf-results\task012\target-frozen\release\mf-library.exe --data-dir .\perf-results\task012\owner-run-data --add-folder .\perf-results\task011\media --no-audio
```

`--data-dir` izoluje bazę, miniatury i ustawienia (nie dotyka danych właściciela); `--add-folder` wskazuje syntetyczne klipy testowe; `--no-audio` wycisza wyjście (usuń, żeby słyszeć dźwięk na domyślnym punkcie końcowym; może to być urządzenie wirtualne producenta peryferiów). Nie wymaga benchmarków. Okno biblioteki otwiera tylko klipy H.264 (Media Foundation); HEVC wymaga backendu FFmpeg, który **nie jest** podłączony do okna (dostępny w `mf-playtool` z `--ffmpeg-dir`).

**Krótka lista kontrolna wizualna dla właściciela** (to jest Twoja kontrola; zrzuty deweloperskie nie są testem użyteczności z udziałem człowieka): czytelność kart; płynność nawigacji; widoczność miniaturek; otwieranie filmu; seek; dostępność wszystkich ścieżek audio; regulacja głośności; komunikaty o błędach (np. klip HEVC).

