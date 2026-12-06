# PHASE 04-A — Edytor wielu zakresów, wspólna oś czasu, pierwszy bezpieczny zapis (Task 013)

**Status:** wykonane **lokalnie** jako checkpoint rozwojowy, **do przeglądu koordynatora**. Nie zacommitowane, nie opublikowane (wymaga zgody właściciela i jej warunków). Data: 2026-12-03.
**Wynik oficjalny (przebieg r2): `RUN FAIL`** — jedno kryterium (cykle otwarcia/zamknięcia edytora, klip H.264) niespełnione; reszta PASS. Szczegóły w §6. Historyczny przebieg r1 (PASS, bez kroku cykli) zachowany.

## 1. Zgody i zakres

Zgody właściciela uzyskane w tej sesji (AskUserQuestion): publikacja Task 012 warunkowo; start 04-A przy otwartych FAIL; materiał wyłącznie syntetyczny w izolowanych katalogach; rozszerzenie FFI o remux (bez nowych bibliotek); procesy pomocnicze i niesłyszalny dźwięk; tryb eksperymentalny FFmpeg w oknie; budżet pomiarów do 60 min. **Nie ruszano prywatnych nagrań GG** (żadnego zapisu, przycinania ani eksportu). Brak commita i pushu Task 013.

Zakres NIE wykonany (jawnie): pełny Export Engine, presety, limit rozmiaru, smart rendering, inne PoC nagrywania, Instant Replay, instalator, zmiana frameworku UI.

## 2. Projekt (skrót; pełne uzasadnienia: ADR 0024–0028, D-067…D-072)

* Dokładny czas wymierny (i128), granica = tiki time base strumienia, konwersja do 100 ns tylko na brzegu (rozstrzyga L-71).
* Niedestrukcyjny model: zakresy półotwarte, rozłączne, nakładanie odmawiane; historia 200 kroków; przeciągnięcie = 1 krok.
* Podgląd połączony wykonuje wątek odtwarzacza (`SetPlan`/`plan_step`), pomijając odrzucone części.
* Zapis szybki = kopiowanie pakietów (FFmpeg remux, bez enkoderów), z planem granic i jawną różnicą przed zapisem.
* Protokół pliku wyjściowego: plik tymczasowy w folderze docelowym, weryfikacja, publikacja bez nadpisania, strażnik źródła, anulowanie, miejsce na dysku.
* FFmpeg w oknie: wyłącznie jawny tryb eksperymentalny (HEVC), bez cichego fallbacku; utwardzenie FFI (SHA-256 DLL, `DLL_LOAD_DIR`, whitelisty).

## 3. Kryteria zapisane przed pomiarem

Kryteria PASS/FAIL były w skrypcie wykonawczym i `editor_script.rs` **przed** pierwszym przebiegiem oficjalnym i nie były zmieniane po zobaczeniu wyników. Kryterium cykli (`judge_cycles`): w cyklach po pierwszym przyrost uchwytów ≤ 5 na cykl średnio i pamięci prywatnej ≤ 20 MiB łącznie. Pozostałe: scenariusze EDIT zgodnie z opisem w skrypcie (niezależna weryfikacja `ffprobe` CRC pakietów, dekodowanie obrazów z 16-bitowym licznikiem klatek, SHA-256 oryginałów przed/po), okno: PASS samotestu bez FAIL kroków, bez martwych procesów, wolne ≥ 25 GiB.

## 4. Przebiegi oficjalne i historia

| Przebieg | Manifest | Wynik | Uwagi |
|---|---|---|---|
| r1 | `task013-official` (`manifest-r1.json`) | **PASS** (16 kroków, 8 kontroli, 2,2 min) | bez kroku cykli (EDIT-14 lifecycle); samotest z zapisem zrzutu ekranu (jedna wolna klatka → maks. klatki UI 65–70 ms) |
| r2 | `task013-official-r2` (`manifest.json`) | **FAIL** (18 kroków, 8 kontroli, 2,6 min) | dodano cykle i usunięto zrzut z pomiaru (zrzut tylko za `--selftest-shot`); po zmianie źródeł ponownie zamrożono binaria i utworzono nowy manifest. Manifest zweryfikowany przed i po (159 źródeł, 5 konfiguracji, 2 binaria, 7 skryptów) |

