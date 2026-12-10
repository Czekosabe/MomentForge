# Task 029 — Phase 06-C: Independent Process Audio Capture

Status: **ZAAKCEPTOWANE WARUNKOWO PRZEZ KOORDYNATORA (2026-12-10, D-203); publikowane jako commit 27 `feat(audio): capture independent test process audio on separate tracks` po zaliczeniu bramek** (rozliczenie akceptacji: §19). Decyzje D-196…D-205, [ADR 0061](../adr/0061-process-loopback-audio-capture.md) (przyjęty w ograniczonym zakresie), ograniczenia L-229…L-238.

## 1. Cel i zakres

Rzeczywiste przechwytywanie dźwięku **co najmniej dwóch własnych, niezależnych procesów testowych**, każdy na osobnej ścieżce, razem z obrazem, na wspólnej osi czasu Recording Core — z obiektywnym dowodem izolacji, synchronizacji, rozliczenia próbek i zgodności z Recording Core.

Autoryzacja (polecenie §3): wyłącznie własne procesy testowe uruchomione przez sterownik testu i ich zweryfikowane procesy potomne, syntetyczne tony/impulsy/cisza, wyłącznie `INCLUDE_TARGET_PROCESS_TREE`, najwyżej 300 s jednego ciągłego przebiegu, zapisy tylko w katalogach testowych ignorowanych przez Git; własne okno testowe dla A/V. **Poza zakresem i nie wykonano:** mikrofon i inne wejścia, dźwięk całego systemu, loopback urządzenia, tryb EXCLUDE, gry, Discord, przeglądarka, prywatne aplikacje, zmiana urządzenia domyślnego, głośności i routingu, urządzenia wirtualne, Instant Replay, Task 030. Właściciel nie był angażowany w testy.

## 2. Warunki wejściowe

| Punkt | Wynik |
|---|---|
| README: wpis 1080p60 | Poprawiony: wynik PoC przechwytywania (Phase 01) oddzielony od nagrywarki; Task 027 — historyczna niestabilność (L-205); Task 028 — stabilizacja wyłącznie dla kontrolowanego źródła D3D (L-221 dla GDI); dodane sekcje Task 028 i Task 029. |
| Rejestr źródeł P01-B | Strony Microsoft Learn przeczytane 2026-12-10 (`docs/RESEARCH.md`, „Ustalenia z odczytu P01-B”); status `READ 2026-12-10`. Niespójność minimalnej kompilacji potwierdzona: 20348 (struktury, tryb, próbka) vs 20438 (uwagi `ActivateAudioInterfaceAsync`). |
| Kompilacja Windows i dostępność API | Środowisko: Windows 11 (spełnia oba progi); aktywacja process loopback działa (≈ 15 ms), co potwierdza dostępność API w tym środowisku. Szczegóły systemu nie są zapisywane (zasada prywatności). |
| Migawka startowa | `chk-task029-start-20261210` (PASS). |

## 3. Architektura (skrót; szczegóły w ADR 0061)

- `recording-core::audio` (bez `unsafe`): cecha `AudioFeed`, `Placer` (umieszczanie pakietów na osi czasu z tolerancją 2 ms, liczone luki/nałożenia/rozgrzewka/po końcu/dopełnienie/przycięcie), `DriftFit`, wątek ścieżek `run_tracks` (zapis z opóźnieniem `HOLD` = 500 ms, pamięć ≤ 3 s na ścieżkę).
- `recording-core::pipeline`: `run_live_with_audio` — źródła dźwięku startują przed koderem (odmowa źródła = odmowa nagrania, utworzone pliki usuwane), początek osi = `t0` slotów obrazu, ścieżki kończą się dokładnie na długości wideo, przycięcie ścieżki zapisanej poza krótsze wideo, strażnik przerywający wątek ścieżek przy każdym wyjściu.
- `crates/audio-capture-win` (jedyne `unsafe` dla dźwięku): `identity` (tożsamość i drzewo procesu), `loopback` (WASAPI process loopback INCLUDE, zdarzenia, ograniczona kolejka, nadzorca tożsamości co 100 ms, przekazanie pakietu dopiero po późniejszej udanej kontroli), `analysis` (niezależna analiza pliku), narzędzia testowe `mf-audiogen`, `mf-audio-worker`, `mf-audio-drive`; `mf-capwin` (Task 027/028) zyskał wzór `--pattern flash`.
- Format roboczy: 48 kHz, 2 kanały, s16 (`AUTOCONVERTPCM`); mux: AAC na ścieżkę w MP4.

