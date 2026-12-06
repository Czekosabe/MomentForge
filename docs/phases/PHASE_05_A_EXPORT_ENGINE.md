# Phase 05-A — Export Engine, File Size Control & Publication Recovery (Task 015)

> Status: **w toku (lokalnie, niezacommitowane)**. Raport końcowy i wyniki — sekcje 8–10 (uzupełniane po pomiarach). Kryteria w sekcji 5 zostały **zapisane przed pomiarami** (czas utworzenia pliku < czas pierwszego pliku wyników `perf-results/task015/results-*`); po pomiarach nie są zmieniane — odstępstwa trafiają do sekcji „Odchylenia”.

## 1. Zakres

Task 015 ma trzy części: (A) bezpieczne środowisko pracy i odzyskanie ścieżki publikacji, (B) ograniczone zamknięcie bezpieczeństwa edytora (izolacja skanu i szybkiego remuksu w procesie pomocniczym, FFI-R01, EDIT-25e-R), (C) silnik eksportu z kontrolą rozmiaru pliku i panel eksportu w oknie.

**Poza zakresem (nie robione):** faza 05-B, smart rendering, nagrywanie, Instant Replay, instalator, przebudowa UI, wykrywanie gier (tylko dokumentacja i plan — REQUIREMENTS §U).

## 2. Co powstało (stan kodu)

| Element | Gdzie | Uwagi |
|---|---|---|
| Strażnik zasobów RES-01 | `scripts/resource-guard.ps1`, `scripts/test-resource-guard.ps1`, Q-21 w `quality.ps1`/`test-gates.ps1` | testy G1–G8b: 12/12 PASS |
| Model eksportu (czysty, bez unsafe) | `crates/export-core` | jednostki (MB/MiB), żądanie, tabela możliwości (Verified/NotVerified/Unsupported + dowód), geometria (rozmiar/FPS), budżet bajtów, kontroler ≤3 prób, plan; 52 testy |
| Wykonawca eksportu | `crates/editor/src/export.rs` | rozszerza (nie powiela) potok dokładnego zapisu: `exact::common_args`, ten sam proces pomocniczy w Job Object, ten sam protokół `run_save` (plik tymczasowy → weryfikacja → publikacja bez nadpisywania → rejestr odzyskiwania); **pomiar zamkniętego pliku tymczasowego przed publikacją** |
| CLI | `mf-edittool export-plan` / `export` | te same parametry co panel; `--experimental-capabilities` tylko do pomiarów weryfikujących możliwość (wynik oznaczony `experimental:true`) |
| Izolacja skanu i remuksu (FFI-ISO-01) | `crates/editor/src/{helperproto,isolated}.rs`, `src/bin/mf-mediahelper.rs` | skan pliku źródłowego i zapis szybki wykonuje osobny proces w Job Object; brak cichego powrotu do ścieżki w procesie |
| Panel eksportu w oknie | `crates/library-app/src/export_ui.rs`, `editor_ui.rs` | trzeci rodzaj zapisu „eksport”; podsumowanie przed zapisem, oszacowanie vs gwarancja, próba/bajty na żywo, anulowanie, wynik |
| EDIT-25e-R | `crates/edit-core/tests/cleanup_scope.rs` | test zakresu usuwania: tylko dowiedlne pozostałości wcześniejszej sesji, za zgodą; wstrzyknięty brak miejsca |

## 3. Model eksportu — decyzje (ADR 0035–0038)

