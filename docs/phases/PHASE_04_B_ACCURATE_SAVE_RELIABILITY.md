# Phase 04-B — Zapis dokładny, odzyskiwanie po awarii i niezawodność edytora (Task 014)

Status: **ZREALIZOWANE LOKALNIE, do przeglądu koordynatora; nic z Task 014 nie jest zacommitowane ani opublikowane.** Data: 2026-12-03. Materiał testowy: wyłącznie syntetyczny (`scripts/make-task013-media.ps1`, `scripts/make-task014-large.ps1`); żadne prywatne nagranie ani biblioteka SteelSeries GG nie zostały otwarte, zapisane, przycięte, skopiowane, przeniesione ani usunięte.

> Nie deklarujemy ukończenia Phase 04. Zapis dokładny działa dla źródeł H.264 (HEVC: komunikat), interakcja myszą/klawiaturą nie była symulowana (ocena ręczna właściciela, §P), izolacja skanu/remuxu/odtwarzacza FFmpeg jest tylko zaprojektowana (ADR 0031).

## A. Stan początkowy i zgody

* HEAD = `origin/main` = `db26c22`; ~60 wpisów niezacommitowanych (cały Task 013). Zgody (okno dialogowe): zakres (wydzielenie poprawki FFI, stabilizacja Q-10 + kontrola publikacji, start Phase 04-B, istniejące komponenty kodowania), testy (materiały syntetyczne i okna, procesy pomocnicze i testy awarii, do 60 min aktywnych pomiarów, niesłyszalny endpoint audio), publikacja: **obie, warunkowo** (każdy zakres osobno, dopiero po pełnym Strict tego zakresu, audycie bezpieczeństwa i kolejnym potwierdzeniu dokładnej listy zmian; bez pusha bez tego potwierdzenia; funkcje Task 014 nie są objęte).
* Brak commitów i pushy w Task 014 (liczba commitów lokalnych: 12, jak w PROJECT_STATE).

## B. Rozliczenie przedwczesnej publikacji Task 012

D-073 (DECISIONS), ADR 0029, `scripts/check-publication.ps1` (PUB-R01; `Prepare`/`Approve`/`Check -Phase PreCommit|PrePush`; fraza zgody `PUBLIKUJ <zakres> <skrót12>` wpisywana w interaktywnej konsoli, nie przez agenta; nigdy nie wykonuje commita ani pusha) i `scripts/test-publication.ps1` (17 przypadków na tymczasowych repozytoriach, bez sieci). Historii nie przepisano.

## C. Stabilizacja Q-10 (GATE-R01)

* **Przyczyna:** nie niestabilność czasowa, lecz **ponowne użycie PID** w `pc2b` — test uznawał za „ocalałego” nowy, niezwiązany proces o tym samym numerze. Naprawa: tożsamość `(pid, czas utworzenia)` w `process_control.rs`; nowe testy: `pc2b` świadomy tożsamości i `pc2c` (ponowne użycie PID nie jest ocalałym). Dowód mocy detekcji (poprzednia sesja): stary test 6/6 FAIL, nowy 6/6 PASS pod długotrwałym obciążeniem generującym PID-y.
* **GATE-R01** (`scripts/run-task014-gate.ps1`, kryteria w nagłówku przed pomiarem): A — `process_control` ×5 osobno: **5/5 PASS** (8 testów każdy, ~23 s); B — `cargo test --workspace --release --locked` ×2: **2/2 PASS** (458 testów, `process_control` 8 w obu). Historia: pierwszy przebieg B ×2 i jego powtórzenie oznaczone FAIL przez **błąd własnego wyrażenia regularnego oceny** (testy przechodziły) — L-90; nie zmieniono kryterium, poprawiono ocenę, powtórzono. Historyczny FAIL Q-10 (Task 013) zachowany w L-87.

## D. Poprawka bezpieczeństwa FFI i publikacja Task 013