## 4. Tożsamość źródła (D-198)

PID + czas utworzenia; pełna ścieżka obrazu; SHA-256 z listy dozwolonych (pracownik nagrywający sam odrzuca każdy skrót inny niż `mf-audiogen.exe` obok niego); rodzic źródła = proces kontrolujący (sterownik); źródło nie jest nagrywarką ani jej przodkiem; **każdy** proces drzewa (konserwatywnie: każdy proces, którego zapisany rodzic jest członkiem, niezależnie od czasu utworzenia; proces niedający się otworzyć, a nadal widoczny, jest odrzucany) musi być dozwolony. Kontrole: przed aktywacją, po aktywacji, przed pierwszymi próbkami, co 100 ms w trakcie, przy zatrzymaniu. Pakiet trafia do nagrania dopiero po kontroli, która rozpoczęła się po jego odczycie; pakiety niepokryte kontrolą są przy utracie odrzucane i liczone (`unverified_dropped_*`). Generator działa bez konsoli (inaczej potomek `conhost.exe` łamie regułę drzewa).

## 5. Generatory i scenariusze

Generator `mf-audiogen`: role A 500 Hz, B 1370 Hz, C 3110 Hz (wabik — ten sam plik, uruchomiony przez sterownik, **nie** źródło), K 830 Hz (dziecko A, `--spawn-child`); ton −30 dBFS (zakres −60…−24; z kliknięciami ton ≤ −30, suma ≤ −24 dBFS); kliknięcie 6 kHz −30 dBFS, 30 ms, w każdej pełnej sekundzie QPC **poza sekundami podzielnymi przez 5** (tożsamość sekundy), umieszczane na czasie miksu strumienia; wzory `tone`, `gated`, `pause`; najwyżej 300 s życia procesu (opóźnienie startu wliczone).

Scenariusze sterownika (`mf-audio-drive`, każdy w Job Object): `abc` (A, B na dwóch ścieżkach, C działa), `a-alone`, `b-alone`, `ab`, `child` (K na ścieżce A), `late` (B od 3 s), `stop-one` (B kończy się w połowie: jawna utrata, liczona cisza, nagranie trwa), `patterns` (bramkowanie i pauza strumienia), `repeat` (5 nagrań), `video-lost` (okno testowe zamknięte w połowie: ścieżki kończą się na długości wideo), `av` (okno D3D błyskające w tych samych sekundach QPC), odmowy `neg-not-allowed`, `neg-wrong-created`, `neg-wrong-hash`, `neg-dead`, `neg-same-twice`, `neg-uncontrolled`, `exit-early`, `fault-disk` (błąd zapisu ścieżki → jawny błąd, bez zawieszenia).

## 6. Metoda weryfikacji (dowód z pliku)

Sterownik dekoduje gotowy plik FFmpeg-iem (bez kodu nagrywarki): poziom ról oknami 100 ms (Goertzel z oknem Hanna), odniesienie szumu 2330 Hz, kliknięcia 6 kHz (okna 2 ms), błyski (obraz 16×9 w skali szarości). Progi (nagłówek `mf-audio-drive.rs`, zarejestrowane przed przebiegami oficjalnymi): obecność p90 ≥ −60 dBFS i ≥ szum + 40 dB; przesłuch ≤ odniesienie − 60 dB (≤ −90 dBFS dla ścieżki bez roli), oceniany na ≥ 50 % okien; długość ścieżki = długość wideo ± 50 ms; ciągłość (luki + nałożenia ≤ 0,5 % ścieżki, błędy czasu + pakiety bez danych ≤ 1 %); pokrycie tonu ciągłego ≥ 99 % okien; tożsamość znaczników (żaden na pominiętej sekundzie, najwyżej jeden brakujący); synchronizacja ścieżek |mediana| ≤ 20 ms, dryf ≤ 5 ms; A/V |mediana| ≤ 20 ms, maks. ≤ 40 ms, dryf ≤ 5 ms (średnie tercji, oceniany przy ≥ 120 parach); rozliczenie, finalizacja, brak przepełnienia, brak porzuconych wątków, brak pozostawionych procesów.