* **Trzy różne obietnice jakości** (nigdy mieszane): *preferowana jakość* (bez obietnicy rozmiaru), *docelowy bitrate* (rozmiar przybliżony, to nie limit), *maksymalny rozmiar* (twardy limit — plik jest publikowany tylko jeśli **zmierzony** rozmiar zamkniętego pliku ≤ limit).
* **Limit w bajtach (u64), jednostka częścią limitu**: MB = 10^6, MiB = 2^20, GB, GiB; „25” bez jednostki jest odrzucane; zaokrąglanie zawsze w dół.
* **Budżet**: `limit × 8 / rzeczywisty czas trwania wyjścia` minus wszystkie ścieżki audio (kbit/s × czas), narzut kontenera (stały + na klatkę + na pakiet audio, **do kalibracji pomiarem**) i rezerwa (domyślnie 3 %); budżet liczony **osobno dla każdego pliku** (tryb „osobne pliki”) i dla rzeczywistej liczby klatek po decyzji o FPS.
* **Kontroler**: ≤ 3 próby, każda zmienia **wyłącznie** bitrate obrazu, bitrate maleje ściśle, margines 2 %/5 %; po próbie mierzony jest rzeczywisty plik (rozmiar, ładunek obrazu, dźwięku i narzut kontenera); brak obcinania pliku; jeśli się nie da — jasny komunikat z wymaganym bitrate i brak pliku.
* **Tabela możliwości z dowodem**: H.264+AAC+MP4 (jakość) = *Verified* (EDIT-15..20, Task 014); bitrate i maksymalny rozmiar = *NotVerified* do czasu wyniku EXP-05/EXP-06; HEVC, MKV = *NotVerified*; WebM/AV1/Opus = *Unsupported* (brak kodera w buildzie LGPL). **Nie oferujemy** niezweryfikowanych możliwości w panelu; `--experimental-capabilities` istnieje wyłącznie dla scenariusza, który je weryfikuje.
* **Rozdzielczość**: źródło / do 1080p / 720p / 480p / 360p; **nigdy nie powiększamy**; proporcje zachowane; wymiary parzyste; źródło o nieparzystych wymiarach odrzucone (bez przycinania).
* **FPS**: źródło / maks. 60 / maks. 30; **nigdy nie zwiększamy**; konwersja na stałą liczbę klatek (CFR) tylko jawnie wybrana (obniżenie FPS) i pokazana w podsumowaniu; źródło VFR bez wyboru pozostaje VFR.
* **Audio**: wybór/głośność ścieżek jak w edytorze (bez automatycznego miksu); bitrate AAC globalnie i per ścieżka.
* **Koder**: `auto` = pierwszy zweryfikowany (NVENC), brak cichej zmiany kodera w trakcie; twierdzenie „sprzętowo” tylko z dowodem licznika silnika (ENC-01 dla NVENC H.264; Media Foundation — niezweryfikowane).

## 4. Izolacja skanu i remuksu (FFI-ISO-01) i FFI-R01

* Proces `mf-mediahelper.exe` otwiera plik źródłowy bibliotekami FFmpeg; edytor uruchamia go przez `proc_job::run_helper` (Job Object kill-on-close, limit linii i łącznego wyjścia, limit czasu, anulowanie, ≤ 2 jednocześnie, brak procesów bezczynnych — jeden proces na operację).
* Protokół tekstowy (`helperproto.rs`): ciągi z pliku w hex (brak wstrzykiwania linii), liczby pakietów sprawdzane z deklaracją, brak linii `END`/`DONE` = wynik odrzucony, nie użyty częściowo.
* **Nie jest to piaskownica** (proces ma uprawnienia użytkownika). Nie twierdzimy, że hash + ścieżka bezwzględna rozwiązują FFI-R01: folder DLL zapisywalny przez użytkownika/proces o tych samych uprawnieniach pozostaje ryzykiem (TOCTOU między weryfikacją a załadowaniem). Zmniejszenie: weryfikacja SHA-256 całego zestawu przed załadowaniem i przytrzymanie plików bez współdzielenia zapisu/usuwania na czas pracy pomocnika (`HelperTools`), ładowanie z pełnej ścieżki. Pozostaje: `mf-mediahelper.exe` leży obok programu (bez pinowania hashu — do decyzji przy instalatorze), a biblioteki ładuje sam proces pomocniczy po własnej weryfikacji (`Ffmpeg::load`, ADR 0034). Wpis w KNOWN_ISSUES.
* Poza izolacją pozostają: odczyt zapisanego pliku do weryfikacji w procesie edytora (plik utworzony przez nas) oraz odtwarzanie/miniatury (poza zakresem).

## 5. Kryteria scenariuszy (zarejestrowane PRZED pomiarami)

