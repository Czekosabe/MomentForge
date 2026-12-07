# CHANGELOG

Historia rzeczywiście wykonanych zmian (nie planów). Format: najnowsze na górze. Wersjonowanie produktu rozpocznie się wraz z pierwszym wydaniem (brak wydań).

## [Unreleased]
### 2026-12-07 — Task 019 (dopracowanie edytora, motyw interfejsu, efektywność mediów, delegowana publikacja; publikowane razem z Task 018 jako commit 16)
**Dodano:** `check-publication.ps1 -Action Authorize` (delegowana autoryzacja D-109/D-112, ADR 0052; kontrole P08/P09, rekord `kind: delegated`; `test-publication.ps1` 38/38); motyw `crates/library-app/src/theme.rs` (D-115, REQ-UX-THEME-01) z testami kontrastu; jednowierszowy opis kosztu rodzaju zapisu w edytorze; dokumenty `docs/research/EXTERNAL_INSPIRATIONS.md`, `docs/research/SMART_RENDERING_PLAN.md`, raport `docs/phases/PRACTICAL_REFINEMENT.md`; skrypty `task019-*.ps1` (diagnostyka pamięci eksportu, ablacja ffmpeg, profile kodowania, otwarcie/seek, weryfikacja L-136/L-137 w oknie).
**Ikona (D-118, REQ-BRAND-01):** źródłem ikony aplikacji jest teraz oficjalny symbol `assets/branding/ikona momentforge.png` (okno, pasek zadań, `.exe`); `assets/branding/derived/*` wygenerowane ponownie (`make-branding-icons.ps1`); pełne `Logo MomentForge.png` zachowane do większych elementów; skróty obu PNG w `check-docs.ps1` (DOC-04), `quality.ps1` (Q-03), test negatywny N7b w `test-gates.ps1`; `task018-verify-branding.ps1` rozszerzony (B1, B2b, B5).
**Naprawiono:** L-136 (kotwica nowego zakresu i chwytu granicy = punkt wciśnięcia), L-137 („Odtwarzaj” po końcu restartuje; pauza nie cofa), L-135 złagodzone (`-threads 2` w eksporcie: szczyt drzewa 771 → 618 MiB, wynik identyczny co do bajta).
**Zbadane bez zmiany zachowania:** profil kodowania zapisu dokładnego (D-114), L-130a (cykl odtwarzacza płaski), smart rendering (tylko plan). **Nowe znane problemy:** L-140…L-144.

### 2026-12-07 — Task 018 (praktyczna walidacja na prawdziwych nagraniach, oficjalna ikona aplikacji; publikowane w commicie 16 razem z Task 019)
**Walidacja (bez zmian kodu produktu):** 5 nagrań (R01…R05) z jednego wskazanego folderu, wyłącznie na izolowanych kopiach (SHA-256, oryginały nietknięte): biblioteka (5/5 metadanych zgodnych z ffprobe, filtry), zapis szybki (pakiety bajt w bajt identyczne, bezpieczna odmowa niedokładnego cięcia), zapis dokładny (liczba klatek = plan, podobieństwo klatek, synchronizacja ścieżek z sygnałem 0–0,5 ms), eksport z limitem rozmiaru (R04 22,8 MB / 25 MB, odmowa nieosiągalnego limitu), przepływ UX w prawdziwym oknie (autosave i odzyskanie, eksport 100 MB, watcher). Zachowane FAIL: S6 (zakresy, suma 105,7 s) i S6c (zegar) — rozliczone: przyczyna S6 = aplikacja (kotwica zakresu przy rozpoznaniu przeciągnięcia) + grube kroki automatyzacji, S6c = „Odtwarzaj” na końcu nie restartuje; podgląd połączony po Stop działa. L-130: 10 cykli UNBOUNDED-GROWTH-SUSPECTED, 30 cykli INCONCLUSIVE (1,1 MiB/cykl). Szczyt eksportu ≈ 1,5 GiB (L-135). Raport: [PRACTICAL_MEDIA_VALIDATION.md](docs/phases/PRACTICAL_MEDIA_VALIDATION.md); nowe: L-135…L-139, D-109…D-111.
**Oficjalna ikona (REQ-BRAND-01, D-111):** `assets/branding/derived/` (ICO 16–256 px, RGBA 256, SOURCE.txt), `scripts/make-branding-icons.ps1`, `crates/library-app/build.rs` (zasób ikony `.exe` bez nowych zależności), ikona okna/paska zadań w `main.rs`, tytuł „MomentForge — Biblioteka i edytor”; kontrola `scripts/task018-verify-branding.ps1`. Oryginalne logo bez zmian.
**Skrypty:** `task018-real-validate.ps1`, `task018-real-ux*.ps1`, `task018-signal.py`, `task018-launch-real-demo.ps1`. **Dokumentacja:** poprawiono opisy commita 15 (`0b20bed` opublikowany); polityka D-109 w `CLAUDE.md`/`AGENTS.md`.

### 2026-12-06 — Task 017-V (stabilizacja watchera folderów, bramki na bieżącym drzewie, przygotowanie wspólnego checkpointu; opublikowane w `0b20bed`)
**Opublikowany checkpoint (commit 15, `0b20bed`, 2026-12-06):** komunikat `feat(ux): add timeline previews, edit recovery and reliable library watching`; zakres: Task 017-T B/C + 017-U + 017-V (59 plików; autor i committer Czekosabe, brak trailerów). Poprzedni: `e90a2f9` (commit 14). **Mapa publikacji:** commit 13 `a1f76a6` = Task 013–015; commit 14 `e90a2f9` = Task 016, 017, 017-R, 017-S, 017-T A; commit 15 `0b20bed` = Task 017-T B/C, 017-U, 017-V. Nagłówki poniżej z „LOKALNIE, niezacommitowane” opisują stan w dniu wpisu.
**Naprawiono (L-129, zawężone — nie zamknięte):** `FolderWatch::start` wydaje pierwsze nakładkowe `ReadDirectoryChangesW` przed powrotem (stan „uzbrojone”), ponowne uzbrojenie przed analizą bufora, wymuszony skan uzgadniający po uzbrojeniu, ograniczona kolejka z długiem `Lost`, `CancelIoEx` z potwierdzeniem przed zwolnieniem struktur; wcześniejsze wyjaśnienie z 017-U (luka między wywołaniami) było błędne. Nowe `unsafe` w `fswatch.rs`, flaga `Win32_System_Threading`, bez nowego pakietu. ADR 0051, D-106…D-108.
**Zmieniono:** `SharedTools` używa zapamiętanej weryfikacji FFmpeg wyłącznie dla tego samego folderu (D-107; test na prawdziwym zestawie); test jednostkowy wycieku uchwytów przeprojektowany (odporność na równoległość, L-133).
**Nowe:** testy WATCH-R00…R06 (`watch_r_e2e.rs`), skrypt `scripts/task017v-mem-diag.ps1`.
**Wyniki (dane syntetyczne; generacje `task017v-g2`, `g3`):** WATCH-R00…R06 PASS, LIB-WATCH-01 14/14, okno W1–W4 PASS; EDT-PROJECT-01 8/8, UX-FINAL-01 17/17, C9 3/3, bezpieczeństwo źródła 9/9; `test-gates` 87/87 (przebieg 1: 86/87 FAIL zachowany); diagnostyka pamięci BOUNDED-OBSERVED (0,51 MiB/cykl); UX-RES-01 nadal FAIL (+34,7 MiB). Szczegóły: `docs/phases/LIBRARY_EDITOR_UX.md` §15.
**Otwarte / nie zrobione:** L-102, L-118, L-129 (zasoby sieciowe, brak okresowego skanowania), L-130; brak testów na prawdziwych nagraniach, brak pełnej obsługi HEVC/VFR/HDR/godzinnych źródeł; to nie jest ukończony produkt.