**Zmiany metody przed przebiegami oficjalnymi (jawnie, z powodem; żadna po wyniku oficjalnym):** (1) generator klika na czasie miksu, nie urządzenia (opóźnienie renderowania różniło się między strumieniami o ≈ 10 ms); (2) próg synchronizacji ścieżek 5 → 20 ms (stałe przesunięcie między strumieniami process loopback −6,5…+6 ms bez dryfu, nieobserwowalne dla nagrywarki, L-231); (3) dryf = mediana ostatniej tercji − pierwszej (pojedyncze błyski spóźnione o klatkę przy starcie przesuwały nachylenie o ±15 ms); (4) dryf A/V = różnica średnich tercji, oceniany przy ≥ 120 parach (rozdzielczość jednej klatki, przesunięcia dwumodalne +10/−7 ms, L-233); (5) po niezależnym przeglądzie dodano kryteria ciągłości, pokrycia, użytecznych okien i tożsamości znaczników (zaostrzenie). Najdłuższe nagranie 280 s (D-201).

## 7. Wyniki przebiegów rozwojowych (nieoficjalne; `perf-results/task029/dev`)

Najważniejsze ustalenia: `STATUS_HEAP_CORRUPTION` przez `Drop` dla `PROPVARIANT` (L-229, naprawione); `conhost.exe` w drzewie (naprawione); pozycja urządzenia zawsze 0 i `GetBufferSize` niewiarygodne (L-230); poziom przechwycony −40,5 dBFS w skali narzędzia analizy (rzeczywiście −43,45 dBFS na kanał, L-232, L-237); przesunięcie między strumieniami (L-231); za krótki margines generatorów i okna (≈ 6 s) powodował koniec źródeł przed końcem nagrania i dźwięk zapisany poza krótsze wideo → przycinanie ścieżek (D-199) i margines 20 s; dryf A/V przy 1080p60 nierozstrzygalny z kilku par (L-233).

## 8. Zamrożenie i manifest

`aud-g1` i `aud-g2` — **nieudane zamrożenia** (lista binariów rozdzielona przez program budżetu na przecinkach/średnikach; częściowe kopie pozostawione do wglądu, nieużywane w żadnym pomiarze, L-235). **`aud-g3`**: `perf-results/task029/frozen-aud-g3` (`mf-audio-drive`, `mf-audio-worker`, `mf-audiogen`, `mf-capwin`), `manifest-aud-g3.json` (278 źródeł, 5 konfiguracji, 4 binaria, skrypt `scripts/measure-task029-audio.ps1`), migawka `gen-aud-g3`. Po pomiarach: weryfikacja manifestu **PASS**, rejestr zamrożeń **PASS** (76 generacji, 322 artefakty).

## 9. Wyniki oficjalne (`aud-g3`; `perf-results/task029/official/result-aud-g3-part{1,2}.json`, poza Git)

**Część 1: 23 PASS / 0 FAIL / 0 BLOCKED / 0 NOT RUN (446 s). Część 2: 4 PASS / 0 FAIL (336 s).** Każdy przebieg raz, bez powtórzeń.

| Przebieg | Wynik | Synchronizacja ścieżek (mediana / maks.) | A/V (mediana / maks. / dryf) | Najmniejszy odstęp przesłuchu |
|---|---|---|---|---|
| AUD-29-A `abc` 30 s × 3 | PASS ×3 | +1,5/1,5; −3,0/3,0; −3,5/4,0 ms | — | 74,6 / 76,2 / 76,8 dB |
| `a-alone`, `b-alone` 20 s | PASS | — | — | 75,0 / 76,0 dB |
| `ab` 20 s | PASS | −5,5 / 5,5 ms | — | 73,8 dB |
| `child` 20 s (K na ścieżce A) | PASS | — | — | 77,6 dB |
| `late` 20 s | PASS | −5,5 / 6,0 ms | — | 77,0 dB |
| `stop-one` 20 s | PASS | — | — | 72,1 dB (sprostowanie §19.4: wcześniej podane „60,0 dB” było błędem skryptu podsumowania) |
| `patterns` 20 s | PASS | — | — | 77,3 dB |
| AUD-29-C: 6 odmów, `exit-early`, `fault-disk` | PASS ×8 | — | — | — |
| AUD-29-D `repeat` (5 × 5 s), `video-lost` 20 s | PASS ×2 | `video-lost`: −4,5 / 4,5 ms | `video-lost`: 5,8 / 32,3 / (12,4, nieoceniany) | 77,8 dB |
| AUD-29-E `av` 1080p60 30 s × 3 | PASS ×3 | +0,5/1,0; −0,5/1,5; −1,5/2,0 ms | 10,8/11,8; 6,5/8,0; 12,2/13,2 ms (dryf raportowany: 0,06; −0,13; −0,44) | 76,9 / 74,7 / 76,5 dB |
| **AUD-29-L `av` 1080p60 280 s** | **PASS** (32 kontrole) | −7,5 / 10,0 ms, dryf 0,00 ms (224 pary) | **+9,0 / 10,5 ms, dryf −0,13 ms** (224 pary) | 73,8 dB |