Status: tylko `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`. Wejścia syntetyczne: `film_faststart.mp4` (720p30, 30 s, 2 ścieżki), `film5min.mp4` (720p30, 300 s, 3 ścieżki), `film_vfr.mp4`, `film_5tracks.mp4`, `film_hevc.mp4`, `complex1080p60.mp4` (1080p60, 60 s, 3 ścieżki, dynamiczna scena z szumem — `scripts/make-task015-media.ps1`). Wszystkie wyniki z zamrożonych binariów (generacja `task015-g1`).

| ID | Scenariusz | Kryterium PASS |
|---|---|---|
| RES-01 | Strażnik zasobów | `test-resource-guard.ps1` 12/12; precheck w quality/test-gates; log w `perf-results/task015/guard/` |
| GATE-R02 | Ponowny pełny przebieg negatywnych testów bramek | `test-gates.ps1` 0 niezgodnych z oczekiwaniem; wynik JSON z bieżącej sesji |
| PUB-R02 | Kontrola publikacji | `test-publication.ps1` 17/17; `check-publication.ps1` na zakresie A i B bez błędów blokujących |
| FFI-ISO-01 | Izolacja skanu/remuksu | test `helper_isolation`: skan z pomocnika == skan w procesie (pakiet po pakiecie), plik z pomocnika == plik z procesu (bajt w bajt), błąd na śmieciach/obciętym/brakującym pliku, anulowanie → `cancelled`, limit czasu → błąd, zły folder FFmpeg → komunikat pomocnika, obcy program → błąd; `active_helpers()==0` po każdym kroku |
| EDIT-25e-R | Zakres czyszczenia | test `cleanup_scope`: wstrzyknięty brak miejsca → nic nie opublikowane, brak tymczasowego pliku i wpisu; po czyszczeniu z zgodą usunięty **wyłącznie** zarejestrowany plik wcześniejszej sesji; pliki użytkownika, plik „podobny z nazwy”, plik aktywnej sesji, wpis niejednoznaczny i oryginał nietknięte |
| EXP-01 | Cały film, domyślnie (H.264+AAC+MP4, jakość) | `ok:true`; liczba klatek = źródło; ścieżki audio = wybrane; po zapisie niezależna kontrola (ffprobe deweloperski): kodek, rozmiar, liczba klatek, czas ±2 ms (CFR źródła) |
| EXP-02 | Jeden zakres | liczba klatek = klatki zakresu zgodnie z planem; czas ±2 ms |
| EXP-03 | Złączone wiele zakresów (3) | klatki = suma; kolejność zakresów zachowana (numer klatki odczytany z obrazu, jak EDIT-15) |
| EXP-04 | Osobne pliki (3) | 3 pliki o różnych nazwach, każdy z własnym budżetem; brak nadpisań |
| EXP-05 | Docelowy bitrate | wykonalne tylko po weryfikacji; PASS = rzeczywisty bitrate obrazu w ±25 % celu na scenie złożonej (informacyjnie: to nie limit) |
| EXP-06 | Maksymalny rozmiar: MB vs MiB, 1080p60 60 s | dla limitów 25 MB, 25 MiB, 12 MB: **zmierzony rozmiar ≤ limit w bajtach w każdym opublikowanym pliku**; ≤ 3 próby; limit 25 MB ≠ 25 MiB w liczbie bajtów; rozmiar > 0,8 limitu (informacyjnie: wykorzystanie) |
| EXP-07 | Twardość limitu | limit o 1 bajt poniżej rozmiaru zmierzonego w próbie zwykłej jakości → plik NIE jest opublikowany albo kolejna próba mieści się w limicie; nigdy plik > limit |
| EXP-08 | Niewykonalny limit | limit 0,1 MB na 60 s 1080p60: odrzucone **przed kodowaniem** (brak uruchomionego procesu kodera), czytelny komunikat z wymaganym minimum |
| EXP-09 | Rozdzielczość | 1080p60 → 720p, 480p: wymiary dokładnie jak w planie; źródło 720p z żądaniem 1080p → bez powiększania |
| EXP-10 | FPS | 60 → 30: stały 30 FPS, liczba klatek ≈ połowa (±1); źródło 30 z żądaniem 60 → bez zmiany; VFR bez wyboru → pozostaje zmienne |
| EXP-11 | Audio | wykluczona ścieżka nie występuje w pliku; bitrate AAC per ścieżka przyjęty; 5 ścieżek bez limitu; brak miksu (liczba ścieżek wyjścia = wybrana) |
| EXP-12 | Odmowy wcześnie | WebM, AV1, HEVC/MKV niezweryfikowane, limit bez jednostki, źródło o nieparzystych wymiarach: odmowa z konkretnym powodem **przed** utworzeniem pliku tymczasowego i procesu kodera |
| EXP-13 | Bezpieczeństwo plików | istniejący plik docelowy nie jest nadpisany (kolizja → błąd, plik bez zmian, skrót SHA-256 ten sam); oryginał nietknięty (SHA-256 przed = po); anulowanie w trakcie → brak pliku docelowego i tymczasowego |
| EXP-14 | Zasoby | jeden eksport 1080p60 60 s: czas, CPU procesu (czas procesora), szczyt pamięci prywatnej procesu pomocnika, I/O bajty, licznik GPU Video Encode (dowód sprzętu); wyniki raportowane jako pomiar, bez progu PASS (tylko: brak wzrostu pamięci edytora > 300 MiB, brak procesów po zakończeniu) |
| UI-REG | Regresja okna | `mf-library` scenariusz edytora (zapis szybki, dokładny, eksport) z procesem pomocniczym: brak błędów; ostrzeżenia wyłącznie znane |

