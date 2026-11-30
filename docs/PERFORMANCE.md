# PERFORMANCE — budżety zasobów, metodologia, wyniki pomiarów

Źródło prawdy dla wydajności. **W Phase 00 nie wykonano żadnych pomiarów wydajności aplikacji** (aplikacja nie istnieje). Wszystkie liczby w §3 to **PROPOZYCJE wymagające potwierdzenia rzeczywistymi benchmarkami na laptopie** ([ENVIRONMENT.md](ENVIRONMENT.md)). Wyniki wpisywać wyłącznie z rzeczywistych uruchomień (§7).

## 1. Zasady

1. Pomiar = polecenie + wersja kodu + sprzęt/stan środowiska + data + surowe dane (poza repo: `/perf-results/` jest w `.gitignore`; w repo tylko zagregowane wyniki).
2. Powtarzalność: ≥ 5 przebiegów dla pomiarów krótkich; mediana + rozrzut (p95/min/max); brak „najlepszego z przebiegów”.
3. Stan środowiska zapisywany z każdym pomiarem: plan zasilania, zasilacz AC/bateria, zamknięte GG/Sonar (lub nie — odnotować), temperatura/throttling jeśli dostępne, wersja sterowników.
4. Budżety są zatwierdzane dopiero po pomiarach (ADR), do tego czasu = `PROPOZYCJA`.
5. Regresje: próg wykrycia regresji definiowany per metryka po ustaleniu szumu pomiarowego.

## 2. Plan pomiarów wg kategorii

| Kategoria | Przedmiot pomiaru | Metryki / źródło danych (Windows) | Od fazy |
|---|---|---|---|
| Idle | CPU, RAM, GPU bez aktywnych operacji | CPU%, private bytes, working set, uchwyty, wątki (`typeperf`/własne próbkowanie), liczniki „GPU Engine” | 01 (PoC UI), 02 |
| Startup | czas od uruchomienia do gotowości UI | znaczniki `tracing` (proces start → pierwszy poprawny frame/interaktywność) | 01, 02 |
| Capture | FPS nagrania, utracone klatki, stabilność kodowania | licznik klatek wejściowych/wyjściowych, `dropped_frames`, jitter PTS | 01 |
| Gaming | wpływ nagrywania na FPS/frametime gry | **PresentMon** lub ETW (frametime p50/p95/p99, 1% low) bez/z nagrywaniem | 01 |
| Memory | private bytes, working set, trend | próbkowanie co N s; regresja liniowa trendu po rozgrzewce | 01 |
| GPU | obciążenie 3D, Video Encode, Video Decode | liczniki „GPU Engine” (`engtype_VideoEncode/VideoDecode/3D`) per PID, `nvidia-smi` | 01 |
| VRAM | zużycie i odzyskiwanie zasobów GPU | „GPU Process Memory” (dedicated/shared per PID), `nvidia-smi` | 01 |
| Audio | synchronizacja, dryf, opóźnienia, utracone dane | różnica PTS audio–wideo w czasie, licznik luk/glitchy, test impulsu (klaps) | 01 |
| Library | czas indeksowania, responsywność | czas na 1k/10k/100k plików, p95 czasu klatki UI w trakcie indeksowania | 02 |
| Playback | czas otwierania, płynność, przewijanie | czas do pierwszej klatki, dropped frames, p95 seek | 03 |
| Export | prędkość kodowania, rozmiar, poprawność | x realtime, odchylenie rozmiaru od celu, wynik walidacji `ffprobe` | 05 |
| Storage | zapis, odczyt, cache, retencja, rezerwa | MB/s, zajętość bufora replay, zachowanie przy małej ilości wolnego miejsca | 01, 07 |
| Recovery | zachowanie podczas awarii, odzyskiwanie | % odzyskanych danych po kill procesu, czas odzyskania | 01 (PoC), 04, 07 |

## 3. Wstępne budżety (PROPOZYCJE — bez potwierdzenia pomiarami)