Odmowy (dokładne powody): spoza listy dozwolonych; czas utworzenia różny (ponownie użyty PID); zły SHA-256; proces nie działa; to samo źródło dla dwóch ścieżek; źródło nieuruchomione przez proces kontrolujący. Poziom obecności we wszystkich przebiegach −40,4…−40,6 dBFS w skali narzędzia analizy (zawyżonej o 3,01 dB, L-237; rzeczywiście ≈ −43,4 dBFS na kanał, L-232). Długi przebieg: obie ścieżki 280,0000 s = wideo, 13 440 000 ramek, 0 luk, 0 nałożeń, 0 błędów czasu, pokrycie 2800/2800 okien, znaczniki 224/224 bez pominiętych sekund (obie ścieżki i obraz).

## 10. Zasoby (długi przebieg, próbkowanie ≈ 1 s, raportowane)

Pracownik nagrywający: 44,7 s CPU w 302 s (≈ 14,8 % jednego rdzenia, łącznie z obrazem 1080p60), prywatna pamięć 82,6 → 90,7 MiB (jeden skok ≈ 170 s, potem płasko), uchwyty 396–401, wątki ≈ 21 w trakcie przechwytywania. Koder (`ffmpeg`): ≈ 17,8 % rdzenia, do 352,6 MiB prywatnej pamięci. Generatory: ≤ 0,05 % rdzenia, ≈ 2 MiB. Okno testowe: ≈ 2 %. Kryteria: nachylenie pamięci prywatnej 0,308 MiB/min ≤ 2 (PASS); uchwyty i wątki PASS — **ale koniec „części ustalonej” wypadł w fazie finalizacji pracownika** (uchwyty 401 → 237), więc ta kontrola sama w sobie słabo dowodzi braku wycieku; dowodem są wartości z fazy przechwytywania powyżej (L-235).

## 11. Niezależny przegląd

Jeden niezależny przegląd kodu (wyłącznie odczyt; 15 ustaleń, brak potwierdzonego blokera, jedno „potencjalny bloker”). Wszystkie ustalenia o znaczeniu poprawiono **przed** zamrożeniem `aud-g3` (D-202): (1) konserwatywne drzewo procesu + odmowa procesu niedającego się otworzyć; (2) przekazanie pakietu dopiero po późniejszej kontroli tożsamości, odrzucenie niepokrytych przy utracie, nadzorca co 100 ms, `HOLD` 500 ms; (3) tożsamość sekund znaczników; (4) ciągłość i pokrycie; (5) minimum użytecznych okien; (6) znacznik czasu z przyszłości → błąd czasu; (7) uchwyt zdarzenia zamykany po zwolnieniu klienta; (8) strażnik przerwania wątku ścieżek i sprzątanie przy błędzie startu wątku; (9) przycinanie tylko skraca i nie dotyczy ścieżki z błędem zapisu; (10) źródło odrzucone za niespójność nie dokłada pakietów, liczone `rejected_packets`; (11) NOT RUN daje kod wyjścia 1 skryptu pomiaru; (12) parametry aktywacji na stercie, porzucane razem z operacją przy przekroczeniu czasu; (13) głośność kliknięcia −30 dBFS, opóźnienie wliczane do 300 s; (14) pracownik sam weryfikuje listę dozwolonych. Pozostałe: (15) bez regresji — potwierdzone testami.

## 12. Jakość kodu i testy

`cargo fmt --all --check` PASS; `cargo clippy --workspace --all-targets --locked -- -D warnings` PASS (w tym `undocumented_unsafe_blocks = deny`); testy: `recording-core` 116 + integracyjne, `audio-capture-win` 10 jednostkowych + 2 statycznej reguły źródeł, `capture-win` 46 — PASS. Reguła źródeł (`tests/source_rule.rs`): dokładnie jedna aktywacja, wyłącznie process loopback INCLUDE; zakazane: EXCLUDE, enumerator urządzeń, punkty końcowe, `waveIn`, sterowanie głośnością, zmiana urządzenia domyślnego. Pełne bramki: §13.

## 13. Bramki końcowe