Budżet aktywnych pomiarów: ≤ 60 min (15 bramki/zasoby/publikacja; 15 izolacja i regresje edytora; 25 eksport i rozmiar; 5 UI/regresje). Wolne miejsce na dysku ≥ 25 GiB przed każdym przebiegiem; dane wyłącznie syntetyczne.

## 6. Odchylenia, ograniczenia, ryzyka

* **Kryteria dopracowane po próbach deweloperskich (nie oficjalnych)** — historia w [L-96](../KNOWN_ISSUES.md): EXP-03 liczy rozpiętość prezentacji z pakietów (czas w nagłówku strumienia 5,967 s przy 6,000 s rozpiętości — [L-92](../KNOWN_ISSUES.md), występuje też w zapisie dokładnym Task 014); EXP-09 porównuje plik z planem (dokładne wymiary, parzyste, proporcje ≤ 0,5 %); EXP-06 uzupełniono o scenę 720p30 (`film5min`, 90 s) i o przypadki, w których **brak publikacji jest poprawnym wynikiem** (limit poniżej tego, co koder potrafi).
* **Koder NVENC ma dolną granicę** ([L-93](../KNOWN_ISSUES.md)): dla 12 MB na zaszumionej scenie 1080p60 (plik zostaje przy ok. 14,7 MB) i 10 MB na filmie 720p (zostaje przy ok. 10,5 MB) żaden plik nie został opublikowany, kontroler zatrzymał się z komunikatem po polsku (2 i 3 próby). To zachowanie zgodne z twardym limitem, ale oznacza, że **„maksymalny rozmiar” nie jest osiągalny dla każdej kombinacji** — pomoc: niższa rozdzielczość/FPS, mniej ścieżek audio.
* **Tabela możliwości:** tryby *docelowy bitrate* i *maksymalny rozmiar* dla H.264+AAC+MP4 mają dowód (EXP-05, EXP-06, EXP-07, EXP-08); w kodzie nadal jest oznaczone `NotVerified`, a pomiary używały przełącznika `--experimental-capabilities`. **Zmiana stanu w tabeli = zmiana kodu = nowa generacja pomiarowa i przegląd koordynatora** — nie wykonano w Task 015, żeby zamrożona generacja g3 odpowiadała kodowi. HEVC i MKV: **NOT RUN** (poza budżetem; pozostają niezweryfikowane i niedostępne w panelu).
* **Stałe modelu narzutu i rezerwa 3 %** są hipotezą roboczą. Pomiar: 1080p60 60 s, limit 25 MB → plik 23,41 MB (93,6 % limitu, 1 próba); film 720p30 90 s, 25 MB → 23,75 MB (95 %). Rezerwa jest zatem ostrożna (6 % niewykorzystane); nie zmieniono jej bez dalszych danych.
* **UI-REG: częściowo.** Sprawdzono uruchomienie okna z procesem pomocniczym (`launch-editor-demo.ps1 -SelfCheck`: żyje po 8 s, ma okno) i kompilację panelu eksportu. **Interakcja w oknie (panel eksportu, postęp, anulowanie) nie została wykonana automatycznie — NOT RUN**; patrz lista kontrolna (§7).
* **Dowód sprzętu:** EXP-14 pokazuje aktywność silnika Video Encode procesu kodującego (11 niezerowych próbek z 58; maks. ok. 100 %) — `hardware_demonstrated=True` dla NVENC; Media Foundation nie zmierzono.
* **Ograniczenia izolacji (FFI-R01):** [L-95](../KNOWN_ISSUES.md); nie twierdzimy, że hash i ścieżka bezwzględna rozwiązują zapisywalny folder DLL.
* **Nie zrobione:** bramka Q-12/Q-13 zależą od pełnego Strict (§9); publikacja zakresów A i B — wymaga zgody właściciela (§10); Phase 05-B, smart rendering, nagrywanie.

