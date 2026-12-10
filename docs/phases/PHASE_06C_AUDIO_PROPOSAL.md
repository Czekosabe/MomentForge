# Phase 06-C — propozycja: pierwsze przechwytywanie dźwięku kontrolowanych procesów testowych (Task 029)

Status: **PROPOZYCJA (2026-12-10) — niezatwierdzona, implementacja nie rozpoczęta.** Przygotowana na polecenie koordynatora „Task 028 — Coordinator Decision & Final Publication” §7 (D-189). Wszystkie progi i budżety poniżej to `PROPOZYCJA` do decyzji koordynatora; fakty techniczne o API Windows oznaczono zgodnie z AGENTS §3 — **żadne nie jest jeszcze potwierdzone PoC na tym komputerze**.

## 1. Cel i granice

Cel pierwszego zadania audio: **niezależne, wielościeżkowe przechwytywanie dźwięku konkretnego procesu lub drzewa procesów, bez SteelSeries Sonar i bez wirtualnych urządzeń audio**, z zapisem przez istniejący Recording Core i ze wspólną podstawą czasu z obrazem — sprawdzone **wyłącznie na własnych procesach testowych generujących kontrolowane sygnały**.

W zakresie: process loopback WASAPI dla procesu/drzewa własnego generatora; kilka niezależnych źródeł jednocześnie (każde = osobna ścieżka); wspólna oś czasu QPC z obrazem; pomiar i korekcja dryfu, resampling; ograniczone bufory z liczonym gubieniem; jawna utrata źródła; obiektywna weryfikacja z pliku.

Poza zakresem (każde wymaga osobnego polecenia): dźwięk rzeczywistych aplikacji (gry, komunikatory, przeglądarka, odtwarzacze), **rzeczywisty mikrofon**, loopback całego urządzenia lub dźwięku systemowego (także jako „fallback”), tryb EXCLUDE process loopback (przechwytuje wszystko poza celem), zmiana ustawień Windows (urządzenie domyślne, głośność, format), UI, integracja z Game Discovery (D-149 nadal warunkiem), Instant Replay, kodowanie audio na żywo.

Przyszłe rozdzielenie gry, komunikatorów i mikrofonu wynika z architektury (źródło = cel procesu/drzewa albo urządzenie wejściowe, każde na osobnej ścieżce, REQ-AUD-01/02); w Task 029 sprawdza się wyłącznie mechanizm na procesach testowych. Zgodnie z NO-AUD-01 nie obiecuje się rozdzielenia dźwięków, które aplikacja miksuje sama.

## 2. Punkt wyjścia (co istnieje)

- `recording-core` (ADR 0058): dowolna liczba surowych ścieżek PCM zapisywanych obok fragmentowanego MP4 i dołączanych przy finalizacji; odzyskiwanie po awarii zachowuje ścieżki. Obecne audio jest syntetyczne i generowane na osi czasu wideo — **dryf zegara urządzenia nie jest modelowany (L-193)**.
- `capture-win` (ADR 0059/0060): izolowany proces roboczy w Job Object, granica `FrameFeed`, stemple QPC obrazów (`at`), zegar slotów, pełne rozliczenie dostaw — wzorzec dla `AudioFeed`.
- `audio-win`: wyłącznie wyjście WASAPI (shared mode, 48 kHz, 2 kanały, float, `AUTOCONVERTPCM`), COM na jednym wątku z limitem czasu wywołań — **świadomie bez loopbacku i mikrofonu**; nadaje się na bazę generatora testowego.
- `docs/RESEARCH.md`: process loopback (`ActivateAudioInterfaceAsync`, `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS` z trybem `INCLUDE_TARGET_PROCESS_TREE`) — `[WIEDZA-WŁASNA]`/`[WYMAGA-POC]`; niespójność minimalnej wersji systemu w dokumentacji (20348 vs 20438). **PoC P01-B (process loopback) i P01-C (synchronizacja, skalowanie) nigdy nie zostały wykonane; dokumentacja pierwotna P01-B/P01-C ma status NOT READ.**

## 3. Krok 0 — dokumentacja pierwotna (D-013)

Przed kodem: odczyt w całości i wpis do rejestru `RESEARCH.md`: `ActivateAudioInterfaceAsync`, `AUDIOCLIENT_ACTIVATION_PARAMS`, `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`, próbka Microsoft `ApplicationLoopbackAudio`, `IAudioClient::Initialize` (flagi loopback, `AUTOCONVERTPCM`), `IAudioCaptureClient::GetBuffer` (pozycja urządzenia, pozycja QPC, flagi `DATA_DISCONTINUITY`/`SILENT`/`TIMESTAMP_ERROR`), `IAudioClock`, `IMMNotificationClient`, `IAudioSessionEvents`. Do rozstrzygnięcia z dokumentacji, potem PoC: jaki format zwraca process loopback (czy klient wybiera format), czy przechwytywanie zależy od głośności/wyciszenia punktu końcowego, zachowanie przy zmianie urządzenia domyślnego i przy końcu procesu docelowego.