Pełny `test-gates` i pełny Strict uruchamiane na tym drzewie po zakończeniu dokumentacji — dowody: `perf-results/gate-negative-tests.json` (`test-gates`) i `perf-results/last-quality-full-strict.json` (pełny Strict, skrót drzewa), poza Git; wyniki w raporcie końcowym zadania dla koordynatora (dokumenty nie są zmieniane po bramkach, aby dowód Strict pozostał związany z tym drzewem). `check-docs -Mode All` i `check-no-workflows` — PASS przed bramkami.

## 14. `unsafe`

Wyłącznie `crates/audio-capture-win/src/{identity,loopback}.rs` — inwentarz: [UNSAFE_INVENTORY.md](../UNSAFE_INVENTORY.md) („Task 029”). `recording-core` pozostaje `forbid(unsafe_code)`.

## 15. Ograniczenia

L-229…L-238 ([KNOWN_ISSUES](../KNOWN_ISSUES.md)): `Drop` dla `PROPVARIANT` (rozwiązane); znaczniki czasu process loopback wyprowadzone z pozycji strumienia — dryf zegara urządzenia względem QPC nieobserwowalny przez to API; stałe przesunięcie między strumieniami do ≈ 10 ms; obniżenie poziomu ≈ 13,4 dB w silniku Windows, poza potokiem MomentForge (L-232; narzędzie analizy +3,01 dB, L-237); rozdzielczość A/V jednej klatki; resztkowe okno odpytywania tożsamości (proces dołączający i opuszczający drzewo między kontrolami) i nieudokumentowana semantyka drzewa; słabości metody (koniec części ustalonej, 280 s zamiast 300 s, nieudane zamrożenia `aud-g1/g2`); niezbadane: gry i inne aplikacje, 4/8 generatorów (propozycja S2), zmiana urządzeń, przebiegi > 280 s, resampler, UI.

## 16. Zgodność z autoryzacją

Przechwytywano wyłącznie procesy `mf-audiogen` uruchomione przez sterownik (i dziecko K), w trybie INCLUDE; obraz — wyłącznie własne okno `mf-capwin`. Brak mikrofonu, loopbacku urządzenia, EXCLUDE, zmian głośności/urządzeń/routingu, urządzeń wirtualnych; nagrania wyłącznie w `perf-results/task029` (ignorowane przez Git), nic nie wysłano poza komputer. Tony −30 dBFS, kliknięcia −30 dBFS (szczyt ≤ −24 dBFS), najdłuższy ciągły przebieg generatora ≤ 300 s.

## 17. Budżet

Zob. raport końcowy; rejestr: `perf-results/task029/budget`.

## 18. Następny krok

Ocena koordynatora — wykonana (§19). Kandydaci (wyłącznie na osobne polecenie): [propozycja Task 030](PHASE_06D_AUDIO_PROPOSAL.md); D-149 (rzeczywisty test gry) przed powiązaniem z wykrywaniem gier.

## 19. Task 029 — Final Acceptance & Publication (2026-12-10; D-203…D-205)

### 19.1 Wznowienie
HEAD = `origin/main` = `61bf162` (sprawdzone także zdalnie); pełny skrót drzewa przed zmianami akceptacji `1D3C252BB2F38B24061B7E3800B015135999DFCD6CFC693699CAF0E0258E645C` (identyczny z dowodem Strict z §13); migawki `chk-task029-start-20261210`, `chk-task029-final-20261210` — Verify PASS; migawka wznowienia `chk-task029-accept-start-20261210` (PASS); manifest `aud-g3` i rejestr zamrożeń — PASS. Ewidencja budżetu uzupełniona o koszt pierwszego przeglądu (278 s — czas raportowany przez środowisko agenta, wpis „estimated”, nie pomiar rejestru), drugiego przeglądu (262 s, j.w.) i diagnostyki L-232 (40 s — oszacowanie, nie pomiar).

### 19.2 L-234 — bezpieczeństwo źródła
Zob. [KNOWN_ISSUES L-234](../KNOWN_ISSUES.md) i D-204. Potwierdzone w kodzie i testach: pochodzenie (pracownik przypina skrót `mf-audiogen.exe` leżącego obok niego; źródło musi mieć ten skrót, pełną ścieżkę, czas utworzenia i rodzica = proces kontrolujący); walidacja PID + czasu utworzenia (test `neg-wrong-created`: ponownie użyty PID odrzucony); brak wyboru dowolnego procesu (`neg-not-allowed`, `neg-wrong-hash`, `neg-uncontrolled`); potomkowie — generator tworzy wyłącznie kopię siebie (K) bez dalszych potomków, Job Object ma tylko `KILL_ON_JOB_CLOSE` (ograniczenie przez kod, nie przez system); utrata tożsamości → liczona cisza, odrzucenie pakietów niepokrytych kontrolą; brak szerszego zakresu (reguła statyczna: jedna aktywacja, wyłącznie process loopback INCLUDE). **Odpytywanie co 100 ms nie jest gwarancją izolacji dowolnego drzewa procesów** (L-234, L-238) — zakres testowy jest bezpieczny dzięki pochodzeniu własnych procesów; przed rzeczywistymi aplikacjami wymagane osobne rozliczenie względem modelu bezpieczeństwa i zgody użytkownika.