## 7. Instrukcja uruchomienia i ręczna lista kontrolna dla właściciela

Kompilacja (obie binarki są potrzebne; okno szuka `mf-mediahelper.exe` obok siebie):

```powershell
cargo build --release -p editor -p library-app
pwsh -File scripts/launch-editor-demo.ps1            # okno na SYNTETYCZNYCH klipach (kopie), osobny folder danych
pwsh -File scripts/launch-editor-demo.ps1 -SelfCheck # tylko sprawdzenie uruchomienia
```

Sprawdzone w tej sesji: `-SelfCheck` → okno „MomentForge - Biblioteka i odtwarzacz (Faza 03-A)” działa. Lista ręczna (**NOT RUN przez Claude — wymaga człowieka**):

1. Otwórz klip → „Edytuj” → zaznacz zakres → „Eksportuj…”: panel pokazuje podsumowanie (kontener, kodek, rozdzielczość, FPS, audio) oraz osobno **estymację** i **gwarancję**.
2. Tryb „Maksymalny rozmiar”: wpisz 10/25/50/100 MB (przyciski) lub własną wartość **z jednostką**; „25” bez jednostki jest odrzucone.
3. Start → widać postęp i numer próby; „Anuluj” zatrzymuje proces i nie zostawia pliku docelowego ani tymczasowego.
4. Wynik: nazwa pliku, rozmiar w bajtach, informacja o limicie; ponowny eksport do tej samej nazwy jest odrzucony (brak nadpisania).
5. Limit zbyt mały (np. 1 MB na długi klip): komunikat z podpowiedzią (rozdzielczość, FPS, audio, limit), brak pliku.
6. Oryginał nietknięty (rozmiar i data bez zmian).

Eksport z wiersza poleceń (do pomiarów): `target\release\mf-edittool.exe export --ffmpeg-dir <folder bin FFmpeg> --input <plik> --whole --mode size --limit "25 MB" --experimental-capabilities --out-dir <folder> --name wynik.mp4`.

## 8. Wyniki

Oficjalna generacja **`task015-g3`** (zamrożone binaria `mf-edittool`, `mf-mediahelper`, `mf-library`; manifest zweryfikowany po pomiarach: PASS, 186 źródeł, 3 binaria, 4 skrypty; zbiór źródeł `5BEEF05BA19C`). Wyniki JSON: `perf-results/task015/official-g3-*.json` (poza Git). Dane syntetyczne, NVENC H.264, LGPL FFmpeg n8.1.3.