Powód powtórzenia r1 → r2: **moja decyzja** o dodaniu brakującego kryterium (cykle otwarcia/zamknięcia wymagane przez EDIT-14), a nie reakcja na wynik; zmiana kodu wymagała nowego zamrożenia. Oba przebiegi zachowane w `perf-results/task013/` (ignorowane przez Git).

## 5. Wyniki r2 (przebieg na zamrożonych binariach)

**Skan pakietów** (`mf-edittool`, release, plik w pamięci podręcznej): 9000 pakietów (film 5 min) 77 ms; 300–1800 pakietów 5–16 ms; ładowanie bibliotek FFmpeg ≈ 440–450 ms (w tym SHA-256 DLL); czas procesu mediana 471–559 ms.

**HEVC w oknie (HEVC-UI-01): PASS** — `film_hevc.mp4` (8-bit) otwarcie 793 ms, `film_hevc10.mkv` (Main10) 819 ms; szczytowy working set 329–330 MiB. Brak twierdzeń o HDR.

**Edytor i podgląd w oknie** (3 powtórzenia × klip 30 s i 5 min): otwarcie edytora 599–618 ms (30 s), 751–759 ms (5 min); dokładny seek do pierwszego zakresu 7–8 ms; klatka UI p95 8,1–8,3 ms, **maks. 9,2–10,4 ms**; zapis połączony 35–42 ms (30 s) i 416–451 ms (5 min) z maks. klatką UI w trakcie zapisu 7,2–8,5 ms (UI nie blokuje się); CPU 0,9–1,4 s; szczytowy working set 361–380 MiB. Podgląd połączony: 1 skok, **0 próbek w odrzuconej luce**, p95 różnicy A/V ≤ 2,4 ms (ostatnie wartości r1: 0,3–2,4 ms), 3–5 klatek spóźnionych odrzuconych.

**Scenariusze zapisu (`mf-edittool`): 19 PASS, 0 FAIL** (EDIT-07 jeden plik 2 zakresy; EDIT-08 dwa osobne pliki po 60 s; EDIT-09.1…10 i `meta`: moov na początku, VFR z przestojem, GOP 5 i 240/60 fps, offset obrazu 400 ms i audio 0/1500 ms, Matroska, pięć ścieżek audio, ścieżka wyłączona, HEVC 8-bit i Main10; EDIT-10 a–d: kolizja nazwy, plik użytkownika, złe nazwy, cięcie przybliżone z jawną różnicą; EDIT-11 awaria procesu: plik końcowy nie powstał, oryginał nietknięty, **1 plik `.part` pozostał** (L-81), kolejny zapis działa; EDIT-12: SHA-256 11 oryginałów przed i po — identyczne). Metadane: znacznik `STEELSERIES_META*` nie jest kopiowany; nazwy i języki ścieżek zachowane (Game/eng, Voice/pol, Music/und); klucze kontenera pominięte (`major_brand`, `minor_version`, `compatible_brands`, `title`, `encoder`). Cięcie przybliżone: początek 0:00:01.000 zamiast 1.500 (15 klatek wcześniej) — pokazane użytkownikowi i wymagające potwierdzenia.

## 6. FAIL w r2: cykle otwarcia/zamknięcia edytora (EDIT-14 lifecycle), klip H.264

| Klip | Uchwyty (pierwszy → ostatni) | Pamięć prywatna (pierwszy → ostatni) | Kryterium | Wynik |
|---|---|---|---|---|
| `film_faststart.mp4` (H.264, Media Foundation) | 1635 → 1635 (+0,0/cykl) | 619,1 → 655,4 MiB (**+36,3**) | ≤ 20 MiB | **FAIL** |
| `film_hevc.mp4` (FFmpeg) | 1485 → 1485 (+0,0/cykl) | 576,2 → 570,9 MiB (−5,2) | ≤ 20 MiB | PASS |

