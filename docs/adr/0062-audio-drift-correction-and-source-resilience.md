# ADR 0062 — Ograniczona korekcja dryfu zegara źródeł audio, trwała utrata tożsamości i symulowane źródła niezależne (D-206…D-212; przyjęcie D-215)

Status: **PRZYJĘTY W OGRANICZONYM ZAKRESIE** (koordynator, 2026-12-10, D-215): bezpieczny Recording Core, estymacja dryfu, ograniczona korekcja częstotliwości, resampler Catmull-Rom, jawne rozliczanie próbek, obsługa utraty źródła, ograniczone bufory. Bez deklaracji zweryfikowanej korekcji fizycznego zegara mikrofonu; `E_NOINTERFACE` przyjęty jako wynik negatywny w badanym środowisku i trybie API. Wpisany przez agenta wykonawczego 2026-12-10 (Task 030, Phase 06-D). Uzupełnia [ADR 0061](0061-process-loopback-audio-capture.md) (przyjęty w ograniczonym zakresie, D-203) i go nie zastępuje. Zakres autoryzacji bez zmian: własne procesy testowe, process loopback INCLUDE; mikrofon i inne fizyczne wejścia — nieautoryzowane.

## Kontekst

Task 029 zostawił: dryf zegara urządzenia nieobserwowalny przez process loopback (L-230), korekcję wyłącznie wstawieniami/odrzuceniami bloków > 2 ms (D-205), trzy ustalenia przeglądu (L-238), narzędzie analizy z błędem +3,01 dB (L-237), niewyjaśnione obniżenie ≈ 13,4 dB (L-232). Polecenie Task 030 wymaga najpierw L-238, pomiaru `IAudioClock`, korekcji dryfu sprawdzonej na kontrolowanych zegarach i odporności na awarie.

## Decyzje

1. **(D-206) Pierwsza nieudana kontrola tożsamości jest trwała.** Źródło skażone pierwszą porażką nie zwalnia już żadnego pakietu; pakiety niepokryte wcześniejszą udaną kontrolą są odrzucane i liczone; każde zakończenie skażonego źródła jest `Lost(pierwsza przyczyna)`.
2. **(D-207) Kontrakt aktywacji asynchronicznej.** Oczekiwanie ograniczone (5 s) i przerywane zatrzymaniem; po przekroczeniu albo anulowaniu obiekty aktywacji są porzucane, spóźnione zakończenie jest wyłącznie zliczane, powstały klient nigdy nie jest inicjalizowany, wątek nie wywołuje `CoUninitialize`, pracownik kończy się (izolacja procesowa). **Granice (D-217):** co najwyżej jeden porzucony zestaw na proces pracownika (jedna aktywacja na źródło, niepowodzenie odmawia całego nagrania); proces długo żyjący z ponawianiem aktywacji wymagałby nowego projektu; rzeczywista zawieszona aktywacja — NOT RUN (nie daje się wywołać w autoryzowanym zakresie).
3. **(D-208) Pamięć drzewa źródła.** Członkowie drzewa widziani przez wcześniejsze kontrole są pamiętani (ograniczenie 4096) i pozostają rodzicami — osierocony potomek nadal jest członkiem (fail-closed). Nie rozwiązuje L-234 dla dowolnych aplikacji.
4. **(D-209) `IAudioClock` na kliencie process loopback — wynik negatywny jest wynikiem.** `GetService(IAudioClock)` zwraca `E_NOINTERFACE`; zegar przechwytywania pozostaje nieobserwowalny; nie używa się innego loopbacku jako obejścia. Zegar renderowania generatora (własny strumień) jest raportowany jako obserwacja strony renderowania; w `aud-g4` jego nachylenie względem QPC maleje z długością okna do −0,49 ppm w 300 s (stan przejściowy po starcie, nie dryf).
5. **(D-210) Ograniczona korekcja tempa w `recording-core`.** Wykładniczo ważone dopasowanie (τ 20 s) + człon proporcjonalny błędu umieszczenia; włączenie przy wiarygodnym dopasowaniu i |dryf| ≥ 20 ppm, wyłączenie po 10 s < 10 ppm, zakres ±1000 ppm (poza nim — tylko umieszczanie, liczone); resampler strumieniowy Catmull-Rom w bezpiecznym Rust, bez nowej zależności; poza korekcją przejście bit-w-bit; pierwszy pakiet po wyłączeniu jest pakietem przejściowym, który ląduje dokładnie na siatce wejścia (bez pominiętej ramki i skoku fazy); pojedynczy odstający znacznik nie kasuje dopasowania (reset po 3 kolejnych lub fladze nieciągłości); każda dodana/usunięta ramka liczona w tożsamości rozliczenia. Korekcja dotyczy tempa, nie stałego przesunięcia startu. Domyślnie włączona (`SyntheticConfig::audio_drift_correction`); dla dzisiejszych źródeł process loopback (0 ppm z tej samej podstawy czasu) nie włącza się.
6. **(D-211) Symulowane źródła niezależne i błędy.** `recording_core::audio_sim` (FIXTURE testowe): deterministyczny zegar własny, jitter, przesunięcie startu, nieciągłości, błędy znaczników, utraty, przestoje, przeciążenie; używane w testach jednostkowych (osie wirtualne do 3600 s) i przez pracownika (`--sim-source`) do weryfikacji w zdekodowanym pliku. Nigdy nie są przedstawiane jako dowód zegara rzeczywistego urządzenia.
7. **(D-212) Analiza na kanał (L-237).** Narzędzie dekoduje i mierzy oba kanały osobno; sygnał w przeciwfazie albo w jednym kanale nie może się ukryć; poziom bezwzględny bez błędu +3,01 dB.