* Utwardzenie: ADR 0034 (przypięcie SHA-256 wyłączonym uchwytem, ścieżka bezwzględna, flagi wyszukiwania, kontrola modułów po załadowaniu, walidacja offsetów względem nagłówków). **FFI-R01: PASS** (offsety względem nagłówków; SHA-256 przypięć = `Get-FileHash`; zestaw przypięty = 4 DLL); **WARN**: folder DLL zapisywalny dla grup Użytkownicy/Użytkownicy uwierzytelnieni.
* **Podział zakresu (próba, zakres A):** w czystym klonie (`perf-results/task014/split/scopeA`, `origin` = autoryzowany adres, bez commita) zbudowano wariant z samą poprawką FFI (HEAD + `ffi.rs` bez zapisu/remuxu, `lib.rs` bez skanu/muxu, `loadcheck.rs`, `sha256.rs`, testy, skrypty ABI). Wynik: **kod da się wydzielić** — `cargo fmt --check`, `clippy -D warnings` i testy `player-ffmpeg` (6 + 4 + 5, 2 ignorowane — wymagają `tools/`) przechodzą. **Nie wykonano:** dokumentacji zakresu A i `quality.ps1 -Strict` w klonie (wymaga rozdzielenia dokumentów zawierających treść Task 013/014: UNSAFE_INVENTORY, KNOWN_ISSUES, DECISIONS, CHANGELOG, bramki Q-11/Q-12/DOC) — **NOT RUN**. Jedyna zmiana zachowania względem `db26c22`: ścieżka względna do DLL jest odrzucana (komunikat). Publikacja któregokolwiek zakresu: **nie wykonana, nie zatwierdzona**; zakres B (Task 013) nadal wymaga pełnego Strict i akceptacji (EDIT-14 FAIL nie jest zamknięty w oficjalnym sensie Task 013 — patrz §N).

## E. GitHub About, autorstwo, Actions

Nie zmieniano (brak publikacji). Zasady z CLAUDE.md obowiązują; `scripts/check-no-workflows.ps1` w bramkach; brak plików w `.github/workflows/`; README/CHANGELOG opisują wyłącznie stan lokalny, bez deklaracji ukończenia.

## F. Dostępne enkodery i uzasadnienie wyboru

Zestaw LGPL n8.1.3 (BtbN): `h264_nvenc`, `h264_mf`, `aac`; **brak** `libx264`/`libx265`. ENC-01 (120 s syntetycznego materiału 720p30, 3 ścieżki audio; wyniki `perf-results/task014/enc01.json`):

| Enkoder | Tryb | Czas | Rozmiar | PSNR / SSIM | Sprzęt wykazany |
|---|---|---|---|---|---|
| `h264_nvenc` (domyślny) | VBR, jakość `cq 21`, bez docelowego bitrate, `maxrate` 40 Mbit/s | 10,7 s (11,2×) | 80,7 MiB (5,4 Mbit/s) | 52,5 dB / 0,9989 | **tak** (silnik VideoEncode, 7/8 próbek > 0, maks. 72 %) |
| `h264_mf` (opcjonalny) | tryb jakości 75, sprzęt wymuszony | 10,6 s (11,3×) | 72,8 MiB (4,85 Mbit/s) | 49,6 dB / 0,9981 | **nie** (0/52 próbek); brak górnego limitu bitrate |

Źródło: H.264 2,57 Mbit/s (więc ponowne kodowanie 2× większym strumieniem — jakość „zbliżona”, nie identyczna; limit rozmiaru poza zakresem).

## G. Architektura zapisu dokładnego

`edit-core::exact` (czysty plan: klatka w `[start,end)`, segment = PTS pierwszej klatki → koniec ostatniej; blokady zamiast cichych zapisów) → `editor::exact` (`planned_format` pokazywany przed zapisem; graf filtrów `trim`/`atrim` na tickach całkowitych, `interleave` dla obrazu, `concat` dla audio, osobny łańcuch na ścieżkę z prawdziwą ciszą i opcjonalnym stałym wzmocnieniem; do 64 zakresów na plik) → proces pomocniczy (`proc-job`, ADR 0031) → protokół zapisu ADR 0027 (plik tymczasowy → **odczyt zwrotny** `verify_exact_output` → publikacja bez nadpisania). W oknie: przełącznik „szybki / dokładny”, wybór kodera i jakości, okno „Co zostanie zapisane” z formatem, granicami i tym, czego nie zachowuje.

## H. Wyniki zapisu pojedynczego i wielu klipów

`scripts/run-task014-exact.ps1`, **zamrożony** `mf-edittool.exe` generacji `task014-g1`, kryteria przed pomiarem w nagłówku; niezależna wyrocznia (znaczniki czasu pakietów źródła; numer klatki z 16-bitowego paska w obrazie; audio z sygnału):