| ID | Status | Wynik |
|---|---|---|
| RES-01 | PASS | `test-resource-guard.ps1` 12/12; precheck w quality/test-gates; dziennik strażnika (49 wpisów) |
| GATE-R02 | PASS | `test-gates.ps1`: 82 przypadki, 0 niezgodnych z oczekiwaniem, kod wyjścia 0, 13 min 20 s pod strażnikiem |
| FFI-ISO-01 | PASS | `helper_isolation` (ignorowany, uruchomiony): skan z pomocnika == skan w procesie, plik z pomocnika == plik z procesu bajt w bajt, błędy na śmieciach/brakującym pliku, anulowanie, limit czasu, zły folder FFmpeg, zły program; 0 pomocników po teście |
| ISO-OVERHEAD | PASS (informacyjnie) | mediana skanu przez pomocnika vs w procesie: 529 vs 13,5 ms (30 s), 621 vs 74,5 ms (300 s), 1980 vs 1402 ms (duży plik); szybki zapis 1,5 s vs 0,5 s, bajty identyczne |
| EDIT-25e-R | PASS | `cleanup_scope`: wstrzyknięty brak miejsca → nic nie opublikowane, brak pliku tymczasowego i wpisu; po czyszczeniu za zgodą usunięty wyłącznie zarejestrowany plik wcześniejszej sesji; pliki użytkownika, plik podobny nazwą, plik aktywny, wpis niejednoznaczny i oryginał nietknięte; bez zgody nic nie usunięto |
| EXP-01 | PASS | cały film: H.264 1280×720, 900 klatek, 2 ścieżki audio, 17,56 MB w 5,75 s |
| EXP-02 | PASS | jeden zakres: 300 klatek, 10 s |
| EXP-03 | PASS | 3 zakresy: 180 klatek, rozpiętość 6 s (czas w nagłówku strumienia 5,967 s — L-92) |
| EXP-04 | PASS | 3 osobne pliki po 60 klatek |
| EXP-05 | PASS | cel 4000 kbit/s → obraz 4208 kbit/s (+5 %; tolerancja ±25 %) |
| EXP-06 | PASS | 1080p60 60 s: 25 MB → 23 408 040 B (1 próba); 25 MiB → 23 408 099 B (1 próba); 12 MB → **nie opublikowano** (2 próby, koder nie schodzi poniżej ok. 14,7 MB — L-93); film 720p 90 s: 25 MB → 23 748 858 B; 10 MB → nie opublikowano (3 próby, ok. 10,5 MB). **Żaden opublikowany plik nie przekracza limitu.** |
| EXP-07 | PASS | 1 MB, 2 MB, 4 MB: brak publikacji z komunikatem (wymagany bitrate, minimum, o ile bajtów za dużo); 6 MB: opublikowano 5 345 558 B |
| EXP-08 | PASS | 0,1 MB na 60 s 1080p60: odrzucone przed kodowaniem w 2,7 s, 0 plików |
| EXP-09 | PASS | 720p → 1280×720, 480p → 854×480 (zgodnie z planem, proporcje ≤ 0,08 %), źródło 720p z żądaniem 1080p → 1280×720 |
| EXP-10 | PASS | 60→30: stałe 30/1, 600 klatek; 30 z żądaniem 60: 300 klatek; VFR pozostaje zmienne |
| EXP-11 | PASS | wykluczona ścieżka nie występuje; 5 ścieżek zachowane; brak miksu |
| EXP-12 | PASS | 6 kombinacji odrzuconych przed kodowaniem, 0 plików |
| EXP-13 | PASS | kolizja nazwy odrzucona (skrót pliku bez zmian), oryginał nietknięty, anulowanie bez pliku docelowego |
| EXP-14 | PASS (pomiar) | 1080p60 60 s, limit 25 MB: 22,6 s; proces okna szczyt 19,4 MiB prywatnej pamięci; proces kodujący szczyt 833 MiB, CPU 32,5 s, odczyt 1152 MiB, zapis 22 MiB; GPU Video Encode: 11 niezerowych próbek z 58 (maks. ok. 100 %) → sprzęt wykazany; 0 procesów pozostawionych |
| UI-REG | PASS częściowo / NOT RUN | uruchomienie okna z pomocnikiem PASS; interakcja w oknie NOT RUN |
| PUB-R02 | patrz §9 | |

Historia: przebieg `task015-g2` (Export 9/9, Size 4/4, Isolation 4/4 PASS; Resources 1 FAIL z błędu skryptu) — [L-96](../KNOWN_ISSUES.md). Przebiegi deweloperskie (`perf-results/task015/dev/`) nie są oficjalnym dowodem.