## Odrzucone alternatywy

- **Korekcja wyłącznie przez umieszczanie** — przy 250 ppm skok przebiegu co ≈ 8 s (test `placement_alone_corrects_250_ppm_only_by_counted_jumps_of_the_waveform`).
- **Zewnętrzna biblioteka resamplera** — nowa zależność (licencja, przegląd, koszt) bez potrzeby przy |ratio − 1| ≤ 1e-3; jakość interpolacji Catmull-Rom wystarcza (≈ 81 dB SNR przy 1,5 kHz; test pliku i testy jednostkowe ≥ 60 dB łącznie z kwantyzacją 16 bit).
- **Sam człon proporcjonalny** — jitter znaczników moduluje tempo; **dopasowanie skumulowane (`DriftFit`)** — nie nadąża za dryfem zmiennym (pozostaje metryką raportu).
- **Loopback urządzenia albo mikrofon jako niezależny zegar** — nieautoryzowane.

## Konsekwencje

- Wynik `aud-g4`: korekcja ±50…±250 ppm w zdekodowanym pliku — znaczniki ścieżki symulowanej ≤ 0,47 ms od sekundy QPC, 0 zdarzeń umieszczenia, rozliczenie ramek zgodne z zegarem w ±5 ramkach (280 s: 3357 z 3360); koszt 0,25 % rdzenia na ścieżkę. Kontrola bez korekcji: FAIL kryterium przesłuchu przez rozprysk twardych cięć (L-240) — dowód, że mechanizm Task 029 nie wystarcza.
- Zdarzenia umieszczenia (twarde cięcie/wstawienie ciszy) pozostają awaryjną ścieżką także z korekcją; łagodzenie (np. krótkie przenikanie) — przyszła praca (L-240).
- Rzeczywista korekcja fizycznego zegara urządzenia przechwytywania nie jest wykazana (brak obserwowalnego zegara, brak autoryzacji mikrofonu); dowód dotyczy zegarów symulowanych.
- Tożsamość: pamięć drzewa z czasem utworzenia; oba ograniczenia (4096) odmawiają źródła zamiast obcinać.
- `unsafe`: nowe wywołania tylko w `audio-capture-win/src/loopback.rs` (`GetService(IAudioClock)`, `GetFrequency`, `GetPosition`, `IAudioClock2::GetDevicePosition`) i `audio-win/src/lib.rs` (odczyt `ISimpleAudioVolume`/`IAudioStreamVolume` własnego strumienia) — `docs/UNSAFE_INVENTORY.md`.