## 4. Architektura (propozycja)

1. **Nowy crate `audio-capture-win`** z całym `unsafe`/COM przechwytywania audio (SAFETY przy każdym bloku, `UNSAFE_INVENTORY`, nowy ADR 0061); `recording-core` pozostaje `forbid(unsafe_code)`. COM na dedykowanym wątku z limitem czasu wywołań (wzorzec `audio-win`).
2. **Granica `AudioFeed` w `recording-core`** (analogiczna do `FrameFeed`): pakiety `{ track, samples (f32), frames, device_position, qpc_position, flags }` oraz zdarzenia `Lost`/`Returned`/`End`; jeden cel = jedna ścieżka.
3. **Tożsamość źródła:** PID + czas utworzenia procesu + skrót pliku wykonywalnego własnego generatora; tryb `INCLUDE_TARGET_PROCESS_TREE`. Niezgodność tożsamości = odmowa. **Brak jakiegokolwiek powrotu do loopbacku urządzenia, dźwięku systemowego czy innego procesu** (nieudana aktywacja = jawny błąd lub `Lost`, w pliku liczona cisza). Ponowne powiązanie po restarcie celu tylko po nowym dowodzie tożsamości (REQ-AUD-04 w pełni — później).
4. **Wspólna podstawa czasu:** pozycja QPC z `GetBuffer` mapowana na tę samą oś `Instant`/QPC co `t0` zegara slotów obrazu; dla każdej ścieżki zależność „pozycja próbki → czas osi” estymowana w oknie przesuwnym (regresja liniowa), z której wynika dryf (ppm) zegara urządzenia względem QPC.
5. **Resampling i dryf:** wyjście ścieżki w stałym formacie (48 kHz, float lub s16 — do ADR); korekcja dryfu przez resampler o regulowanym współczynniku w ograniczonym zakresie (np. ±1000 ppm), skok poza zakres = jawne wstawienie ciszy lub usunięcie próbek, liczone. Wybór resamplera (własny vs zależność, np. `rubato` — licencja przez `cargo deny`, wersja niezweryfikowana) po pomiarze jakości i kosztu.
6. **Luki i zdarzenia:** `SILENT` i brakujące pakiety → cisza o długości wynikającej z osi czasu (nie z liczby pakietów); `DATA_DISCONTINUITY`, `TIMESTAMP_ERROR` — liczone i raportowane; tożsamość rozliczenia próbek w raporcie (dostarczone = zapisane + usunięte przy przepełnieniu + odrzucone przy rozruchu; cisza wstawiona osobno).
7. **Ograniczone bufory:** pierścień na ścieżkę o jawnej pojemności (propozycja 2 s), polityka przepełnienia „usuń najstarsze + licz”; brak nieograniczonych kolejek; koszt pamięci rośnie liniowo z liczbą ścieżek i jest raportowany (REQ-AUD-03: brak sztucznego limitu, limit z pomiaru).
8. **Zmiany urządzeń:** obsługa zdarzeń urządzenia/sesji bez restartu nagrania (REQ-AUD-05) — w Task 029 tylko w zakresie, który nie wymaga zmiany ustawień Windows (§6).

## 5. Sygnały testowe i obiektywna weryfikacja

Własny generator `mf-audiogen` (wyjście przez `audio-win`): każdy proces ma **unikalną częstotliwość nośną** i **kod czasu** (znacznik co 1 s w znanej pozycji próbki + licznik zakodowany w sygnale) oraz własny dziennik QPC wysłanych znaczników. Wariant A/V: okno testowe `mf-capwin` i generator w jednym procesie — błysk obrazu i kliknięcie w tym samym znaczniku QPC („klaps”). Weryfikacja wyłącznie z **zdekodowanego pliku** (jak D-161): ciągłość znaczników (brakujące/zdublowane), przesłuch (energia częstotliwości innych generatorów na ścieżce), przesunięcie A/V (błysk ↔ kliknięcie), dryf (pozycje znaczników względem osi w czasie), drzewo procesów (dziecko generatora z własnym tonem musi być na ścieżce rodzica), wykluczenie (własny proces nie-docelowy z innym tonem musi być nieobecny).

## 6. Scenariusze

