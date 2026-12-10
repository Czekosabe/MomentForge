# Propozycja Task 030 — Phase 06-D: zegary urządzeń audio, obserwowalny dryf i zmiany urządzeń (PROPOZYCJA, nierozpoczęta)

Status: **PROPOZYCJA** agenta wykonawczego (2026-12-10, Task 029 — Final Acceptance, polecenie §9). Nie jest autoryzacją ani planem zatwierdzonym. Task 030 rozpoczyna się wyłącznie na osobne polecenie koordynatora zatwierdzone przez właściciela; przechwytywanie mikrofonu wymaga osobnej, jawnej autoryzacji (§5).

## 1. Punkt wyjścia (Task 029)

Fundament wielościeżkowy działa dla **process loopback** własnych procesów testowych (ADR 0061, przyjęty w ograniczonym zakresie, D-203). Najważniejsze luki: fizyczny dryf zegara urządzenia jest **nieobserwowalny** przez process loopback (znaczniki wyprowadzane z pozycji strumienia, L-230); korekcja dryfu = tylko liczone wstawienia/odrzucenia (> 2 ms), bez resamplera (D-205); brak źródła z niezależnym zegarem sprzętowym; brak obsługi zmiany urządzenia; bezpieczeństwo źródła oparte na pochodzeniu własnych procesów (L-234, L-238); skala zbadana dla 2 źródeł (L-236).

## 2. Rekomendacja: jeden spójny etap — „obserwowalny zegar i odporność urządzenia”

Rekomendowany zakres Task 030 (w tej kolejności, bez rozszerzania na pozostałe tematy):

1. **Pomiar obserwowalności zegara (bez nowych uprawnień):** czy `IAudioClock::GetPosition` / `IAudioClock2::GetDevicePosition` na kliencie process loopback daje pozycję niezależną od znaczników `GetBuffer` (P01-C: zachowanie dla loopbacku nieudokumentowane); jeśli tak — `DriftFit` na tej parze; jeśli nie — jawne „nieobserwowalne” jako wynik.
2. **Rzeczywista korekcja dryfu na kontrolowanym źródle z niezależnym zegarem — dopiero po autoryzacji mikrofonu (§5):** wejście (mikrofon) ma zegar sprzętowy urządzenia przechwytywania niezależny od zegara renderowania; to jedyne autoryzowalne źródło, na którym dryf jest fizycznie mierzalny. Implementacja: estymator dryfu z pary pozycja/QPC, korekcja przez resampler o ograniczonym koszcie (wybór biblioteki po odczycie dokumentacji pierwotnej, D-013, P01-C „resampler”) albo przez liczone wstawienia/odrzucenia — decyzja z pomiaru, nie z założenia.
3. **Obsługa zmiany urządzenia (kontrolowana symulacja awarii):** `AUDCLNT_E_DEVICE_INVALIDATED`, zmiana formatu, utrata urządzenia → jawna utrata źródła ścieżki, liczona cisza, bez cichego przełączenia na inne urządzenie; symulacja wyłącznie programowa (dubler `AudioFeed` i wstrzykiwanie błędów w warstwie WASAPI), **bez** zmiany urządzenia domyślnego, routingu i bez odłączania sprzętu właściciela.
4. **Poprawki L-238 i narzędzia L-237** (przy pierwszej zmianie kodu audio; nowa generacja pomiarowa).

Poza Task 030 (osobne etapy): skalowanie do 4/8 źródeł (Task 029 S2 — pomiar bez progu), docelowa polityka bezpieczeństwa źródeł dowolnych aplikacji (L-234: model zgody użytkownika, polityka drzewa, ochrona przed podstawieniem rodzica — przed jakimkolwiek przechwytywaniem cudzych aplikacji), UI wyboru źródła, Instant Replay, integracja z Game Discovery (warunek D-149: rzeczywisty test gry).

## 3. Kryteria (szkic; rejestrowane w nagłówku skryptu przed przebiegami oficjalnymi)

- dryf obserwowalny: raportowany w ppm z rozrzutem; po korekcji przesunięcie A/V bez trendu, ≤ ±5 ms w przebiegu (cel długoterminowy P01-C: ≤ ±40 ms po 1 h — wymaga autoryzacji przebiegu > 300 s);
- utrata/zmiana urządzenia: jawny `Lost` z powodem, rozliczenie próbek spełnione, brak zawieszenia, brak przełączenia źródła (kontrola negatywna z mutacją „fallback”);
- kontrole negatywne (mutacje) także dla przesłuchu, synchronizacji i ciągłości (luka L-235);
- zasoby: ograniczone kolejki, brak wzrostu pamięci, brak pozostawionych procesów i wątków.

## 4. Budżet (propozycja, do zatwierdzenia)

≤ 7000 s aktywnych operacji: rozwój, kompilacje, przegląd ≤ 3500 s; pomiary oficjalne, bramki i publikacja ≥ 3500 s. Bez samodzielnego przyznawania budżetu.

## 5. Precyzyjny zakres przyszłej autoryzacji mikrofonu (do decyzji właściciela; NIE jest udzielona)

Jeżeli właściciel zdecyduje się ją udzielić, proponowany zakres:

- **urządzenie:** wyłącznie jawnie wskazane przez właściciela urządzenie wejściowe (identyfikator punktu końcowego zapisany w poleceniu); bez wyboru „domyślnego” w ciemno, bez zmiany urządzenia domyślnego, głośności, wzmocnienia, efektów, trybu wyłącznego innych aplikacji i routingu;
- **czas:** przebiegi ≤ 300 s każdy (albo jawnie wskazany dłuższy przebieg dryfu), łącznie ≤ N przebiegów wskazane w poleceniu;
- **treść:** nagranie zawiera dźwięk otoczenia właściciela — dlatego: zapis wyłącznie lokalnie w katalogu testowym ignorowanym przez Git, **automatyczne usunięcie surowego dźwięku mikrofonu po analizie** (pozostają tylko liczby: poziomy, znaczniki, dryf), zakaz odsłuchu, transkrypcji i wysyłania poza komputer; sygnał testowy = własny generator odtwarzany cicho przez głośniki (znaczniki), opcjonalnie cisza;
- **zakazy:** brak przechwytywania innych wejść, loopbacku urządzenia, dźwięku systemu, gier i aplikacji; brak trybu wyłącznego; brak instalowania sterowników i urządzeń wirtualnych;
- **informacja dla właściciela:** wskaźnik prywatności Windows (ikona mikrofonu) będzie widoczny w czasie przebiegów; właściciel nie uczestniczy w testach, ale wie, kiedy mogą się odbywać (okno czasowe w poleceniu).

Bez tej autoryzacji Task 030 ogranicza się do punktów 1, 3 i 4 z §2 (pkt 2 — NOT RUN / BLOCKED z powodem).
