# Phase 03-B — Alternatywny backend dekodera (FFmpeg, HEVC) i kontrakt osi czasu edytora (Task 012, część D/F)

**Status:** w toku (Task 012, lokalnie, **niepublikowane**). Wyniki oficjalne: §5 (uzupełniane po zamrożeniu i manifeście). Powiązane: [PHASE_03_A2](PHASE_03_A2_PLAYBACK_ACCURACY.md), ADR 0022 (model odtwarzacza), ADR 0023 (backend FFmpeg).

> Zasada rejestracji: kryteria §3 zapisano w dokumencie **przed** oficjalnymi pomiarami (są też drukowane przez `mf-playtool` w wyniku, a progi są stałymi w kodzie zamrożonymi z buildem). Przebiegi deweloperskie (`dev-*.json`, katalog lokalny, poza Git) służyły do uruchomienia i diagnozy; nie są wynikami oficjalnymi. Progów nie zmieniono po obejrzeniu wyników.

## 1. Zgoda i zakres

Zgoda właściciela na wariant **B1** (data decyzji w raporcie końcowym): nowy crate `player-ffmpeg`, własna wąska warstwa FFI, `libloading` 0.8.9 jako zależność bezpośrednia (był już w `Cargo.lock` jako przechodnia — do blokady nie weszła żadna nowa wersja pakietu), lokalne biblioteki FFmpeg n8.1.3 **LGPL** (współdzielone DLL, poza repozytorium, nie publikowane), brak innych zależności, brak zmian w systemie. Brak GPL/nonfree, brak płatnego rozszerzenia HEVC, brak zmiany licencji projektu. Zgoda dotyczy wyłącznie tego wariantu.

## 2. Projekt (skrót)

* Backend jest **alternatywnym źródłem** w tym samym modelu odtwarzacza (`Session`, zegar audio, silnik miksera, prezenter D3D11): trait `FrameSource` (wideo) i `TrackSource` (audio). Wybór backendu jest **jawny** (`OpenOptions.backend`); brak cichego przełączania.
* Dekodowanie sprzętowe: D3D11VA na **urządzeniu aplikacji** (te same tekstury trafiają do prezentera bez kopii). Polityka `HwMode::{Required, Preferred, Software}`. Dowód sprzętu = klatki dostarczone jako tekstury GPU + zerowa liczba klatek w pamięci systemowej + licznik silnika wideo GPU **tego procesu** — nigdy samo utworzenie urządzenia.
* Audio: dekoder FFmpeg → `swresample` do stereo f32 48 kHz; osobny demuxer na ścieżkę (pozostałe strumienie `discard`), więc niezależne seek/offsety.
* FFI: ręcznie napisane, offsety pól z **prawdziwych nagłówków** n8.1 (zweryfikowane kompilatorem C jako narzędziem deweloperskim i testem krzyżowym z `ffprobe`); biblioteki ładowane dynamicznie z jawnego folderu (`LOAD_WITH_ALTERED_SEARCH_PATH`), kontrola ABI (60/62/62/6) i licencji (odmowa dla nie-LGPL, `--enable-gpl`, `--enable-nonfree`). `unsafe` ograniczone do dwóch plików z komentarzami SAFETY (wpis w UNSAFE_INVENTORY).
* **Pomiar z przebiegu deweloperskiego (L-69):** ładowanie i zwalnianie czterech DLL FFmpeg przecieka ok. 34 uchwytów jądra na cykl, nawet bez dekodowania (zmierzone osobno: 0 klatek, samo `load`+`drop`). Biblioteki są więc ładowane **raz na folder na proces** (`cached_api`) — koszt ograniczony; po zmianie: 0,00 uchwytu/cykl na 10 cyklach (wcześniej +38).
* **Zimny start dekodera:** pierwsza klatka sprzętowego dekodera przychodzi po ~240 ms; gdy odtwarzanie zaczynało się zaraz po otwarciu, 6–14 klatek było pominiętych jako spóźnione. `Session::open` (tylko backend FFmpeg) czeka więc, ograniczone do 2 s, na pierwszą klatkę — koszt zimnego startu jest płacony przy otwarciu. Oś czasu nie jest zmieniana.

## 3. Kryteria zarejestrowane przed pomiarem

Pliki: syntetyczne (`scripts/make-task012-hevc-media.ps1`, `scripts/make-task012-media.ps1 -Codec hevc`): HEVC Main 8-bit 1080p60 (MP4, 2 ścieżki audio), Main10 10-bit 1080p30 (Matroska), 8-bit 3840×2160 30 fps, `hv_offsets_3a` (3 ścieżki, przesunięcia 0/0,5/1,5 s), pliki uszkodzone, 7 plików seek (jak PLY-03R, kodek HEVC). Referencja niezależna: `ffprobe` z lokalnej kompilacji LGPL (inny demuxer niż backend).