| Metryka | Propozycja budżetu | Uzasadnienie / do potwierdzenia |
|---|---|---|
| UI idle (biblioteka otwarta, brak operacji) | CPU < 1% jednego rdzenia; RAM (private bytes) ≤ ~200 MiB | zależne od frameworka UI (P01-H) |
| Startup do interaktywnego UI | ≤ 2 s (zimny start), ≤ 1 s (ciepły) | zależne od UI i bazy |
| Silnik nagrywania, 1080p60 H.264 HW + 3 ścieżki audio | RAM ≤ ~250 MiB; CPU ≤ ~5% całkowitego; 0 trendu wzrostu pamięci; Video Encode na GPU | do potwierdzenia P01 |
| Wpływ na grę | spadek średniego FPS ≤ ~3–5% i p99 frametime bez istotnej degradacji | wymaga pomiaru na grach referencyjnych |
| Utrata klatek podczas nagrywania | < 0,1% klatek w 1 h (bez przeciążenia GPU gry) | do potwierdzenia |
| Dryf A/V | |PTS_audio − PTS_video| ≤ ±40 ms w całym nagraniu (nie narastający) po 2 h | typowy próg zauważalności; potwierdzić |
| Instant Replay (np. 2 min, 1080p60, ~15–20 Mb/s) | RAM ≤ budżet konfigurowalny (domyślnie np. 256 MiB) lub dysk; wzrost pamięci = 0 po rozgrzewce | wybór RAM/dysk — P01-E |
| Zapis klipu z replay (2 min) | < 2 s do rozpoczęcia, < 10 s do ukończenia (stream copy) | do potwierdzenia |
| Biblioteka 100 000 plików | indeksowanie bez zamrożenia UI (p95 klatki UI < 50 ms); RAM ≤ ~500 MiB; przewijanie listy ≥ 60 FPS | Phase 02 |
| Odtwarzacz | czas do pierwszej klatki < 500 ms (lokalny SSD, H.264 1080p); seek p95 < 300 ms | Phase 03 |
| Eksport z limitem rozmiaru | wynik ≤ limit w 100% oznaczonych sukcesem; ≤ 3 próby przekodowania | Phase 05 (parametr prób) |
| Cache miniaturek | domyślnie ≤ 1 GiB na dysku, konfigurowalny | Phase 02 |
| Uchwyty/wątki | brak trendu wzrostu po rozgrzewce | Phase 01+ |

## 4. Narzędzia pomiarowe

| Narzędzie | Do czego | Status lokalny |
|---|---|---|
| Liczniki wydajności Windows „GPU Engine”, „GPU Process Memory”, `Process` | GPU per silnik/PID, VRAM per proces, pamięć/uchwyty | **dostępne** (zweryfikowano istnienie zestawów liczników) |
| `typeperf`, `wpr` (+ WPA) | próbkowanie, ETW | `typeperf` ✔, `wpr` ✔ |
| `nvidia-smi` | VRAM/GPU NVIDIA (łącznie, per proces ograniczone) | ✔ |
| PresentMon | frametime gier | **[BRAK]** — zainstalować po zgodzie; zweryfikować licencję/źródło |
| `tracing` + własne metryki | wewnętrzne liczniki potoków | od Phase 01 |
| Debug Heap/UMDH/ETW heap, `dhat`/własny alokator licznikowy | profilowanie pamięci Rust i natywnej | do oceny w Phase 01/08 |
| Application Verifier / GPU-Z-podobne | dodatkowe | opcjonalnie, do oceny |

## 5. Metodologia wykrywania wycieków

Cel: odróżnić **rozgrzewanie cache** (ograniczony wzrost do plateau) od **nieograniczonego wzrostu** (wyciek lub brak limitu).

**Metryki per proces (próbkowane co 5–10 s, zapis CSV):** Private Bytes, Working Set, Page File Bytes, liczba uchwytów (Handle Count), liczba wątków, GDI/USER objects, dedicated/shared GPU memory per PID, licznik zasobów własnych (aktywne tekstury, dekodery, bufory, sesje WASAPI, zadania) — wszystkie metryki własne wystawiane przez `tracing`/licznik.