* nvenc: **24/24 PASS**; `h264_mf`: **24/24 PASS**. EDIT-15 (poza klatką kluczową; 1 klatka; 2 klatki; koniec filmu; 60 fps, GOP 240, 3 B-klatki), EDIT-16 (5 min → 2 min, 8 zakresów, jednoklatkowe segmenty, 65 zakresów → komunikat, nic nie zapisano), EDIT-17 (osobne klipy), EDIT-18 (przesunięcia 0/500/1500 ms, 5 ścieżek, `film_offset`), EDIT-19 (stałe wzmocnienie ×0,5 ±12 %, wyciszenie w podglądzie ≠ wyłączenie, wyłączenie usuwa ścieżkę), EDIT-20 (VFR z postojem 700 ms — największy odstęp klatek zgodny ±2 ms; GOP 5; GOP otwarty), plus kontrole negatywne **EDIT-NEG1** (kontrola obrazu odrzuca cięcie szybkie poza klatką kluczową: 330 zamiast 329 klatek) i **EDIT-NEG2** (kontrola audio odrzuca błędne przesunięcie).
* Wada znaleziona i naprawiona w trakcie: `concat` dodawał 9 ms na styku segmentu z postojem VFR (szacuje czas ostatniej klatki średnim odstępem) → `interleave`, plus kontrola czasu wszystkich klatek w `verify_exact_output`.
* Test okna (`run-task014-window.ps1`, `mf-library.exe` zamrożony): zapis dokładny przez okno PASS (czas obrazu 4,967 s dla 5,0 s wybranych: strumień wideo bez czasu ostatniej klatki; kryterium ±0,07 s).
* Wiele klipów = **częściowy sukces** (ADR 0032): opublikowane pliki zostają; brak atomowości całego zestawu; nic nie jest kasowane przy błędzie kolejnego.

## I. Ścieżki audio i oś czasu

Wszystkie ścieżki zachowane z identyfikatorami, nazwami, językami i przesunięciami; prawdziwa cisza przy późnym starcie (EDIT-18a: ciszę sprawdza RMS < próg, początek tonu ±30 ms; AAC priming ±100 ms w odczycie zwrotnym). Rozróżnione i pokazane osobno: **wyciszenie w podglądzie** (nie zmienia pliku), **wyłączenie z wyniku** (ścieżka znika), **stałe wzmocnienie** (wymaga kodowania, nigdy nie jest pokazywane jako kopiowanie pakietów; w zapisie szybkim blokuje).

## J. Jakość, czas zapisu, rozmiar

Patrz tabela F (ENC-01) i scenariusze: zapis 20 s ze środka pliku 1080p ≈ 6,8 s (×2,9 czasu rzeczywistego, przy encoderze sprzętowym, w tym start procesu i odczyt zwrotny); 20 s 720p ≈ 2 s. Szczegóły i liczby w `perf-results/task014/*.json` (ignorowane przez Git). Metryki jakości: PSNR/SSIM względem segmentu źródła (tylko ENC-01); w scenariuszach — poprawność klatek i sygnałów, nie ocena wizualna.

## K. Izolacja procesów i bezpieczeństwo FFI

`proc-job`: Job Object `KILL_ON_JOB_CLOSE`, przypisanie przed wznowieniem, bez powłoki, limity (linia 4 KiB, stdout 16 MiB, stderr 16 KiB), timeout zawieszenia, anulowanie z zabiciem drzewa. Testy: 4 + 7 jednostkowych/integracyjnych (m.in. drzewo z potomkami). Scenariusze: EDIT-22 (zabicie aplikacji → pomocnik umiera, pozostałość raportowana, bez zgody zostaje, ze zgodą usunięta; plik użytkownika, obcy `.part`, działające zadanie i uszkodzony wpis nietknięte), EDIT-23a (zabicie kodera → uporządkowany błąd, nic nie zostaje), EDIT-24 (anulowanie po 3 s → koniec po 4,3 s). Skan/remux/odtwarzacz FFmpeg w procesie okna: projekt izolacji w ADR 0031 (niewdrożony). Folder roboczy po twardym zabiciu aplikacji: L-89.

## L. Odzyskiwanie porzuconych plików tymczasowych