Budżet aktywnych pomiarów (60 min wg podziału 15/15/25/5): **suma przekroczona; czasy podane z logów, bez precyzyjnego rejestru.** GATE-R02 13 min 20 s (kategoria bramek, w limicie 15 min); Export + Size ok. 3 + 3 min w g2 i ponownie w g3 (ok. 12 min łącznie, kategoria 25 min — w limicie); izolacja ok. 3 min; zasoby ok. 1 min; testy izolacji ok. 1 min; pełny Strict (§9) osobno. Przekroczenie sumy wynika z przebiegów deweloperskich, powtórzenia grup w g3 po błędzie własnego skryptu (L-96) i Strict. Powtórzenie g3 wykonano bez ponownego pytania właściciela o zwiększenie kategorii, bo było konieczne do przypisywalności wyniku — **do zgłoszenia koordynatorowi**.

## 9. Bramki jakości

* **Pełny Strict** (`quality.ps1 -Mode full -Strict`, pod strażnikiem zasobów, kod wyjścia 0): **18 PASS, 0 FAIL, 0 BLOCKED, 0 NOT RUN, 2 N/A** (Q-16/Q-18 poza trybem `full`); 524 testy w debug i 524 w release; rustfmt, clippy `-D warnings`, `cargo audit` i `cargo deny` PASS, Q-11 (unsafe/FFI: 170 plików, 29 z unsafe/FFI, bez nowych), Q-12 (351 pakietów zewnętrznych, bez nowych), Q-19, Q-20. Log: `perf-results/task015/quality-strict.log`, JSON: `quality-strict.json` (poza Git). Dotyczy **całego bieżącego drzewa** (Task 013 + 014 + 015 razem).
* **Bramki dokumentacji** `check-docs.ps1 -Mode All`: 0 FAIL (przed dopisaniem ostatnich sekcji raportu; powtórzone na końcu zadania — zob. HANDOFF).
* **GATE-R02:** 82/82, patrz §8. **RES-01:** 12/12.
* **PUB-R02:** `test-publication.ps1` — **17/17 PASS**. `check-publication.ps1 -Action Check` dla zakresów A i B: **NOT RUN / BLOCKED** z dwóch powodów: (1) zgoda właściciela jest rekordem związanym ze skrótem zakresu i wymaga frazy wpisanej w **interaktywnej** konsoli (`-Action Approve`) — agent nie może jej złożyć; (2) **zakres B (Task 013 + 014) nie istnieje już jako osobny stan**: robocze drzewo zawiera dodatkowo zmiany Task 015 w tych samych plikach (`editor/src/{exact,save}.rs`, `mf-edittool.rs`, `library-app`, `Cargo.toml/lock`, dokumenty), a migawki stanu po Task 014 nie zachowano. Zakres A (poprawka FFI) istnieje w klonie `perf-results/task014/split/scopeA` (9 plików; stan z Task 014, **nie został ponownie przetestowany w Task 015**).
* **Publikacja:** żadnego `git add`, `commit` ani `push` nie wykonano. README i opis GitHub About nie zmieniane (nic nie opublikowano).

## 10. Następny krok

Rekomendacja dla koordynatora i właściciela (decyzje, nie czynności agenta): **(a)** przegląd Task 015; **(b)** wybór między: (i) opublikować zakres A osobno (klon `scopeA`, wymaga ponownego Strict w klonie, `Prepare` → `Approve` interaktywnie → commit `fix(player): harden FFmpeg loading and validate native ABI`) i zakres B jako jedną publikację obejmującą Task 013 + 014 + 015 (całe bieżące drzewo, na którym Strict przeszedł — wymaga zmiany wcześniejszej zgody właściciela, bo ta mówiła o Task 013 + 014), albo (ii) odtworzyć stan Task 013 + 014 przez usunięcie zmian Task 015 (kosztowne, ryzykowne, bez migawki); **(c)** ręczna ocena panelu eksportu (§7); **(d)** decyzja o stanie tabeli możliwości (Verified dla H.264/MP4 bitrate i max-rozmiar) — zmiana kodu → nowa generacja pomiarowa. Szczegóły: [HANDOFF.md](../HANDOFF.md).