**Protokół:**
1. **Rozgrzewka:** pierwsze T_w (np. 10 min lub N operacji) odrzucone z analizy trendu; zapisujemy poziom po rozgrzewce.
2. **Okno analizy:** ≥ 60 min dla nagrywania/replay (docelowo 8 h w Phase 07/08), ≥ 1000 cykli dla operacji powtarzalnych (otwórz/zamknij).
3. **Trend:** regresja liniowa metryki względem czasu/cyklu w oknie analizy; raportujemy nachylenie ± przedział ufności oraz *odchylenie względem limitu* (każda struktura ma limit z [ARCHITECTURE.md §5](ARCHITECTURE.md#5-budżety-i-polityki-zasobów-zasada-brak-nieograniczonych-struktur)).
4. **Kryterium wycieku (proponowane):** nachylenie > 0 istotne statystycznie **i** wartość końcowa przekracza plateau o > X% (np. 10%) **lub** liczba uchwytów/zasobów własnych rośnie monotonicznie z liczbą cykli. Rozgrzewanie cache = wzrost zatrzymuje się na limicie struktury.
5. **Test kontrolny:** do harnessu wstrzykiwany *celowy wyciek* (np. `Box::leak` na cykl), który **musi** zostać wykryty — dowód, że metodologia działa (bez tego wynik „brak wycieku” nie jest wiarygodny).
6. **GPU/VRAM:** osobna seria (VRAM per PID + `nvidia-smi`); po zamknięciu źródła/pliku zużycie wraca do poziomu bazowego ± tolerancja w ciągu T_r.
7. **Natywne wycieki (FFmpeg/COM):** porównanie *Private Bytes* z licznikami własnymi — rozjazd sugeruje wyciek natywny; uzupełniająco Debug Heap/UMDH/ETW heap (Phase 08).
8. **Artefakty:** surowe CSV poza repo; w repo: wykres/tabela, parametry, werdykt.

## 6. Scenariusze

Docelowe scenariusze wydajnościowe i odpornościowe (implementacja stopniowa: od Phase 01 — te oznaczone PoC; pozostałe w miarę powstawania funkcji; pełne w Phase 08). Mapowanie do testów: [TESTING.md §5](TESTING.md#5-scenariusze-odpornościowe).

| # | Scenariusz | Faza |
|---|---|---|
| S-01 | Wielogodzinne nagrywanie (≥ 4 h; PoC 1 h) | 01 → 08 |
| S-02 | Długotrwały Instant Replay (≥ 8 h) | 07 → 08 |
| S-03 | Wielokrotne zapisywanie klipów (100× pod rząd) | 07 |
| S-04 | Wielokrotne otwieranie/zamykanie odtwarzacza (1000×) | 03 |
| S-05 | Szybkie przewijanie dużych nagrań (np. 2 h, 20+ GB) | 03 |
| S-06 | Nagrywanie i edycja klipów jednocześnie | 06 → 08 |
| S-07 | Nagrywanie podczas eksportu | 06 → 08 |
| S-08 | Nagrywanie z dynamiczną liczbą ścieżek audio (1…N) | 01 → 06 |
| S-09 | Odłączenie mikrofonu | 06 |
| S-10 | Restart Discorda/gry w trakcie nagrywania | 06 |
| S-11 | Zmiana urządzenia audio w trakcie | 06 |
| S-12 | Zapełnienie przestrzeni dyskowej (symulowane: mały wolumin/VHD) | 01 (PoC zapisu) → 07 |
| S-13 | Nieoczekiwane zakończenie procesu (kill) | 01 → 07 |
| S-14 | Uszkodzenie pliku (obcięty, zerowe bajty, losowe bajty) | 02/03 |
| S-15 | Utrata urządzenia GPU (TDR/wyłączenie sterownika — testy kontrolowane) | 08 |
| S-16 | Restart/uśpienie systemu w trakcie nagrywania | 08 |
| S-17 | Anulowanie i ponawianie eksportu | 05 |
| S-18 | Bardzo duże biblioteki (10k, 100k, 1M wpisów syntetycznych) | 02 → 08 |

## 7. Wyniki pomiarów

**Brak pomiarów.** Na dzień 2026-11-30 (Phase 00) nie wykonano żadnych benchmarków aplikacji. Jedyne wyniki techniczne uzyskane w Phase 00 to syntetyczne testy możliwości enkoderów/dekoderów FFmpeg (możliwość otwarcia, **nie** wydajność) w [ENVIRONMENT.md §3.1](ENVIRONMENT.md#31-wyniki-syntetycznych-testów-kodowaniadekodowania-ffmpeg-81-1080p60-testsrc2-2-s--null).

Szablon wpisu wyniku (do użycia od Phase 01):

```text
ID pomiaru | data | commit | scenariusz | stan środowiska | polecenie | n przebiegów | mediana [p95; min–max] | werdykt względem budżetu
```