ADR 0032, `crates/edit-core/src/recovery.rs` (8 testów) + `savesafe` (wpis przed plikiem; tożsamość właściciela pid + czas utworzenia; żywotność przez `WaitForSingleObject`, bo uchwyt do zakończonego procesu można jeszcze otworzyć — błąd znaleziony i naprawiony, test regresji). Interfejs: panel „Poprzedni zapis został przerwany…” z przyciskami „Usuń niedokończone pliki” i „Zostaw i ukryj”. Nic nie jest wznawiane ani publikowane.

## M. Bezpieczeństwo oryginałów i plików

`scripts/run-task014-safety.ps1` (zamrożony `mf-edittool.exe`): **9/9 PASS** — EDIT-21a istniejący cel; 21b kolizja po rozpoczęciu zapisu; 21c dowiązanie pod nazwą docelową; 21d 6 zabronionych nazw; 21e zmiana źródła w trakcie (odmowa, nic nie opublikowano); 22; 23a; 24; **EDIT-26**: 11 plików oryginałów ma niezmienione SHA-256. **NOT RUN:** rzeczywisty pełny dysk (EDIT-21 „brak miejsca” tylko jednostkowo).

## N. Cykl życia edytora i zasoby (EDIT-14R)

Kryteria zarejestrowane **przed** pomiarem w nagłówku `run-task014-window.ps1`: uchwyty ≤ 5/cykl średnio (od 2. cyklu), pamięć prywatna po ostatnim cyklu ≤ +20 MiB względem pierwszego (próg Task 013, ten sam zakres; bez przycinania working set; bez zmiany progów po pomiarze). Zamrożony `mf-library.exe` generacji `task014-g1`:

| Klip | Cykle | Uchwyty/cykl | Pamięć prywatna | Wynik |
|---|---|---|---|---|
| H.264 (Media Foundation) | 30 | +0,1 (1639 → 1641) | **+17,9 MiB** (618,9 → 636,8; limit 20 — **blisko limitu**) | PASS |
| HEVC (FFmpeg, eksperymentalny) | 30 | −0,0 (1488 → 1487) | −1,9 MiB | PASS |

Ten przebieg nie unieważnia FAIL z Task 013 (r2: +36,3 MiB / 8 cykli; EDIT-14 pozostaje FAIL w historii); L-86 aktualizowane. Szczytowy working set okna: 409 MiB (H.264), 350 MiB (HEVC).

## O. Test dużego źródła (EDIT-25)

Syntetyczne źródło 1920×1080 30 fps ~80 Mbit/s, 510 s, **4,76 GiB** (`make-task014-large.ps1`, 156 s; wolne miejsce ≥ 25 GiB sprawdzane przed każdym krokiem: min. 65,8 GiB). Zamrożony `mf-edittool.exe` generacji `task014-g2-large`: **EDIT-25a PASS** (dokładny zapis 20 s ze środka: 6,8 s, ×2,9 czasu rzeczywistego, szczytowy working set narzędzia **32 MiB**, 32,3 MiB wynik); **25b PASS** (dwa zakresy, w tym koniec pliku: 5,5 s, 32 MiB); **25c PASS** (zapis szybki 2×60 s: 5,2 s, 39 MiB, 1147 MiB); **25d PASS** (SHA-256 źródła bez zmian). **EDIT-25e FAIL** — błąd kryterium sprawdzającego (nieograniczone do bieżącego przebiegu: 4 stare foldery `mf-exact-*` po EDIT-22, utworzone przed EDIT-25) — L-89/L-90; wynik zachowany bez zmiany.

## P. Uruchomienie lokalne i lista kontrolna ręczna

Zweryfikowane polecenie startu (sprawdzenie, że okno działa i ma tytuł; **nie** ocena interakcji):

```powershell
pwsh -File scripts/launch-editor-demo.ps1            # okno na kopii syntetycznych klipów, izolowane dane, FFmpeg z tools/ffmpeg-lgpl
pwsh -File scripts/launch-editor-demo.ps1 -SelfCheck # tylko sprawdzenie startu
```

Skrypt kopiuje 5 klipów syntetycznych do `perf-results/task014/demo/clips`, dane do `.../demo/data` i uruchamia `target/release/mf-library.exe --data-dir … --add-folder … --ffmpeg-dir <folder DLL>` (zbudować: `cargo build --release -p library-app`). Prawdziwa biblioteka właściciela nie jest używana.