### 2026-12-06 — Task 017-U (odzyskiwanie edycji, aktualizacje biblioteki w tle, diagnostyka zasobów; LOKALNIE, niezacommitowane)
**Repozytorium:** drzewo główne zsynchronizowane z opublikowanym `e90a2f9` (commit 14; `git reset --mixed`, bez `--hard`/`clean`); opisy publiczne (README, PROJECT_STATE, HANDOFF, ROADMAP, CLAUDE.md) poprawione zgodnie z rzeczywistą historią (L-125); poprawka dokumentów bez osobnego commita.
**Nowe:** autosave opisu edycji i odzyskiwanie (`edit-core::project`, `library::projects`, tabela `edit_projects` w schemacie v4, `library-app::{autosave,edit_project}`; REQ-EDT-06), watcher folderów (`library::watch`, `library-app::{fswatch,watcher}`; jedyny nowy `unsafe` w `fswatch.rs`, trzy flagi funkcji istniejącego crate'a `windows`, bez nowego pakietu; REQ-LIB-02), przełącznik „Obserwuj foldery”, ewaluator C9 `scripts/task017u-c9-evaluator.ps1` (L-124), izolacja testów strażnika zasobów (9/12 zagnieżdżony i 12/12 bezpośredni zachowane), skrypty `task017u-{recovery-checks,watch-window,ux-final,io-attrib,cycles}.ps1`, ADR 0050, D-100…D-105, L-126…L-132.
**Zmieniono:** jedna wspólna weryfikacja przypiętego zestawu FFmpeg na sesję edytora (`SharedTools`; odczyty na otwarcie edytora ≈ 344 → ≈ 184 MiB); edytor i magazyn projektów używają tożsamości treści klipu (`ClipRow::identity`), nie losowego `uid` — defekt znaleziony przez UX-FINAL-01 i naprawiony; oferta wznowienia znika po wznowieniu.
**Wyniki (generacje `task017u-g2`, `g4`, `g5`, `g6`; dane syntetyczne):** EDT-PROJECT-01 8/8 PASS (`g2`, powtórzone `g6`), LIB-WATCH-01 14/14 (runy 1–2 FAIL zachowane), okno: nowy klip widoczny po ≈ 4 s bez skanowania, **UX-FINAL-01 17/17 PASS** (próby 1–3 zachowane), UX-RES-01 nadal FAIL (+34,7 MiB), UX-RES-02/03 PASS, 10 cykli edytora: pamięć prywatna +23,5 MiB (otwarte, L-130). Szczegóły: `docs/phases/LIBRARY_EDITOR_UX.md` §14.
**Nie zrobione / NOT RUN:** natywne okno „Wybierz folder…” w UX-FINAL-01, prawdziwe nagrania, HEVC/4K/godzinne źródła, pełna macierz sześciu scenariuszy cyklu życia, VRAM, publikacja.

### 2026-12-06 — Task 017-T, części B i C (miniatury i przebiegi fali osi czasu; LOKALNIE, niezacommitowane — nie weszły do `e90a2f9`)
**Nowe:** `crates/editor/src/timeline_thumbs.rs` (miniatury klatek kluczowych otwartego klipu: jeden helper `ffmpeg.exe` naraz, siatka kafelków dobierana do zoomu, cache CPU 12 MiB LRU, ≤ 96 tekstur, anulowanie nieaktualnych żądań, wstrzymanie podczas odtwarzania i zapisu), `crates/editor/src/timeline_wave.rs` (strumieniowa obwiednia min/max każdej ścieżki audio, fragmenty ≈ 60 s, rzeczywiste położenie ścieżek, obwiednia ≤ 16 MiB), integracja w `crates/library-app/src/editor_ui.rs` (kafelki w pasie osi czasu, pasy fal „Ścieżka N” pod osią, zakresy półprzezroczyste), polecenia `mf-edittool thumbs` i `mf-edittool waves` (testy bez okna), skrypty `scripts/task017t-thumbs-checks.ps1`, `task017t-wave-checks.ps1`, `measure-task017t-ui.ps1`, ADR 0049 (D-098, D-099). Bez nowych zależności i bez `unsafe`. Znaleziony i naprawiony błąd usługi miniatur (zakończone uruchomienie usuwało życzenia innego kroku siatki). Wyniki i historia FAIL: [LIBRARY_EDITOR_UX §13.3–13.6](docs/phases/LIBRARY_EDITOR_UX.md). Znane: UX-RES-01 FAIL (kryterium źle zarejestrowane, L-121), część D (autosave/watcher) NIE wykonana (L-122).

### 2026-12-06 — Task 017-T, część A (kontrola przedpublikacyjna audio i obrazu; OPUBLIKOWANE w `e90a2f9`)
**Zmiana w produkcie (D-097, L-118):** walidator pliku wynikowego sprawdza teraz start strumienia audio także w ścieżce klatka-w-klatkę (zapis dokładny i eksport MP4/H.264/osobne ścieżki), z semantyką „przycięty priming kodeka” (AAC w MP4: −1024 próbek ± 5 ms; Matroska: −25…+10 ms) zamiast jednej tolerancji 50 ms w jednej ścieżce; plik z audio o +278 ms był wcześniej przyjmowany. Nowy skrypt `scripts/task017t-pub-checks.ps1` mierzy dekodowane tony (0/500/1500 ms) i identyfikatory klatek względem planu; 9/9 przypadków PASS, kontrole negatywne K0–K4, regresja MP4/MKV 14/14. Raport: `docs/phases/LIBRARY_EDITOR_UX.md` §13.

### 2026-12-06 — Task 017-S (OPUBLIKOWANE w `e90a2f9`): integralność plików wynikowych, bezpieczna nawigacja, konsolidacja checkpointu
**Repozytorium:** `git reset --mixed` do `a1f76a6` (bez `--hard`/`clean`), zawartość plików nietknięta; nieaktualne opisy publiczne (README, PROJECT_STATE, CLAUDE.md, HANDOFF, ROADMAP) poprawione; wówczas opublikowany checkpoint `a1f76a6` zawierał nienaprawiony L-108 (naprawiony w opublikowanym `e90a2f9`).
**Naprawiono / dodano:** MP4 po kodowaniu przepisywane `-c copy` (D-094; wycofane D-093 `-use_editlist 0`, które opóźniało dźwięk o 21–23 ms), walidacja przez pełne dekodowanie z równością liczby obrazów, startem audio ≤ 50 ms i ponowną kontrolą limitu rozmiaru (D-095), zapis szybki weryfikowany dekodowaniem (otwarty GOP odrzucany), anulowanie w walidacji = anulowanie, `mf-edittool export-verify`, procent walidacji w oknie, „Otwórz klip” przy otwartym filmie z pytaniem o niezapisane zmiany, „Otwórz wynik”, klasy czasu w rejestrze budżetu i pusty stdin poleceń strzeżonych (L-112), ADR 0048, KNOWN_ISSUES L-113…L-117.
**Wyniki (generacja `task017s-g5`, dane syntetyczne):** EXP-UI-R4 12/12 PASS w jednej sesji okna; regresja MP4/MKV 9/9 (audio 0,000–0,002 s); kontrole negatywne 10/10; zapis szybki: 7 filmów PASS, 1 odrzucony (otwarty GOP); koszt walidacji filmu 300 s ≈ 4,7 s, pamięć dekodera 110 MiB bez wzrostu z długością. Szczegóły: `docs/phases/LIBRARY_EDITOR_UX.md` §12.
**Nie zrobione:** miniatury osi, waveformy, autosave, watcher, rozpoznawanie gier, nagrywanie, pełna obsługa VFR/HEVC jako źródła (L-115), publikacja.

### 2026-12-06 — Task 017-R (OPUBLIKOWANE w `e90a2f9`): niezawodność eksportu z UI (L-105, L-108)
**Naprawiono:** liczba obrazów eksportu liczona dokładnie (wymiernie), konwersja częstotliwości po stronie kodera z ograniczeniem `-frames:v`, brak `fps` po `interleave`, brak przypiętej podstawy czasu kodera przy konwersji, równość liczby obrazów po zapisie (ADR 0047, D-092); MP4 bez listy edycji (`-movflags +negative_cts_offsets -use_editlist 0`, D-093) — poprzednio ostatni obraz H.264/MP4 był ukrywany (eksport i zapis dokładny).
**Dodano:** ślad żądania i argumentów kodera okna (`MF_EXPORT_TRACE_DIR`), `mf-edittool --args-file` / `--range-exact`, skrypty regresji `scripts/l105-*.ps1` (dekodowanie, materiał syntetyczny, kontrole negatywne), `measure-task017r-reopen.ps1`, generacje zamrożone `task017r-g2…g7`.
**Wynik:** regresja EXP-L105 14/14 + 3/3 kontrole negatywne PASS; stary plik binarny na przypadkach 209 obrazów FAIL 208/209; okno: 278 = 278 = 278, kolejka (jedno kodowanie naraz, anulowanie oczekującego i aktywnego) PASS; odtwarzanie wyniku PASS (osobny scenariusz); `test-gates` 87/87. Opublikowano (osobna zgoda) wyłącznie zakres Task 013–015 (`a1f76a6`); Task 016/017/017-R pozostają lokalne.
**Nie zrobione:** miniatury osi, przebiegi audio, autosave, watcher — poza zakresem tej naprawy; zob. KNOWN_ISSUES L-109…L-112.### 2026-12-06 — Task 017 (częściowo, LOKALNIE, niezacommitowane): Library & Editor UX
**Dodano:** widoki folderów (`FolderScope`: wszystkie / wybrane / brak zaznaczenia, podfoldery, filtr katalogu, ulubione), leniwe drzewo katalogów z indeksu, zapisane widoki (`saved_views`, schemat v3, `library::views`) z przywracaniem ostatniego widoku, nowe klucze sortowania, „Pokaż w Eksploratorze”, zakres rysowany przeciągnięciem po osi, przyciski zoomu/„Dopasuj”/pasek przewijania, panel ścieżek z solo i podziałem Podgląd/Wynik, radio dla rozdzielczości/FPS/jednostki, rejestr budżetu `-Layout task017`, `-CommitDelta` w `check-docs`/`quality`/`check-publication` (D-091), skrypty UI `measure-task017-*.ps1`.
**Testy:** `crates/library/tests/views.rs` (10, w tym MIG-V3 i UX-SAFE-01), `views_scale.rs` (LIB-VIEW-05), testy jednostkowe osi/solo/Eksploratora; scenariusze UI LIB-UI-01…10 PASS; pełny Strict klonu publikacyjnego 18 PASS / 0 FAIL; testy negatywne bramek 86/87 (P0 wykazał niesformatowany kod, naprawiony `cargo fmt`; powtórka NOT RUN).
**Nie zrobione / FAIL:** ukończony eksport z okna (L-105), kolejka w UI, miniatury, przebiegi audio, autosave opisu edycji, watcher, scenariusze pomiarowe UX-RES-01 — zob. `docs/phases/LIBRARY_EDITOR_UX.md`.
### 2026-12-05 — Task 016 — Phase 05-B: domknięcie eksportu, tabela możliwości z dowodem, formaty, tryby audio, kolejka, utwardzenie helpera, rejestr budżetu (OPUBLIKOWANE w `e90a2f9`, do przeglądu koordynatora)
**Dodano:** `export_core::queue` (ograniczona kolejka, 7 testów), `editor::helperguard` (zestawy artefaktów `mf-artifacts.txt`, zweryfikowane uruchomienie helpera), `Capabilities::resolve` + `editor::export::probe_environment`, polecenie `mf-edittool caps`, tryb audio „brak” i limiter miksu, presety i etykieta „własne” w panelu eksportu, `scripts/budget-ledger.ps1`, `mf-store.ps1` (magazyn migawek), `write-artifact-manifest.ps1`, `make-task016-media.ps1`, `measure-task016.ps1`, `measure-task016-ui.ps1`, `ui-automation-lib.ps1`; ADR 0040–0044 (D-085…D-089); `docs/phases/PHASE_05_B_EXPORT_COMPLETION.md`.
**Zmieniono:** `editor::exact` (L-92: `fps=N/D:eof_action=pass` dla ściśle stałej częstotliwości), `proc-job` (katalog roboczy helpera), `freeze-measurement.ps1` (migawki generacji), `launch-editor-demo.ps1`.
**Wyniki (generacje `task016-g2`/`g3`, dane syntetyczne, NVENC):** EXP-CAP-01, EXP-PRESET-01, EXP-FMT-01 (8/8), TIME-04, EXP-SIZE-R, EXP-MIX-01, EXP-SAFE-R, FFI-R02, EXP-RES-R PASS; EXP-UI-R 8 PASS + 1 NOT RUN (ponowne otwarcie wyniku w oknie). Ograniczenia i rozliczenia: KNOWN_ISSUES L-92, L-94…L-101, PHASE_05_B §9–§12.
### 2026-12-05 — Task 015 — Phase 05-A: silnik eksportu, kontrola rozmiaru pliku, izolacja skanu i remuksu, strażnik zasobów (OPUBLIKOWANE w `a1f76a6`, do przeglądu koordynatora)
**Dodano**
- `crates/export-core` (czysty model eksportu bez zależności: jednostki MB/MiB/GB/GiB w bajtach, tabela możliwości z dowodem, geometria bez powiększania, budżet i kontroler rozmiaru ≤ 3 próby, plan z estymacją i gwarancją; 53 testy) oraz `editor::export` (potok eksportu rozszerzający zapis dokładny: pomiar zamkniętego pliku, publikacja wyłącznie ≤ limit), polecenie `mf-edittool export`, panel eksportu w oknie biblioteki (`library-app/src/export_ui.rs`).
- Proces pomocniczy `mf-mediahelper` (FFI-ISO-01): skan pliku źródłowego i zapis szybki poza procesem okna (Job Object, limity, anulowanie, ≤ 2 równolegle, bez cichego powrotu); `editor::{helperproto,isolated}`.
- Strażnik zasobów RES-01/Q-21 (`scripts/resource-guard.ps1`, `test-resource-guard.ps1`), precheck w `quality.ps1` i `test-gates.ps1`; `scripts/measure-task015-export.ps1`, `make-task015-media.ps1`.
- Testy: `crates/editor/tests/helper_isolation.rs` (FFI-ISO-01), `crates/edit-core/tests/cleanup_scope.rs` (EDIT-25e-R).
- ADR 0035–0039 (D-080…D-084), REQUIREMENTS §U (wykrywanie gier, źródła, profile, widoki biblioteki — wyłącznie plan), RESEARCH (źródła do zbadania), KNOWN_ISSUES L-92…L-96.
**Zmieniono:** `editor::exact` (wspólne argumenty kodera `common_args`), `editor::save` (otwarcie i zapis szybki przez pomocnika), `launch-editor-demo.ps1` (wymaga `mf-mediahelper.exe` obok okna).
**Wyniki (generacja `task015-g3`, dane syntetyczne, NVENC):** EXP-01…13 PASS (9/9 Export, 4/4 Size), EXP-14 PASS (sprzęt wykazany licznikiem GPU), FFI-ISO-01 PASS, EDIT-25e-R PASS, GATE-R02 82/82. Limit 25 MB na 1080p60 60 s → plik 23,4 MB w 1 próbie; limity poniżej dolnej granicy kodera (12 MB na zaszumionej scenie, 10 MB na filmie 720p) → brak publikacji z komunikatem (L-93). UI-REG: tylko uruchomienie okna (interakcja NOT RUN).
**Nie zrobione / nie opublikowane:** publikacja zakresów A i B (wymaga zgody właściciela), HEVC/MKV (NotVerified), Phase 05-B, smart rendering, nagrywanie.


### 2026-12-03 — Task 014 — Phase 04-B: zapis dokładny, odzyskiwanie po awarii, niezawodność edytora (LOKALNIE, niezacommitowane, do przeglądu koordynatora)
**Dodano**
- Zapis **dokładny** (do klatki; H.264 + AAC w MP4; `h264_nvenc` domyślnie, `h264_mf` opcjonalnie; VFR zachowane): `edit-core::exact`, `editor::{exact,verify_exact,jobs}`, odczyt zwrotny wyniku, przełącznik szybki/dokładny i okno „Co zostanie zapisane” z formatem w `library-app`.
- `crates/proc-job` (proces pomocniczy w Job Object, limity, anulowanie), `edit-core::recovery` (trwały rejestr zapisów), panel niedokończonych zapisów, `player-ffmpeg::loadcheck` (kontrola modułów po załadowaniu DLL).
- Skrypty: `check-publication.ps1` (PUB-R01) i `test-publication.ps1`, `freeze-measurement.ps1` i `test-freeze.ps1`, `check-ffmpeg-native.ps1` (FFI-R01), `run-task014-{enc01,exact,safety,window,large,gate}.ps1`, `make-task014-large.ps1`, `launch-editor-demo.ps1`; ADR 0029–0034; decyzje D-073…D-079; ograniczenia L-88…L-91; raport [PHASE_04_B](docs/phases/PHASE_04_B_ACCURATE_SAVE_RELIABILITY.md).
**Zmieniono:** utwardzenie ładowania FFmpeg (ścieżka bezwzględna i kanoniczna, wyłączny uchwyt, flagi wyszukiwania; **ścieżka względna jest odrzucana**), `process_control.rs` (tożsamość procesu: przyczyna niestabilności Q-10 = ponowne użycie PID; testy pc2b/pc2c), `quality.ps1` (skrót treści w dowodzie bramki), zasady w CLAUDE.md/AGENTS.md/QUALITY_GATES (zamrożone generacje pomiarowe).
**Skorygowano fakt:** `FMT_IFORMAT` istniał wyłącznie w niezacommitowanym kodzie Task 013, nie w opublikowanym `db26c22` (ADR 0028, ten plik).
**Wyniki:** zapis dokładny 24/24 PASS (nvenc) i 24/24 PASS (MF); bezpieczeństwo pliku 9/9 PASS; EDIT-14R H.264 i HEVC 30 cykli PASS (H.264 +17,9 MiB — blisko limitu 20); EDIT-25 4 PASS i 1 FAIL kryterium oceniającego (L-90); GATE-R01 PASS; FFI-R01 PASS z ostrzeżeniem ACL. **NOT RUN:** pełny dysk, ręczna ocena myszy/klawiatury. Nic nie opublikowano; brak zmian historii Git.

### 2026-12-03 — Task 013 — Phase 04-A: edytor wielu zakresów, oś czasu, pierwszy bezpieczny zapis (LOKALNIE, niezacommitowane, do przeglądu koordynatora)
**Dodano**
- `crates/edit-core` (czas wymierny, indeks pakietów, zakresy i historia, planer zapisu szybkiego, protokół zapisu; `forbid(unsafe_code)`, 73 testy), `crates/editor` (skan, plan, zapis, weryfikacja, `mf-edittool`), `library-app`: panel edytora i samotest okna; `player-ffmpeg`: skan i remux (`mux.rs`), własny SHA-256; ADR 0024–0028, decyzje D-067…D-072, ograniczenia L-76…L-86; skrypty `check-ffmpeg-offsets.ps1`, `make-task013-media.ps1`, `run-task013-*.ps1`; raport [PHASE_04_A](docs/phases/PHASE_04_A_MULTI_RANGE_EDITOR.md).
**Zmieniono:** `player-ffmpeg` (utwardzenie FFI: przypięte SHA-256 DLL, `DLL_LOAD_DIR`, whitelisty; skrypt `check-ffmpeg-offsets.ps1` wychwycił w roboczym kodzie błędny offset `FMT_IFORMAT` (16 zamiast 8) — nie występował w opublikowanym `db26c22`; wszystkie offsety opublikowanej wersji zgadzają się z nagłówkami), `player-mf`/`video.rs` (plan podglądu, backend FFmpeg w oknie jako tryb eksperymentalny), `measure-manifest.ps1` (sekcja `natives`), `Cargo.toml`/`Cargo.lock` (lokalni członkowie, bez nowych pakietów zewnętrznych), dokumentacja.
**Wyniki:** oficjalny przebieg r2 **FAIL** (cykle otwarcia/zamknięcia edytora, H.264: +36,3 MiB pamięci prywatnej wobec ≤ 20 MiB); 19 scenariuszy zapisu PASS, HEVC-UI-01 PASS, TIME PASS (testy); zapis dokładny BLOCKED; miniatury i interakcja myszą NOT RUN. Przebieg r1 (PASS, bez cykli) zachowany.

### 2026-12-02 — Task 012 — Phase 03-A2/B: dokładność seeku, diagnoza dźwięku GG, backend FFmpeg (HEVC), kontrakt osi czasu (checkpoint rozwojowy, opublikowany w Task 013 część A)
**Dodano**
- `crates/player/src/seek.rs` (tryby seeku, `SeekReport`, `ClipTimeline`); `crates/player-ffmpeg` (backend FFmpeg, HEVC + D3D11VA, własne FFI, testy `ffprobe_crosscheck`); `FrameSource`/`FrameOwner`; `Session::{seek_mode, seek_report, timeline, decoder_frames}`, `Backend`; scenariusze `mf-playtool` (PLY-03R, PLY-13R-V/A, HEVC-01…05, EDIT-PRE-01); skrypty `make-task012-*.ps1`, `eval-task012-gg-audio.ps1`, `run-task012-measurements.ps1`.
- Raporty [PHASE_03_A2](docs/phases/PHASE_03_A2_PLAYBACK_ACCURACY.md) i [PHASE_03_B](docs/phases/PHASE_03_B_HEVC_BACKEND.md); ADR 0023; decyzja D-064; ograniczenia L-62b, L-69…L-73.
**Zmieniono:** `poc/playback-poc` (pierwsza klatka po seeku nie jest odrzucana jako spóźniona — poprawka znaleziona pomiarem PLY-08; `FrameSource`), `Cargo.toml`/`Cargo.lock` (nowy członek; `pin-project-lite` 0.2.19 — zgoda właściciela; `libloading` bezpośrednio), `DEPENDENCIES.md`, `UNSAFE_INVENTORY.md`, test `pc2b`/`pc6` w `poc/measurement-harness` (przyczyna L-62; asercje nie osłabione).
**Wyniki:** PASS: PLY-03R, PLY-01/02/05/08, EDIT-PRE-01, HEVC-01…05, PLY-13R-A; **FAIL:** PLY-13R-V (L-71, L-72), LIB-14R2 (bez zmian). Szczegóły i odchylenia (3 przebiegi, własne błędy narzędzia): w raportach fazy. Opublikowano jako commit `feat(player): add accurate seeking and experimental FFmpeg HEVC backend` (Task 013 część A; bez DLL, `tools/`, `perf-results/`). **Backend FFmpeg: eksperymentalny, dostępny przez `mf-playtool`, nie funkcja głównego okna.** Rozliczenie CVE-2026-64831: [DEPENDENCIES](docs/DEPENDENCIES.md).

### 2026-12-02 — Task 011 — Phase 03-A: odtwarzacz wielościeżkowy, wyjście audio WASAPI, tożsamość klipu fp2 (checkpoint rozwojowy, opublikowany w Task 012 część A)
**Dodano**
- `crates/player` (silnik, miks, zegar, `sim`; `forbid(unsafe_code)`), `crates/audio-win` (WASAPI shared; cały `unsafe` ścieżki audio), `crates/player-mf` (`Session`, `mf-playtool` PLY-01…13); w `crates/library-app`: panel odtwarzacza (transport, seek, głośność główna, lista ścieżek z osobną głośnością i wyciszeniem), `ioprobe.rs`, `renderprobe.rs`, `png_out.rs`, `--ui-review`, `--no-audio`, `process_io` w wynikach benchmarku.
- `crates/library`: tożsamość `fp2` (głowa + ogon + do 16 bloków ze środka), ulepszanie `fp1` tylko z dowodem, testy `identity_safety.rs`.
- Skrypty `make-task011-media.ps1`, `run-task011-measurements.ps1`, `eval-task011.ps1`; ADR 0019–0022; decyzje D-060…D-063; raport [PHASE_03_A_MEDIA_PLAYER_AUDIO.md](docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md).
**Zmieniono:** `poc/playback-poc` (`open_stream`, ograniczone zamknięcie); `Cargo.toml` (członkowie), `Cargo.lock` (bez nowych pakietów zewnętrznych), `DEPENDENCIES.md`, `UNSAFE_INVENTORY.md`.
**Wyniki:** PLY-01…12, PLY-14, ISO-01, LIB-ID-R, UI-R01, IO-01, HND-01 PASS; **PLY-13 FAIL** (rzeczywiste klipy), **LIB-14R2 FAIL** (maks. 826,6 MiB); szczegóły w raporcie fazy. Opublikowano jako commit `feat(player): establish multitrack playback and audio integration` (w tym `Cargo.lock`: `pin-project-lite` 0.2.18 → 0.2.19, wycofana wersja; za zgodą właściciela); w tym samym zakresie: README zaktualizowane do stanu faktycznego, zasada aktualności GitHub About w CLAUDE.md i AGENTS.md, rozliczenie ewaluatora (oryginał przywrócony, poprawiona wersja `eval-task011-r1.ps1`).

### 2026-12-02 — Task 010 — Phase 02-B: niezawodność biblioteki, pamięć miniatur, dane użytkownika (checkpoint rozwojowy, opublikowany w Task 011 część A)
**Dodano**
- `crates/library`: tożsamość klipu (`identity.rs`), schemat v2 (`clips.identity`, `user_data`), migracja v1→v2 z migawką, `backup_to`, `purge_orphaned_user_data`, `ThumbCache::clear`, `ThumbGenerator::idle` + `ThumbConfig.idle_release`, `mf-libtool probe-files`; testy `userdata.rs` (13), `identity.rs` (5), `corrupt.rs` (4), +3 testy `thumbs.rs`.
- `crates/library-app`: `data_dirs.rs` (`%LOCALAPPDATA%\MomentForge`, `--data-dir`, `--portable`), `winshell.rs` (Known Folder, natywne okno folderu; jedyny moduł z `unsafe`), `memprofile.rs` (`--memprofile`), `--bench scroll`, panel folderów i przycisk czyszczenia cache.
- Skrypty: `profile-library-memory.ps1`, `run-task010-measurements.ps1`, `eval-task010.ps1`; ADR 0017, 0018; decyzje D-054…D-058; ograniczenia L-56…L-61; raport [PHASE_02_B_LIBRARY_RELIABILITY.md](docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md); sekcja RESEARCH o kompatybilności z GG (zanonimizowana).
**Zmieniono:** domyślnie 1 worker miniatur (było 2); `Cargo.toml` biblioteki-app (funkcje crate `windows`), `Cargo.lock` (bez nowych pakietów); `UNSAFE_INVENTORY.md`, `DEPENDENCIES.md`.
**Wyniki:** LIB-12R, 16–27 PASS (LIB-18 proces pomocniczy N/A; LIB-24 ocena wizualna NOT RUN); **LIB-14R FAIL** (958,6 / 903,0 MiB wobec < 800); szczyt drzewa 595–604 MiB dla 562 miniatur (było 855 MiB dla 400 przy 2 workerach), powrót do ≈ 10 MiB po 10 s; ≈ 16,2 min aktywnych pomiarów z 40 min. Historyczne FAIL LIB-12/LIB-14 (Task 009) bez zmian.
**Dodano w Task 011 część A (publikacja):** rozliczenie niezgodności manifestu (oryginał skryptu runnera odtworzony lokalnie, skrót zgodny z manifestem; wersja w repozytorium zredagowana — [raport §9](docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md)), wpis L-62 (niestabilny test `pc2b_deterministic_race`, bez osłabiania), aktualizacja `README.md` (stan Phase 02-B, wyniki, ograniczenia, zanonimizowane wyniki odczytu 5 klipów GG bez deklaracji zgodności odtwarzania).
**Brak zmian:** historia Git (opublikowany `ef7c812` bez zmian), logo, pliki korpusu i klipy GG (tylko odczyt metadanych 5 klipów), opublikowany checkpoint `ef7c812`.

### 2026-12-02 — Task 009, część C — Phase 02-A Media Core & Library (opublikowany jako checkpoint rozwojowy, commit 9)
**Dodano**
- `crates/media-core` (model, utwardzony parser MP4/Matroska/WebM, sonda, budżety), `crates/library` (SQLite/WAL, skaner, zapytania, usługi, miniatury, `mf-libtool`), `crates/library-app` (`mf-library`: okno biblioteki egui, odtwarzacz H.264 bez dźwięku); zależność `rusqlite` 0.43.0 `bundled`.
- Skrypty: `run-library-bench.ps1`, `eval-library-bench.ps1`, `make-library-corpus.ps1`; ADR 0013–0016; decyzje D-048…D-052; limity L-50…L-55; analiza SteelSeries GG Moments (ze streszczeń wyszukiwarki) w `RESEARCH.md`.
- Testy negatywne bramek N78–N82; raport fazy [PHASE_02_A_MEDIA_CORE_LIBRARY.md](docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md).
**Wyniki:** **LIB-01…11, 13, 15 PASS; LIB-12 FAIL** (przyrost pamięci prywatnej +29,4 MiB w 8 cyklach otwierania, próg 20 MiB; uchwyty stałe); **LIB-14 FAIL** (cold: 114,3 % > 110 %, niestabilne 120,8/106,7/114,3 %); N/A: zimny dysk; NOT RUN: ocena wizualna UI i czas do widocznych miniatur. `quality.ps1 -Mode full -Strict` PASS (239 testów), testy negatywne 82/82, manifest PASS przed/po.
**Zmieniono:** `check-docs.ps1` (DOC-06 dopuszcza `crates/`), `quality.ps1` (Q-11 skanuje `crates/`), `measure-manifest.ps1` (źródła `crates/`), `test-gates.ps1`, `Cargo.toml`/`Cargo.lock`, `.gitignore` (`/library-data/`), `docs/*`, `README.md`.
**Brak zmian:** historia Git (8 commitów, `23bc460`), logo, pliki korpusu; kod Phase 02-A opublikowany za zgodą właściciela jako checkpoint rozwojowy (D-053), nie jako zamknięcie fazy.

### 2026-12-02 — Task 009, części A i B — baseline'y P01-G/P01-H, zasady GitHub, przygotowanie publikacji
**Dodano**
- Dwa osobne lokalne commity: ograniczony baseline P01-G (`feat(poc): establish limited media playback and audio mixing baseline`) i P01-H (`feat(poc): establish virtualized UI performance baseline`); datowane uzupełnienia akceptacyjne w raportach P01-G (§18) i P01-H; HISTORYCZNE FAIL bez zmian.
- `scripts/check-no-workflows.ps1` + bramka **Q-20**, testy negatywne N75–N77; DOC-07 dopuszcza wyłącznie `origin` = `https://github.com/Czekosabe/MomentForge.git`.
- Stałe zasady właściciela (GitHub, tożsamość Git, zakaz Actions i zdalnego CI/CD, cykl publikowania) w `CLAUDE.md`, `AGENTS.md`, `QUALITY_GATES.md §10`; decyzje D-044…D-047.
- Nowy `README.md` (stan rzeczywisty, ograniczenia, status licencji).
**Zmieniono:** dwukrotnie jednorazowo przepisano lokalną nieopublikowaną historię (D-045: tożsamość i trailery; następnie redakcja szczegółów stanu systemu operacyjnego z dokumentacji — wyłącznie pliki Markdown, kod i wyniki bez zmian; hashe w `BASELINES.md`); GitHub Actions wyłączone dla repozytorium (`enabled:false`).
**Brak zmian:** logo, kod P01-G/P01-H poza opisanym rozdzieleniem; kod Phase 02-A nie jest częścią tego wpisu.

### 2026-12-01 — Task 008 — domknięcie P01-G (część A) i P01-H: wydajność UI (część B); kod niezacommitowany
**Dodano**
- **P01-G:** `poc/playback-poc`: `container.rs` (parser MP4/MKV, tożsamość ścieżek, CFR/VFR, offsety, `bind_audio`, `quick_check`), `live.rs` (liczniki żywych obiektów), `mfprobe.rs`, `mf-life` (cykl życia), polecenia `mf-play streams|tracks|mixr`, sondy `sysinfo`, okno Hanna w mikserze; **naprawione defekty znalezione przez G09R** (wyścig po seeku, brak umieszczania bloków audio wg znaczników czasu); `scripts/run-p01g-r.ps1`, `run-hevc-spike.ps1`, `make-p01g-r-media.ps1`, `mf-budget.ps1`; ADR 0011 (HEVC, FFmpeg LGPL; Proposed), D-040/D-041/D-043; L-41…L-48; korekta raportu P01-G (§17).
- **P01-H:** `poc/ui-poc` (`mf-ui`: egui/eframe **0.37.0** + wgpu 30.0.2; `data`, `thumbs`, `video`, `app`), `Presenter::new_scaled/read_back`, `VideoPlayer::open_scaled/read_back`, `scripts/run-p01h.ps1`, ADR 0012 (Proposed), D-042, REQ-PLY-13/14, REQ-UI-01…04, raport `docs/phases/PHASE_01_P01_H_UI_PERFORMANCE.md`; `deny.toml`: dopuszczone `Zlib`, `ISC`; **+332 pakiety** w `Cargo.lock` (rejestr w DEPENDENCIES: 330 nowych wierszy).
**Wyniki (zamrożone buildy, manifesty PASS przed i po):** P01-G: G09R PASS (0 okien ze starą pozycją), L-39 wyjaśnione, regresja G02/G03/G06/G08/G09/G11 PASS, **L38-B FAIL w rejestrze (plateau potwierdzone 600 cyklami)**, HEVC spike (FFmpeg LGPL, `d3d11va`, V4 na obu GPU; H05 1/20 FAIL: otwarty GOP) — budżet 23,1 z 25 min. P01-H: 1199/1200 klatek wideo w oknie (59,95 fps), interwał UI p99 7,8 ms (144 Hz) dla 100–50 000 klipów, bezczynność 1 klatka/10 s, 0 zacięć > 100 ms; **HUI-09 anulowanie miniaturek FAIL w oficjalnym** (wariant wolnego I/O PASS); **podgląd nie jest zero-copy**; proces UI ≈ 530–660 MiB private — budżet ≈ 17,5 z 45 min. Pełna bramka `-Strict` PASS=17 (192 testy).
**Zmieniono:** `Cargo.toml` (członek `poc/ui-poc`), `Cargo.lock`, `deny.toml`, `docs/*` (stan, handoff, roadmap, backlog, wymagania, ryzyka, wydajność, testy, środowisko, research, zależności, inwentarz unsafe, DECISIONS), raport P01-D (§15.7 rozliczenie AMD D04/D16).
**Brak zmian:** logo, historia Git (HEAD `2cfa405`), pliki nagrań właściciela; **brak commita P01-G i P01-H** (brak zgody/warunków).

### 2026-12-01 — Task 007, część C — P01-G: odtwarzanie i wielościeżkowe audio (PoC; kod niezacommitowany)
**Dodano**
- `poc/playback-poc` (nowy crate eksperymentalny): `media` (Media Foundation Source Reader, menedżer D3D11, dowody ścieżki dekodowania), `clock`, `mixer` (polityka headroomu, clip liczony), `sink` (konwersja NV12→BGRA poza ekranem), `player` (wątki, seek z generacjami), `sysinfo`; binarium `mf-play`; `scripts/run-p01g.ps1`, `scripts/make-p01g-media.ps1`; ADR 0010 (Proposed), D-039; REQ-PLY-11/12, REQ-AUD-13; L-37…L-40; raport `docs/phases/PHASE_01_P01_G_PLAYBACK.md`, wpisy w UNSAFE_INVENTORY, DEPENDENCIES, RESEARCH, TESTING, PERFORMANCE.
**Wyniki (zamrożony build, manifest PASS przed i po, 16,2 min w dziennikach + ≈ 17 min niezarejestrowanej diagnostyki (szacunek) = ≈ 34 min):** G01–G12 **PASS**; sprzętowe dekodowanie H.264 1080p60 (V4 na NVIDIA i AMD), 300 s odtwarzania bez klatek spóźnionych, dokładny seek p95 114 ms (0 błędnych klatek), mikser 1/2/4/8 ścieżek (mute, gain, clipping liczony), 100 przełączeń plików, 50 cykli bez wzrostu pamięci po poprawce `Flush`; **HEVC nieobsługiwane na tej maszynie**; MP4 odwraca kolejność strumieni audio.
**Zmieniono:** workspace (`Cargo.toml`: nowy członek), `FEATURE_BACKLOG` (statusy PoC), `ROADMAP`.
**Zmieniono także:** `Cargo.lock` (wyłącznie wpis nowego członka workspace `playback-poc`; 0 nowych pakietów zewnętrznych). **Brak zmian:** zależności zewnętrzne, logo; **brak commita P01-G** (brak zgody).

### 2026-12-01 — Task 007, część A+B — wymagania właściciela i ograniczone domknięcie P01-D
**Dodano**
- `docs/FEATURE_BACKLOG.md` (wymagania właściciela [W], propozycje koordynatora [K], do decyzji [D], eksperymenty [E], zatwierdzone [Z]; tabela śledzenia), REQUIREMENTS sekcje K–T (REQ-MOD, LIB-10…23, SCL, PLY-07…10, EDT-08…13, SAV, SAF, STO, AUD-09…12, PERF, RES), PROJECT_VISION §7, ARCHITECTURE §11, PERFORMANCE §3a i §8, TESTING §6f, QUALITY_GATES §8; D-036, D-037, D-038.
- Kod P01-D: `SizeGate` (twardy limit zapisu), wybór `LowLatencyMode` per dostawca (`default_low_latency`), pomiar etapów pętli i enkodera (`loop_stage_ms`, `stage_ms`), haki `--skip-every`, `--enc-submit-wait-ms`, `--enc-low-latency`.
- `scripts/check-ps-scripts.ps1` + bramka **Q-19**, `scripts/test-p01d-parallel.ps1`, `run-p01d.ps1` generacji 2 (D16–D18, sprzątanie po PID, katalog i dziennik na przebieg), 16 nowych negatywnych testów bramek (N53–N68; razem 74).
**Wyniki (zamrożony build, manifest generacji 2, ok. 14 min pomiarów):** D01, D02, D14, D15, D16, D17, D18, D04 (oba GPU), D06, test równoległy — PASS; **przyczyna pominiętych slotów AMD→AMD zmierzona i naprawiona** (D04 AMD 60 s: 0,056% zamiast 6,55%); AMD→AMD pozostaje niekwalifikowane do automatycznego wyboru. Historyczne FAIL zachowane.
**Zmieniono:** ADR 0009 → Accepted jako ścieżka badawcza; KNOWN_ISSUES L-32, L-33, nowe L-35, L-36.
**Brak zmian:** `Cargo.lock`, zależności zewnętrzne, `unsafe` (17 plików / 192 miejsca), logo.

### 2026-12-01 — Task 006, część B — P01-D: sprzętowe kodowanie wideo (PoC; kod niezacommitowany)
**Dodano**
- `poc/capture-poc`: `mfenc.rs` (asynchroniczny sprzętowy MFT, ICodecAPI z odczytem zastosowanych wartości), `nv12.rs` (BGRA→NV12 na GPU, D3D11 Video Processor), `scene.rs` (deterministyczne sceny SIMPLE/DYNAMIC na GPU), `encode_pipeline.rs` (pierścień NV12, limity, drain, plik boczny PTS), `probe.rs` (wersje NVENC/AMF bez SDK), `build.rs`; binaria `mf-encode`, `mf-encode-dgpu`, `mf-worker-dgpu`; integracja w `wgc.rs`/`worker.rs` (`--encode/--rc/--gop/--enc-*`), `source.rs` (`--scene`), `texpool.rs` (bind RENDER_TARGET); features `windows`: Media Foundation, Direct3D10, Fxc, Variant/Ole (bez nowych pakietów).
- `scripts/run-p01d.ps1` (D01–D15, kryteria w nagłówku), `scripts/run-p01d-supplement.ps1` (jakość PSNR/SSIM), `scripts/measure-manifest-ext.ps1` (manifest rozszerzony: sterowniki, biblioteki, moduły, narzędzia, LUID-y); Q-17 obejmuje nowe procesy.
- ADR 0009 (Proposed), D-033, D-034; L-31…L-34; wpisy w `UNSAFE_INVENTORY.md`, `DEPENDENCIES.md`, `RESEARCH.md`, `QUALITY_GATES.md` §7, `TESTING.md` §6e, `PERFORMANCE.md` §7.7; raport [PHASE_01_P01_D_HARDWARE_ENCODING.md](docs/phases/PHASE_01_P01_D_HARDWARE_ENCODING.md).
**Wyniki (ok. 77 min pomiarów ścianowo; zamrożony build; manifesty podstawowy i rozszerzony PASS przed i po):** PASS — D01, D02, D03, D05, D06 (V4: NVIDIA `VideoEncode` 22,0%, AMD `Video Codec 0` 16,9%), D11 (10 min, CPU łączne 0,049% maszyny), D12, D13, D14, D15; **FAIL — D04** (AMD→AMD: 236 pominiętych slotów, 6,6%), **D07–D10 formalnie** (usterka skryptu: nadpisana zmienna; dane rozmiarów poprawne; PSNR/SSIM uzupełnione pomiarem próbek 30 s: 14/14 PASS). Nie zmierzono: czas GPU konwersji, HEVC przez worker, VMAF.
**Zmieniono:** `UNSAFE_INVENTORY` (po P01-D: 17 plików z unsafe/FFI, 192 miejsca; wcześniej 10 plików, 137 miejsc), `quality.ps1` (Q-17).
**Brak zmian:** `Cargo.lock`, logo, historia Git (brak commita w tej części).

### 2026-12-01 — Task 006, część A — formalne domknięcie capture (A04R3, H10R)
**Dodano**
- `phases::SkipPolicy::A04R3` (≤ 0,1% pominiętych slotów, ≤ 2 kolejne, dryf osi wyjściowej ≤ 1 ms; wiek klatki tylko raportowany), `mf-capture a04r2 --policy a04r3`, scenariusze `A04R3` i `H10R` w `scripts/run-task005.ps1`, `scripts/harness-profiles.ps1` (profile Standard/Gpu/Diagnostic jako zapisane konfiguracje istniejących opcji), D-031…D-033.
**Wyniki (zamrożony build `task006-a-1`, 14,4 min aktywnego pomiaru):** A04R3 **PASS** (0/18 000 pominiętych, statyk 7 140/7 140 poprawnych); H10R **PASS** (p95 kosztu próbki 0,30–0,32 ms, CPU ≤ 0,009%, WS 5,5 MiB). Historyczne FAIL A04R2 i H10@1000 ms zachowane; A10F NOT RUN (przeniesione do P01-D).

### 2026-12-01 — Task 005 — Capture PoC Final Acceptance & Process Isolation (bez commita)
**Dodano**
- `poc/capture-poc`: model **Supervisor + Capture Worker** (D-022, [ADR 0008](docs/adr/0008-capture-process-isolation.md)): `supervisor.rs`, `worker.rs`, `ipc.rs`, `isolation.rs`, binaria `mf-supervisor`, `mf-worker`, `mf-fake-worker` (test double protokołu); `criteria.rs` (A07R2), `phases.rs` (A04R2), `lifecycle` scenariusz `reuse-r2`; `mf-capture a04r2`; `tests/supervisor_fake.rs` (13 testów cyklu życia bez GPU); deterministyczna symulacja ponownego użycia HWND (`identity::judge`).
- Harness: pełny koszt ticku z odczytem GPU i jego podział, błąd interwału, `gpu_reads.csv` (jawne znaczniki odczytów GPU) — profil A11R2.
- `scripts/measure-manifest.ps1` (manifest pomiarowy Create/Verify), kontrola **Q-18** w `quality.ps1 -Mode measure -ManifestPath`, `scripts/run-task005.ps1` (A03F, A04R2+A15F, A05F, A06F, A07R2-A/B, A08F, A09F, A10F, A11R2, A13F, A14F; kryteria w nagłówku), testy negatywne N39–N52 (58 przypadków łącznie).
- ADR 0008; D-026…D-030; L-25…L-28; reguły w CLAUDE.md/AGENTS.md (commit = zgoda + warunki; bezpieczeństwo PowerShell; identyfikowalność pomiarów); raport `docs/phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md`; dopiski w raportach P01-0R i P01-AR.
**Zmieniono**
- `wgc.rs`: opcjonalny dziennik slotów (`slot_log`), licznik postępu pętli (`progress`) i test-only hak zawieszenia; `FrameLog` z parametrem nagłówka. `identity.rs`: reguły tożsamości wydzielone do czystej funkcji `judge`. Q-17 obejmuje wszystkie binaria PoC. `scripts/test-gates.ps1`: ścisła kontrola katalogu tymczasowego przed usunięciem, czyszczenie współdzielonego katalogu docelowego na starcie (stary artefakt z wstrzykniętym defektem dawał fałszywy FAIL kontroli pozytywnej).
- D-022 ZATWIERDZONA jako kierunek ograniczonego PoC; `9bc7493` oznaczony jako lokalny checkpoint nieukończonej pracy.
**Wyniki (zamrożony build, manifest `task005-final-1`, ok. 89,6 min pomiarów):** PASS — A03F 99,994%, A15F, A05F, A06F (54–79 ms), A07R2-A ×2, A07R2-B ×2 (supervisor 118 uchwytów, 1 port ALPC stałe), A08F, A09F, A11R2 ×3 (p95 ≤ 2,24 ms), A12 (za zgodą), A13F, A14F, H01–H05; **FAIL zachowane — A04R2 (1 pominięty slot), H10@1000 ms ×3 (11,1–11,8 ms; brak regresji względem `9bc7493`, kontrola A/B)**; NOT RUN — A10F. `quality.ps1 -Mode full -Strict`: 16 PASS, 160 testów; `test-gates.ps1`: 58/58.
**Brak zmian:** zależności zewnętrzne, `unsafe` (137 miejsc), `Cargo.lock`, logo, historia Git (brak commita w tym zadaniu).


### 2026-11-30 — Task 004 — P01-0R Closure & P01-AR: niezawodność przechwytywania obrazu i scheduler klatek
**Dodano**
- `poc/capture-poc`: `scheduler.rs` (Frame Scheduler: CFR/VFR, arytmetyka wymierna, raport pominiętych slotów, 18 testów deterministycznych w tym 24 h), `texpool.rs` (ograniczona pula tekstur GPU + pomiar czasu kopii GPU), `stream_stats.rs` (histogramy o stałym rozmiarze, `IdTracker`), `identity.rs` (tożsamość źródła: proces/HWND/PID/generacja), `handles.rs` (spis typów uchwytów własnego procesu), `lifecycle.rs` (scenariusze cyklu życia A07R); generacja okna w `mf-source`, fazy `--phases`, znacznik chwili zamknięcia.
- `scripts/run-p01ar.ps1` (A03R–A15, kryteria zarejestrowane w nagłówku), `scripts/measure-lib.ps1` (dopasowanie nazw testów, pokrycie scenariuszy, wiązanie wyników z hashami binariów), scenariusz `H10S`, testy negatywne bramek N27–N38.
- Harness: `--gpu-interval-ms` (osobna kadencja GPU, koszt odczytu GPU raportowany osobno), `ProcMetrics::ws_exceeds_peak_bytes` i liczniki w `summary.json` (L-13), `examples/ws_anomaly.rs`.
- ADR 0007; D-020…D-025; L-21…L-24; raport `docs/phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md`.
**Zmieniono**
- `wgc.rs` przepisany: `Capture` z idempotentnym `shutdown`, jawne powody zakończenia, tryby elementu `Direct`/`Reuse`, kotwica MTA, brak struktur rosnących z czasem (przyczyna wzrostu pamięci A03), koszt ticku harnessu bez odczytu GPU.
- Q-16: wynik musi być związany z bieżącymi binariami i pokrywać zamówione scenariusze; orkiestrator zgłasza `NOT RUN` dla scenariusza bez wyniku.
**Wyniki:** A03R 100% unikalnych klatek (pamięć STABLE, −0,09 MiB), A05R/A06R/A08R/A09R/A10R/A13R/A14/A15 PASS; **FAIL zachowane: A04R (kryterium serii powtórzeń), A07R `same-item` (nachylenie 0,103 > 0,1), A11R (p95 ticku harnessu)**; `quality.ps1 -Mode full -Strict`: 16 PASS, 119 testów; aktywny pomiar ok. 51 min.
### 2026-11-30 — Task 003 część B — P01-A: PoC przechwytywania obrazu (niezacommitowane)
**Dodano**
- `poc/capture-poc` (workspace): `mf-source` (syntetyczne okno D3D11 z maszynowo czytelnym id klatki, bez ramki), `mf-capture` (WGC własnego okna, DXGI Desktop Duplication, inwentarz GPU/LUID, `compare`, `leakprobe`); `scripts/run-p01a.ps1` (scenariusze A01–A13, A07B); zależność `windows` 0.62.2 i pakiety pomocnicze (DEPENDENCIES.md), licencja `Unicode-3.0` w `deny.toml` tylko dla `unicode-ident`.
- Raport `docs/phases/PHASE_01_P01_A_VIDEO_CAPTURE.md`; ADR 0006 (wyniki spike'u), D-019; wpisy L-16…L-20 w KNOWN_ISSUES; `PERFORMANCE.md §7.3`.
**Zmieniono**
- Dokumentacja: ENVIRONMENT (wyświetlacz, mapowanie LUID), ARCHITECTURE §4 i Q-ARCH-07/08, TESTING, RESEARCH, ROADMAP, PROJECT_STATE, HANDOFF; R-03/R-04/R-08 uzupełnione o wynik PoC (**nie zamknięte**).
**Wyniki:** A03 (10 min 1080p60) PASS 100% unikalnych klatek; A12 (DXGI DD, `\\.\DISPLAY1`, za zgodą) PASS; A04/A06/A07 FAIL (przeanalizowane); aktywny pomiar 22,6 min; `quality.ps1 -Mode full -Strict` 16 PASS/0 FAIL w drzewie roboczym.
### 2026-11-30 — Task 003 część A — P01-0R: hardening harnessu pomiarowego (zacommitowane lokalnie)
**Dodano**
- Kontrola drzewa procesów bez wyścigu (start wstrzymany → job → wznowienie), wstrzykiwanie błędów i tryb `legacy` wyłącznie do eksperymentu; metryka wątków na własnym interwale z dynamicznym `NtQuerySystemInformation` (walidacja + zapas Toolhelp); ograniczona, strumieniowa analiza trendów (`analysis.rs`); testy `process_control`, `analysis_limits`, `threads_cadence`.
- `deny.toml`, `scripts/install-cargo-tools.ps1`; cargo-audit 0.23.0 i cargo-deny 0.22.2 lokalnie w `tools/` (ignorowane przez Git); Q-13/Q-14 wymagane.
- ADR 0005 (kontrola procesów i metryka wątków, Accepted), ADR 0006 (wiązania Windows dla P01-A, Proposed); D-016…D-018; raport `docs/phases/PHASE_01_P01_0R_HARNESS_HARDENING.md`.
**Zmieniono**
- `quality.ps1` (Q-16 wymaga rzeczywistych wyników, unikalne nazwy plików wyników, walidacja argumentów, zero wykonanych kontroli = exit 2), `run-p010-measurements.ps1` (dopasowanie nazw testów z prefiksem modułu), `test-gates.ps1` (32 przypadki; oczekiwanie N11 zaostrzone zgodnie z nową polityką).
- Dokumentacja skorygowana (5,1% interwału, margines 0,11 ms, „Ryzen 5 5600H”, rozróżnienie wielkości); wyniki P01-0 zachowane.
**Wyniki:** `quality.ps1 -Mode full -Strict` 16 PASS/0 FAIL; rewalidacja H01–H10 (40,1 min) PASS; cel p95 < 3 ms niespełniony (zob. raport). Commit lokalny: `feat(poc): establish validated measurement harness and quality gates`.
### 2026-11-30 — Task 002 — Phase 01 / P01-0: Rust toolchain i measurement harness (zacommitowane w commicie 2)
**Dodano**
- Środowisko Rust (zgoda D-010): rustup 1.29.3, rustc/cargo **1.100.1**, clippy 0.1.100, rustfmt 1.11.0; `rust-toolchain.toml` (przypięta wersja), `scripts/env.ps1` (PATH tylko w sesji; PATH systemu nietknięty).
- Workspace `Cargo.toml` + `Cargo.lock` + `clippy.toml`; `poc/toolchain-smoke` (dowód kompilacji/linkowania MSVC/x64) i `poc/measurement-harness` (`mf-harness`, `mf-target`): metryki procesu i drzewa (private bytes, working set, CPU, uchwyty, wątki, I/O, wolne miejsce, liczniki GPU per PID), detekcja trendów (Theil–Sen + Mann–Kendall), zapis CSV/JSON, anulowanie, limity i sprzątanie.
- Zależności: `windows-sys 0.61.2`, `windows-link 0.2.1` (rejestr: `docs/DEPENDENCIES.md`); inwentarz `unsafe` (`docs/UNSAFE_INVENTORY.md`).
- `scripts/quality.ps1` (Quality Gate v1: quick/full/measure), `scripts/run-p010-measurements.ps1` (H01–H05, H10, GPU), `scripts/test-gates.ps1` (testy negatywne bramek).
- 59 testów (jednostkowe, H09, end-to-end H06–H08); raport `docs/phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md`.
- `docs/BASELINES.md` (hash baseline commita Phase 00).

**Zmieniono**
- `docs/ENVIRONMENT.md` (Rust, MSVC, SDK, liczniki GPU), `docs/PERFORMANCE.md` (§5.1 parametry trendów, §7.1 wyniki walidacji harnessu), `docs/TESTING.md`, `docs/QUALITY_GATES.md` (§3 bramka kodu), `docs/KNOWN_ISSUES.md` (R-14, L-01, L-07…L-12), `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`, `README.md`, `.gitignore` (bez zmian merytorycznych — `perf-results/` i `target/` już ignorowane).
- Naprawione w trakcie (kod eksperymentalny/skrypty): pusty katalog wyników po błędnym PID; koszt próbki (Toolhelp → `NtQuerySystemInformation`); argumenty tablicowe `pwsh -File` i „zielony” wynik bez wykonanej kontroli w `run-p010-measurements.ps1` i `quality.ps1`; filtr ścieżek w `check-docs.ps1`.

### 2026-11-30 — Task 002 — zamknięcie Phase 00 (przed P01-0; w baseline commicie)
**Dodano**
- `docs/MANUAL_REVIEWS.md` (zapisy ręcznych kontroli G0-09/G0-10), `docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`.
- Decyzje D-012…D-015 w `docs/DECISIONS.md`; rejestr dokumentacji pierwotnej w `docs/RESEARCH.md`; ryzyko R-19 (konfiguracja środowiska testowego).
- `scripts/check-docs.ps1`: tryby `Historical` (względem baseline commita lub kandydata) i `Current`; raportowanie osobno kontroli automatycznych i ręcznych.

**Zmieniono**
- ADR 0002 → Accepted; ADR 0003 → Accepted jako kierunek polityki (konfiguracja i zgodność prawna niezatwierdzone); ADR 0004 pozostaje Proposed (plan badawczy Phase 01); D-011 (licencja aplikacji) otwarta, bez pliku LICENSE.
- `docs/ENVIRONMENT.md`: poziomy weryfikacji sprzętowej V1–V5 w testach FFmpeg.
- `docs/QUALITY_GATES.md` §2: bramki historyczne i aktualne.
- Phase 00 oznaczona jako zamknięta (zatwierdzona przez koordynatora).

### 2026-11-30 — Phase 00 — Project Foundation
**Dodano**
- Lokalne repozytorium Git (`main`).
- `CLAUDE.md`, `AGENTS.md`, `README.md`, `.gitignore`.
- Dokumentacja `docs/`: `PROJECT_VISION`, `REQUIREMENTS`, `ARCHITECTURE`, `ROADMAP`, `PROJECT_STATE`, `HANDOFF`, `DECISIONS`, `QUALITY_GATES`, `PERFORMANCE`, `TESTING`, `KNOWN_ISSUES`, `ENVIRONMENT`, `BRANDING`, `RESEARCH`.
- ADR: `docs/adr/` 0001–0004 + `README.md`.
- Raport fazy `docs/phases/PHASE_00_FOUNDATION.md`.
- `scripts/check-docs.ps1` — bramka dokumentacyjna Phase 00.

**Zmieniono**
- Brak zmian w istniejących plikach (jedynym istniejącym plikiem było logo `assets/branding/Logo MomentForge.png` — nietknięte, hash w `docs/BRANDING.md`).

**Uwagi**
- Brak kodu produkcyjnego, brak instalacji narzędzi, brak przechwytywania ekranu/audio/mikrofonu.