### 19.3 L-232 — poziom dźwięku
Zob. [KNOWN_ISSUES L-232, L-237](../KNOWN_ISSUES.md). Etapy (szczyt sinusa na kanał): wygenerowane −30,00 dBFS → (silnik Windows) → przechwycone/zapisane/zakodowane bez zmiany amplitudy → zdekodowane −43,45 dBFS; koder/dekoder AAC: jedność (−30,00 → −29,96 dBFS w teście syntetycznym). Obniżenie ≈ 13,4 dB (a nie 10,5 dB: narzędzie analizy zawyża poziom o 3,01 dB przez `-ac 1`, L-237; werdykty bez zmian). Głośność główna punktu końcowego (odczyt): 0 dB. Brak defektu potoku MomentForge; L-232 pozostaje otwarte z dokładnym opisem.

### 19.4 Synchronizacja, dryf, metoda
Stan dryfu i resamplingu: D-205. Przebieg 280 s — jawne odstępstwo (D-201, D-203); nie jest przedstawiany jako 300 s. `stop-one`: najmniejszy odstęp przesłuchu **72,1 dB** (przed zaokrągleniem w wyniku: 72,1; wszystkie kontrole „absent” z odstępem ≥ 72,1 dB; kontrola po zatrzymaniu B: 0 okien poniżej progu) — wcześniejsze „60,0 dB” w §9 i L-235 było błędem skryptu podsumowania raportu (odczytał liczbę progu z opisu kontroli), nie wynikiem; próg bez zmian. Pięć zmian metody (§6) — rozliczenie względem wymagań propozycji: D-205 (jedyne poluzowanie względem propozycji: dopuszczenie 1 brakującego znacznika; w wynikach 0 brakujących).

### 19.5 Drugi (ukierunkowany) niezależny przegląd
Tylko odczyt, priorytety z polecenia §6: **0 BLOCKER / 0 MAJOR**, 3 MINOR, 6 NOTE ([L-238](../KNOWN_ISSUES.md)). Potwierdzone jako poprawne: konserwatywne drzewo, przekazanie po kontroli i odrzucanie niepokrytych pakietów, cykl życia COM/aktywacji, kolejność zwalniania, zatrzymanie i sprzątanie wątków, obie tożsamości rozliczenia, ograniczone kolejki i bufory, lista dozwolonych w pracowniku. Odpowiedzi: pracownik nie może przechwycić procesu innego niż `mf-audiogen.exe` uruchomiony przez proces kontrolujący (zastrzeżenia: proces kontrolujący nie jest weryfikowany jako `mf-audio-drive`; identyczna kopia `mf-audiogen.exe` w innej ścieżce byłaby przyjęta); brak aktywacji innej niż process loopback INCLUDE; pakiet odczytany po ostatniej udanej kontroli nie trafia do pliku; generator tworzy wyłącznie kopię siebie i tylko z `--spawn-child`; brak nieograniczonych kolejek. Kod nie został zmieniony (MINOR nieosiągalne z autoryzowanymi generatorami; zmiana źródeł unieważniłaby `aud-g3`).

### 19.6 Ważność `aud-g3` i bramki
Kod produkcyjny, konfiguracja i skrypty pomiarowe nie zmieniły się od zamrożenia (manifest `aud-g3` PASS po zmianach dokumentacji akceptacji) — dowody `aud-g3` pozostają ważne; `aud-g1`/`aud-g2` — nieudane częściowe zamrożenia (bez zmian); `aud-g4` nie utworzono. Bramki końcowe na drzewie commitu 27 (`-CommitDelta 1`): pełny `test-gates` i pełny Strict — wyniki i skrót drzewa w raporcie końcowym dla koordynatora oraz w dowodach `perf-results/` (poza Git); poprzedni Strict (§13) dotyczy wcześniejszego drzewa i nie jest przypisywany temu.