Kryterium nie zostało zmienione. **Diagnoza (nieoficjalna, `diag-cycles30-faststart.json`, 30 cykli na tym samym zamrożonym exe):** pamięć prywatna waha się w przedziale ≈ 626–644 MiB bez trendu liniowego (po 8 cyklach i po 30 jest porównywalna), uchwyty +0,1/cykl, working set stały. Wniosek: **ograniczone wahania (skoki ±10–12 MiB) przypisywane alokatorowi/sterownikowi, nie wyciek proporcjonalny do liczby cykli — to hipoteza oparta na jednym przebiegu diagnostycznym, nie dowód**; przebieg diagnostyczny sam też przekroczył próg (+22,7 MiB, FAIL w skrypcie). Przy 8 cyklach kryterium 20 MiB okazało się czułe na te skoki (w przebiegu deweloperskim +5,8 MiB). Rekomendacja dla koordynatora: pozostawić FAIL w rejestrze; zdecydować, czy w 04-B kryterium zmienić na trend (regresja po ≥ 30 cyklach) z nowym zadaniem i bez cofania historii. Powiązane z otwartym L-56/LIB-14R2 (pamięć okna, poza zakresem Task 013) — L-86.

## 7. Zgodność z zadaniem — status scenariuszy

| Identyfikator | Status | Dowód |
|---|---|---|
| TIME-01…03 | **PASS** (testy jednostkowe `edit-core`: konwersje PTS, CFR/VFR/B-ramki, niezerowe starty, offsety audio 0/500/1500 ms; EDIT-09.2, .5) | `cargo test -p edit-core` — 73 testy |
| HEVC-UI-01 | **PASS** (8-bit i 10-bit w prawdziwym oknie) | §5 |
| EDIT-01…06 | **PASS** w modelu (testy `edit-core`) i w samotestach okna (dodawanie/usuwanie zakresów, granice, nakładanie odmawiane, undo/redo, nawigacja, podgląd połączony, ustawienia audio); **klikanie myszą i skróty NIE były automatyzowane — NOT RUN (L-84)** | testy, `window-*.json` |
| EDIT-07, 08 | PASS | §5 |
| EDIT-09 | PASS (10 przypadków + metadane) | §5 |
| EDIT-10 | PASS | §5 |
| EDIT-11 | PASS (kolejna sesja bez plików częściowych *publikowanych*; pozostaje `.part`, L-81) | §5 |
| EDIT-12 | PASS | §5 |
| EDIT-13 | PASS (`crates/editor/tests/library_index.rs`, uruchomiony ręcznie jako test `#[ignore]`; nowy klip dostaje własną tożsamość, nie dziedziczy metadanych użytkownika) | test |
| EDIT-14 | **FAIL w r2** (cykle H.264, §6); zamknięcie bez zapisu PASS; UI nie blokuje się podczas zapisu PASS | §5–6 |
| Zapis dokładny (H.264/AAC) | **BLOCKED** (brak enkodera i decyzji licencyjnej; ADR 0026) | §9 |
| Miniatury osi czasu | **NOT RUN** (opcjonalne) | — |

## 8. Pamięć i zasoby (samotest okna, r2)

Pamięć prywatna procesu okna po starcie ≈ 452 MiB (renderer wgpu; **LIB-14R2 FAIL nie był celem Task 013 i pozostaje otwarty**), po otwarciu edytora ≈ +150–170 MiB, po pierwszym zapisie ≈ +60 MiB, po zamknięciu edytora wraca ≈ 25 MiB poniżej szczytu. Uchwyty w cyklach stałe. Brak martwych procesów po przebiegach (sprawdzane przez skrypt przed i po).

## 8b. Bramki jakości (po zamrożeniu i pomiarach; wyniki rzeczywiste)