**Lista kontrolna ręczna (NOT RUN przez agenta — wymaga człowieka z myszą):** (1) „Edytuj zakresy…” na `film5min.mp4`; (2) dodanie zakresu z kursora i przez wpisanie czasu (`1:23.456`); (3) próba nakładania → komunikat, bez zmiany; (4) przeciągnięcie granicy myszą, Ctrl+Z / Ctrl+Y = 1 krok; (5) przełączanie zakresów (tabela), kółko/przewijanie osi; (6) głośność i wyciszenie ścieżki w podglądzie; (7) przełącznik szybki/dokładny: okno „Co zostanie zapisane” pokazuje granice, format, koder; (8) zapis dokładny wielu zakresów, wynik odtworzyć zewnętrznym odtwarzaczem; (9) anulowanie w trakcie zapisu; (10) zamknięcie okna w trakcie zapisu → po ponownym starcie panel niedokończonych zapisów.

## Q. Bramki, manifesty, budżety

* **Manifesty** (zamrożone kopie, `scripts/freeze-measurement.ps1`, rejestr `perf-results/frozen-registry.json`): `task014-g1` (`mf-library.exe`, `mf-edittool.exe`; 170 źródeł, 5 plików konfiguracyjnych, 8 skryptów, natywne: `bin`/`include` FFmpeg i archiwum) — użyty w EDIT-14R, EDIT-15…20, EDIT-21…26; `task014-g2-large` (`mf-edittool.exe`, skrypty EDIT-25, manifest źródła dużego pliku). `edittool` g1 = g2 (identyczne SHA-256). `freeze-measurement.ps1 -Action Check`: **PASS** (wszystkie zarejestrowane generacje).
* **Bramki:** `quality.ps1 -Mode full -Strict` **PASS = 18** (FAIL 0, BLOCKED 0, NOT RUN 0, N/A 2; 458 testów; bez nowych pakietów zewnętrznych), `check-docs -Mode All` PASS, `check-no-workflows` PASS, `test-freeze` 10/10, `test-publication` 17/17, `freeze-measurement -Action Check` PASS. **NOT RUN:** `test-gates.ps1` (testy negatywne) — zabity przez system przy niskiej pamięci, nie powtórzony; Strict powtórzono po ostatniej edycji dokumentacji: ponownie PASS = 18 (`quality-full-strict-2.log`). Brak procesów resztkowych `mf-*`/`ffmpeg`.
* **Budżet pomiarów aktywnych** (szacunek z czasów w logach, nie ze stopera; zgoda: ≤ 60 min, kategorie 10/10/30/10): bramki/bezpieczeństwo ≈ 15 min (**przekroczono kategorię 10 min o ≈ 5 min**: dwa zbędne powtórzenia GATE-R01 B po błędzie własnego skryptu ≈ 5 min i wcześniejszy dowód Q-10 stary/nowy); cykl życia ≈ 4 min; kodowanie/dokładny zapis/walidacja ≈ 24 min (w tym EDIT-25 ≈ 4 min); odzyskiwanie/izolacja/UI/regresje ≈ 6 min. Suma ≈ 49 min (< 60). Przekroczenie kategorii zgłaszam jawnie; łączny limit zachowany.

## R. Stan Git

HEAD = `origin/main` = `db26c22`; wszystkie zmiany Task 013 i 014 w drzewie roboczym (niezacommitowane); nowy klon pomocniczy `perf-results/task014/split/` (ignorowany). Brak tagów, gałęzi `backup/*`, workflowów.

## S. Otwarte ryzyka i rekomendacja dla Phase 05

Ryzyka: L-84 (interakcja myszą/klawiaturą nie automatyzowana), L-86 (pamięć okna ~450 MiB, EDIT-14R blisko limitu), L-89–L-91 (patrz KNOWN_ISSUES), `h264_mf` bez wykazanego sprzętu, WARN ACL folderu DLL, brak izolacji skanu/remuxu/odtwarzacza, brak rzeczywistego testu pełnego dysku. **Rekomendacja:** przed Phase 05 (nagrywanie) — (1) przegląd koordynatora zakresów A i B, pełny `-Strict` dla każdego, (2) ręczna ocena edytora wg listy §P, (3) decyzja o izolacji FFmpeg (ADR 0031) i inteligentnym renderowaniu (ADR 0033), (4) nie zaczynać nagrywania bez osobnego zadania.