<!-- T12-CRITERIA-BEGIN -->
| ID | Kryteria (progi w kodzie `mf-playtool`) |
|---|---|
| HEVC-01 | backend wybrany jawnie, dekodowanie sprzętowe **wymagane**; każdy z 3 plików otwiera się; 3 s odtwarzania pokazuje ≥ 0,85 × fps × 3 s klatek; klatek pominiętych jako spóźnione ≤ 5 %; dowód sprzętu: klatki GPU > 0 i klatki w pamięci systemowej = 0; każda ścieżka audio dekoduje się (RMS powyżej −60 dBFS) i zamknięcie bez odłączonych wątków |
| HEVC-02 | pliki ucięte/puste/śmieci/nieistniejące: otwarcie kończy się w ≤ 5 s niepustym komunikatem albo klip gra i zamyka się czysto; folder bez bibliotek FFmpeg → natychmiastowy, jawny błąd (bez panic, bez cichego innego backendu); żądanie „tylko programowo” dekoduje i jest liczone jako pamięć systemowa |
| HEVC-03 | te same kryteria co PLY-03R (7 plików, 3 kolejności, tryby Exact/Fast, szybkie seeki, 300 seeków zasobów) względem PTS z `ffprobe`; 0 niezgodności dokładnych seeków; indeks z paska odczytywalny ≥ 99 %; pierwsza klatka p95 ≤ 1000 ms, max ≤ 2000 ms; wzrost pamięci prywatnej ≤ 64 MiB, uchwytów ≤ 10 |
| HEVC-04 | `hv_offsets_3a`: 3 ścieżki, id kontenera rosnące; każda ścieżka solo po dokładnym seeku do 2 s niesie własny kod pozycji w ≥ 90 % analizowanych okien 100 ms; początki ścieżek 1 i 2 po 0,5 s i 1,5 s (±130 ms); wszystkie wyciszone → RMS < 0,001; to samo dla `hv_8bit_1080p60` (2 ścieżki) |
| HEVC-05 | stały odtwarzany 1080p60 (8 s) i 4K30 (5 s): wzrost pamięci prywatnej między 2. a ostatnią sekundą ≤ 32 MiB; CPU, working set, VRAM dedykowany i **każdy silnik GPU tego procesu RAPORTOWANE**; silnik dekodowania wideo tego procesu > 0 % w co najmniej jednej próbce i zero klatek w pamięci systemowej; 10 cykli otwórz/graj/zamknij: ≤ 2 uchwyty i ≤ 5 MiB pamięci prywatnej na cykl (po cyklu rozgrzewkowym) |
| EDIT-PRE-01 | oba backendy, plik z przesunięciem wideo i plik VFR (referencja `ffprobe`): ostatni PTS ≤ długość ≤ ostatni PTS + 150 ms; `timeline().first_video_pts` = pierwszy PTS referencji (≤ 2 µs; plik offsetowy startuje od 400 ms, nie od 0); seek dokładny w pauzie do klatki ze środka: dokładnie jedna klatka, PTS = referencja (≤ 2 µs), po niej brak kolejnych klatek przez 400 ms; `position()` = cel ± 2 ms; identyfikatory ścieżek audio unikalne, niepuste, takie same po ponownym otwarciu. **Raportowane, nieoceniane:** przesunięcia startu ścieżek audio (`start_offset` = `None`: żaden backend jeszcze ich nie zgłasza — otwarty warunek wstępny edytora). Niezależne wyciszanie/wzmocnienie ścieżek i unieważnianie starych seeków oceniają PLY-05, HEVC-04 i PLY-03R |
<!-- T12-CRITERIA-END -->

Statusy: wyłącznie `PASS`/`FAIL`/`BLOCKED`/`NOT RUN`/`N/A`. Brak backendu FFmpeg w środowisku = `BLOCKED`, nie `PASS`.

## 4. Zakres, którego NIE dotyczy ten dokument

Brak wniosku o zgodność ze wszystkimi kartami graficznymi (jeden sprzęt właściciela; zob. §6), brak dekodowania AV1/VP9, brak produkcyjnego edytora i silnika eksportu, brak sprzętowego dekodowania wielu strumieni jednocześnie.

## 5. Wyniki oficjalne (przebieg 1, manifest `task012-official`; powtórzenia po poprawce prezentera: przebieg 2 — zob. [PHASE_03_A2 §3.4 i §6](PHASE_03_A2_PLAYBACK_ACCURACY.md))

Sprzęt: jeden laptop właściciela (pomiar dotyczy tego urządzenia). **Wszystkie scenariusze HEVC i EDIT-PRE-01: PASS** (HEVC-01/04/05 powtórzone po poprawce prezentera — PASS).