S1 jedno źródło 30 s / 300 s; S2 2, 4 i 8 generatorów jednocześnie (osobne ścieżki; CPU/RAM vs N); S3 drzewo procesów; S4 wykluczenie procesu nie-docelowego; S5 cisza i wznowienie strumienia generatora; S6 koniec procesu docelowego w trakcie (jawne `Lost`, cisza liczona, brak innego źródła); S7 restart generatora (nowy PID → bez automatycznego powiązania); S8 A/V „klaps” 300 s i dłuższy przebieg dryfu (np. 30 min, PROPOZYCJA); S9 przepełnienie bufora (wymuszony postój zapisu, `mf-slowpipe`-podobnie); S10 zmiana punktu końcowego **przez sam generator** (tylko gdy w systemie są ≥ 2 urządzenia wyjściowe; inaczej `NOT RUN`). Zmiana urządzenia domyślnego Windows, odłączenie urządzenia i mikrofon — `NOT RUN` w Task 029 (wymagają zmiany ustawień lub zgody właściciela).

## 7. Kryteria akceptacji (PROPOZYCJA; rejestrowane w nagłówku skryptu przed oficjalnym przebiegiem, AGENTS §4e.1)

- znaczniki: 0 brakujących/zdublowanych poza policzonymi lukami; tożsamość rozliczenia próbek spełniona;
- przesłuch między ścieżkami procesów ≤ −60 dB względem sygnału własnego;
- A/V: |mediana przesunięcia| ≤ 20 ms, p99 ≤ 40 ms w 300 s; dryf po korekcji bez trendu narastającego, ≤ ±5 ms w 300 s (cel długoterminowy z P01-C: ≤ ±40 ms po 1 h);
- brak powrotu do innego źródła w S6/S7 (kontrola negatywna: mutacja z fallbackiem musi zostać wykryta);
- pamięć: brak trendu wzrostu w 300 s; bufory w limicie; CPU i pamięć raportowane dla N = 1, 2, 4, 8 (bez progu — pomiar, nie limit);
- brak pozostałych procesów, kontrola negatywna dla każdego kryterium.

## 8. Bezpieczeństwo i prywatność

Process loopback jest wiązany z PID celu: przechwytywany jest wyłącznie dźwięk drzewa procesów własnego generatora o zweryfikowanej tożsamości. Kod nie aktywuje loopbacku urządzenia, trybu EXCLUDE ani punktu końcowego wejścia (kontrola statyczna + test). Nagrania tylko lokalnie w `perf-results/…`, bez wysyłania. **Uwaga praktyczna:** generator gra przez rzeczywisty punkt końcowy, więc tony testowe mogą być słyszalne na komputerze właściciela — propozycja: niski poziom (−30 dBFS), krótkie przebiegi; czy przechwytywanie zależy od głośności/wyciszenia punktu końcowego — `[WYMAGA-POC]` (głośności systemowej nie zmienia się).

## 9. Proponowany budżet (do zatwierdzenia; nie przyznawany samodzielnie)

Łącznie ≤ 9000 s aktywnych operacji kosztownych w dwóch pulach: rozwój, PoC, kompilacje i przegląd 4000 s; pomiary oficjalne, bramki (Strict, `test-gates`), dowody i publikacja 5000 s (z rezerwą na jedno powtórzenie Strict). Odczyt dokumentacji pierwotnej poza rejestrem kosztownych operacji.

## 10. Proponowana autoryzacja (tekst do zatwierdzenia przez koordynatora)

> Autoryzuję, w zakresie Task 029 (Phase 06-C), przechwytywanie dźwięku **wyłącznie** przez WASAPI process loopback w trybie `INCLUDE_TARGET_PROCESS_TREE` z **własnych procesów testowych MomentForge** (`mf-audiogen` i jego procesy potomne, ewentualnie `mf-capwin` z generatorem), zweryfikowanych PID, czasem utworzenia procesu i skrótem pliku wykonywalnego, generujących kontrolowane sygnały syntetyczne, do plików lokalnych w katalogu zadania (`perf-results/…`). Generatory mogą odtwarzać sygnały przez istniejący punkt końcowy wyjścia bez zmiany ustawień Windows, urządzenia domyślnego i głośności. **Nie** autoryzuję: przechwytywania dźwięku jakichkolwiek innych aplikacji (gier, komunikatorów, przeglądarek, odtwarzaczy), rzeczywistego mikrofonu ani innych urządzeń wejściowych, loopbacku całego urządzenia lub dźwięku systemowego (także jako powrotu awaryjnego), trybu EXCLUDE, instalacji wirtualnych urządzeń audio lub sterowników, zależności od SteelSeries Sonar, zmiany ustawień Windows, wysyłania nagrań poza komputer, integracji z Game Discovery ani nagrywania gier.

## 11. Pytania do koordynatora

1. Nowy crate `audio-capture-win` (propozycja) czy moduł w `capture-win`?
2. Format ścieżek: float 32-bit (jakość, prostota) czy s16 (rozmiar) w surowym PCM?
3. Czy dopuszczalne są słyszalne tony testowe o niskim poziomie podczas pracy na komputerze właściciela (§8)?
4. Czy długi przebieg dryfu (30 min) wchodzi do Task 029, czy do osobnego zadania?
5. Czy budżet §9 jest akceptowalny?