| Kontrola | Status | Szczegóły |
|---|---|---|
| `check-docs.ps1 -Mode All` | PASS | 8 AUTO PASS, DOC-07 (12 commitów) PASS |
| `check-no-workflows.ps1` (Q-20) | PASS | |
| `quality.ps1 -Mode quick` | PASS | 13 PASS, 0 FAIL; 417 testów debug |
| `quality.ps1 -Mode full -Strict` | **FAIL (1 kontrola: Q-10)** | 17 PASS, 1 FAIL. **Q-10 (testy release workspace):** padł znany niestabilny test czasowy `pc2b_deterministic_race_proves_detection_power_and_the_fix` w `poc/measurement-harness` (L-49/L-62/L-62b; kod nietknięty w Task 013). Uruchomiony osobno w release: 3 z 3 PASS (≈ 13,7 s). Nie ukrywam FAIL: przebieg `full -Strict` jako całość = FAIL, przyczyna jest czasowa (obciążenie równoległych testów), nie związana z Task 013 — hipoteza poparta powtórzeniami, nie dowód |
| Q-11 (unsafe/FFI), Q-12, Q-13 (audit), Q-14 (deny), Q-19 | PASS | 27 plików z unsafe/FFI, 432 miejsc, wszystkie udokumentowane; 351 zależności zewnętrznych w rejestrze |
| `check-ffmpeg-offsets.ps1` | PASS | 68/68 wartości, 144 nagłówki |
| Testy `#[ignore]` (`player-ffmpeg`, `editor`/EDIT-13) | PASS | 2+3 i 1 test |
| Testy negatywne bramek (`test-gates.ps1`) | PASS | 82 przypadki, 0 niezgodnych z oczekiwaniem |
| Manifest r2 (`Verify` na zamrożonych binariach) | PASS | 159 źródeł, 5 konfiguracji, 2 binaria, 7 skryptów. Uwaga: domyślne `Verify` czyta `targetelease`, który po `cargo test --release` ma przebudowany `mf-edittool.exe` (inny hash) — pomiary używały kopii w `perf-results/task013/frozen/`, której hash zgadza się z manifestem |
| Logo | PASS | hash `DCB6871F…` |
| Procesy pozostałe po testach | PASS | 0 (`mf-library`, `mf-edittool`, `ffmpeg`, `ffprobe`, harness); katalog tymczasowy samotestu usunięty po sprawdzeniu ścieżki |
| Q-16/Q-18 (tryb `measure`) | N/A dla `full`; manifest sprawdzony osobno (wiersz wyżej) | |

## 9. Plan Phase 04-B (propozycja, wymaga osobnego zadania)

1. **Zapis dokładny**: decyzja licencyjna i techniczna o enkoderze (LGPL bez x264: sprzętowy MF/NVENC albo zgoda właściciela na nowy komponent), re-enkodowanie tylko fragmentów przed pierwszą i po ostatniej klatce kluczowej (smart rendering) lub pełne H.264/AAC; plan z jawnymi różnicami jak w trybie szybkim.
2. **Odzyskiwanie**: lista niedokończonych zapisów `.part` z jawnym usunięciem (L-81); trwałość listy zakresów (REQ-EDT-06).
3. **Parser kontenera w `media-core`** jako źródło offsetów audio także dla Media Foundation (L-76); decyzja co do powtórzonych PTS (L-77).
4. **Kryterium cykli** oparte na trendzie (≥ 30 cykli); pomiar na zimnym dysku i dłuższych nagraniach (L-83).
5. **Osobny proces dla FFmpeg** (zdjęcie statusu eksperymentalnego, ADR 0028); automatyzacja interakcji myszą (L-84).

## 10. Ograniczenia i ryzyka

Pełna lista: [KNOWN_ISSUES](../KNOWN_ISSUES.md) L-76…L-86. Najważniejsze: L-84 (nieautomatyzowana interakcja myszą; ocena ręczna właściciela), L-81 (`.part` po awarii), L-85 (db26c22 opublikowany **przed** utwardzeniem FFI, które jest lokalne i niezacommitowane), brak zapisu dokładnego, FAIL cykli (§6).

## 11. Pliki

Nowe: `crates/edit-core/`, `crates/editor/`, `crates/library-app/src/{editor_ui,editor_script}.rs`, `crates/player-ffmpeg/src/{mux,sha256}.rs`, `crates/player-ffmpeg/tests/scan_remux.rs`, ADR 0024–0028, skrypty `check-ffmpeg-offsets.ps1`, `make-task013-media.ps1`, `run-task013-{measurements,scenarios,window}.ps1`. Zmienione: `crates/library-app/*`, `crates/player-ffmpeg/*`, `crates/player-mf/*`, `Cargo.toml`/`Cargo.lock`, `scripts/measure-manifest.ps1` i dokumentacja.