| ID | Wynik |
|---|---|
| HEVC-01 | 1080p60 8-bit (MP4, 2 ścieżki): 184 klatek w 3 s (próg ≥ 153), 190 klatek GPU, **0 w pamięci systemowej**, 0 spóźnionych; 1080p30 10-bit (MKV): 94 klatek (próg ≥ 76), 100 GPU, 0 systemowych; 4K30 8-bit: 93 klatki, 99 GPU, 0 systemowych; audio −18,1 / −21,1 / −21,1 dBFS; czas otwarcia 256–267 ms (zawiera zimny start dekodera); zamknięcie bez odłączonych wątków |
| HEVC-02 | 5 plików uszkodzonych/brakujących: jawny błąd w ≤ 18 ms; zły folder bibliotek: natychmiastowy błąd „cannot load avutil-60.dll”, bez cichego innego backendu; tryb programowy: 0 klatek GPU, 601 w pamięci systemowej (liczone poprawnie) |
| HEVC-03 | **0 z 1824** seeków dokładnych różni się od referencji `ffprobe` (7 plików HEVC, 3 kolejności); indeks odczytany 1782/1782; pierwsza klatka p95 **612 ms**, max **911 ms**; 300 seeków: pamięć prywatna −1,6 MiB, uchwyty 611 → 609; odchylenie `Fast` (raportowane): p05 −2508, p50 −499, p95 0, max +400 ms |
| HEVC-04 | `hv_offsets_3a`: id ścieżek 2, 3, 4; każda ścieżka solo niesie własny kod pozycji (100 % okien); początki ścieżek 0 / 500 / 1500 ms dokładnie; wszystkie wyciszone → cisza (0,000000); `hv_8bit_1080p60` (2 ścieżki) bez uwag |
| HEVC-05 | **Dowód dekodowania sprzętowego:** silnik „Video Codec 0” tego procesu max **28,4 %** (1080p60) i **56,4 %** (4K30), zero klatek w pamięci systemowej; pamięć prywatna między 2. a ostatnią sekundą: +3,1 MiB (1080p60) i −78,1 MiB (4K); 3D max 5,3 / 3,5 %; VRAM dedykowany procesu 1,6 / 2,1 MiB (licznik procesu; tekstury dekodera należą do wspólnego urządzenia — wartość informacyjna); working set max 70,6 / 156,8 MiB; czas procesora ≈ 1 % jednego rdzenia (**orientacyjnie**: `ProcessProbe` ma gruby krok czasu procesora, L-67); 10 cykli otwórz/graj/zamknij: **0,00 uchwytu** i −13,0 MiB pamięci prywatnej na cykl |
| EDIT-PRE-01 | oba backendy: długość = ostatni PTS + 34 ms; pierwszy PTS 400 ms (plik offsetowy) i 0 (VFR) zgodny z referencją; w pauzie dokładnie jedna klatka o PTS referencji i brak kolejnych przez 400 ms; `position()` = cel (odchylenie ≤ 0,03 ms); id ścieżek stabilne i unikalne (`id:2`, `id:3`, `id:4`); przesunięcia startu ścieżek audio **nieraportowane** (raportowane jako luka) |

Wniosek ograniczony do zmierzonego: odtwarzanie HEVC 8/10-bit i 4K w modelu odtwarzacza z dekodowaniem D3D11VA na urządzeniu aplikacji działa na tym sprzęcie, bez wycieku uchwytów i z ograniczoną pamięcią; seek dokładny jest zgodny z niezależną referencją. **Nie** wynika z tego zgodność z innymi kartami i sterownikami, dekodowanie wielu strumieni naraz ani rozstrzygnięcie dystrybucji FFmpeg.

## 6. Ograniczenia i ryzyka

* Jedna karta/sterownik: wynik „dekodowanie sprzętowe działa” dotyczy sprzętu właściciela; inny GPU/sterownik może nie obsługiwać profilu (Main10, 4K). `HwMode::Required` zwraca wtedy błąd, `Preferred` przechodzi na dekodowanie programowe (klatki w pamięci systemowej, nieobsługiwane jeszcze przez prezenter GPU — jawna luka).
* CVE-2026-64831 (dekoder HEVC Vulkan, FFmpeg 8.0–8.1.2): **rozliczone w Task 013 część A (2026-12-03)** — backport poprawki `6b3015cd92` jest przodkiem commitu lokalnego builda `945159fc5b` (porównanie przez publiczne API GitHub), a aplikacja tworzy wyłącznie urządzenie D3D11VA (Vulkan nie jest związany w FFI). Zgodność *binarium* ze źródłem nie jest dowiedziona (brak podpisu archiwum). Pierwotny tekst tego punktu (przed rozliczeniem): „poprawka nie została zweryfikowana”. Szczegóły: DEPENDENCIES.md.
* Archiwum FFmpeg nie ma podpisu PGP; zapisano jego SHA-256 (zob. DEPENDENCIES.md).
* Bez przesunięć startu ścieżek audio w API (zob. EDIT-PRE-01).
