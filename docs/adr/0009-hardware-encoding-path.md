# ADR 0009 — Ścieżka integracji kodowania sprzętowego w PoC P01-D: Media Foundation (asynchroniczne sprzętowe MFT) (D-034)

Status: **Accepted jako ścieżka badawcza PoC** (koordynator, Task 007, [D-036](../DECISIONS.md); wcześniej Proposed w Task 006). **To nie jest ostateczna architektura silnika kodowania produktu**; ostateczny wybór (Media Foundation vs natywne NVENC/AMF/QSV vs FFmpeg) należy do koordynatora po P01-F.
Data: 2026-12-01 · Decydent: agent (propozycja), zatwierdzenie: koordynator/właściciel · Podstawa: [raport P01-D](../phases/PHASE_01_P01_D_HARDWARE_ENCODING.md), [RESEARCH.md](../RESEARCH.md) (Task 006), [ADR 0008](0008-capture-process-isolation.md).

## Kontekst

P01-D wymaga co najmniej jednej **działającej sprzętowej ścieżki kodowania zintegrowanej z workerem capture** (WGC → Frame Scheduler → ograniczona pula tekstur D3D11 → konwersja BGRA→NV12 → enkoder sprzętowy → pakiety → ograniczony odbiornik), bez cichego fallbacku na CPU, bez pełnego odczytu klatki do pamięci CPU i bez twierdzeń o „zero-copy” bez dowodu. Maszyna testowa: NVIDIA RTX 3060 Laptop (główny enkoder) i zintegrowany AMD (alternatywa), Windows 11, sterowniki w wersjach zapisanych w manifeście.

Warunki początkowe: **żadne SDK nie jest zainstalowane**, a nagłówek `nvEncodeAPI.h` (NVENC) wymaga zaakceptowania licencji SDK; zgoda na instalację SDK/akceptację licencji w imieniu właściciela nie została udzielona (Task 006 §3).

## Decyzja

W PoC integrujemy kodowanie przez **Media Foundation** — asynchroniczny **sprzętowy** MFT wybrany przez `MFTEnum2` (`MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER`), z `IMFDXGIDeviceManager` utworzonym na **tym samym urządzeniu D3D11**, na którym działa capture (brak transportu między urządzeniami po stronie aplikacji):

1. Wejście: tekstury NV12 (`D3D11_TEXTURE2D`, `BIND_RENDER_TARGET`) opakowane przez `MFCreateDXGISurfaceBuffer` — bez kopii do CPU. Konwersja BGRA→NV12 wykonywana na GPU przez **D3D11 Video Processor** (BT.709, zakres nominalny 16–235, wejście RGB pełnozakresowe).
2. Sterowanie: tryb asynchroniczny (`MF_TRANSFORM_ASYNC_UNLOCK`; zdarzenia `NeedInput` / `HaveOutput` / `DrainComplete`), typ wyjściowy przed wejściowym, `ICodecAPI` dla rate control (`CODECAPI_AVEncCommonRateControlMode` CBR / PeakConstrainedVBR / Quality, `MeanBitRate`, `MaxBitRate`, `AVEncVideoEncodeQP`, GOP, tryb niskich opóźnień); po ustawieniu wartości są **odczytywane z powrotem** i raportowane jako rzeczywiście zastosowane.
3. Wybór enkodera: **MFT sprzętowy wyłącznie** i wyłącznie producenta karty, na której są tekstury (identyfikator dostawcy MFT: `VEN_10DE` NVIDIA, `VEN_1002` AMD) — atrybut LUID adaptera w `MFTEnum2` **nie filtruje** na tych sterownikach (zmierzone, D01/D02), więc filtrowanie robimy sami i kandydatów próbujemy po kolei. Brak sprzętowego MFT = jawny błąd `worker_init_error` („no software fallback”); **brak ścieżki programowej**.
4. Znaczniki czasu: PTS pakietu = PTS slotu schedulera (`floor(k·10⁷/fps)`, jednostki 100 ns) — ten sam, który zapisuje slot-log; wyjście `.h264`/`.h265` (Annex-B) + **plik boczny PTS** (prawda o osi czasu). Kontener MP4 powstaje wyłącznie jako techniczny remux ffmpeg `-c copy` do walidacji (ffmpeg to narzędzie deweloperskie poza produktem); nie twierdzimy strict CFR przy lukach — luki są zliczane i raportowane.
5. Kolejki i przeciążenie: pierścień 8 tekstur NV12; reguła „klatek w locie < RING−1” (poprawna **tylko bez B-klatek i lookahead**); przy przeciążeniu nowa klatka jest **odrzucana i liczona** (`overload_drops`, `refused`), nigdy nie rośnie kolejka; limit rozmiaru strumienia (`--enc-max-bytes`) zatrzymuje zapis; koniec sesji = drain enkodera przed zamknięciem.
6. Preferencja GPU procesu: zmierzono, że **o tym, który MFT da się aktywować, decyduje preferencja GPU procesu** (D02): w procesie na GPU zintegrowanym działa MFT AMD, a NVIDIA kończy się `E_UNEXPECTED (0x8000FFFF)`; z wyeksportowaną wskazówką `NvOptimusEnablement` działa NVIDIA, a AMD kończy się `E_OUTOFMEMORY (0x8007000E)`. Dlatego istnieją **dwa warianty binariów** (`mf-encode`/`mf-worker` — domyślna preferencja; `mf-encode-dgpu`/`mf-worker-dgpu` — z eksportem wskazówki). Wskazówka jest ustawieniem **kodu procesu**; nie zmienia żadnych ustawień Windows ani globalnej preferencji GPU.

## Opcje odrzucone / odłożone

| Opcja | Powód |
|---|---|
| Natywne NVENC (C API, `nvEncodeAPI.h`) | wymaga SDK i akceptacji licencji (brak zgody); sprawdzono tylko obecność biblioteki i wersję API (`NvEncodeAPIGetMaxSupportedVersion`, probe w D01). Pozostaje kandydatem na produkt (więcej kontroli: B-klatki, VUI, lookahead) — decyzja po P01-F |
| Natywne AMF | AMF jest MIT, ale nagłówki/środowisko wymagają instalacji; runtime w systemie (1.4.31) jest starszy niż wymagany przez AMF 1.5.3 — niedopasowanie wersji |
| FFmpeg (libavcodec/hevc_nvenc, h264_amf) jako biblioteka lub proces | zależność GPL/LGPL i proces zewnętrzny (wymaga ADR + licencji); używany **wyłącznie** jako narzędzie walidacji (ffprobe/ffmpeg: dekodowanie, PSNR/SSIM), nie w produkcie |
| Enkoder programowy (x264/MF software) | zabronione jako ścieżka cicha (zasada „bez cichego fallbacku”); nie mierzony |
| Kopia klatki do CPU i kodowanie na CPU | zabronione (brak pełnego read-back domyślnie) |

## Konsekwencje i znane ograniczenia (zmierzone lub niezweryfikowane)

- MFT NVIDIA **nie udostępnia** `AVEncMPVDefaultBPictureCount` przez ICodecAPI (`Not implemented`) → B-klatki wyłączone, porównanie z B-klatkami nie wykonywane; MFT AMD przyjmuje 0.
- MFT NVIDIA w trybie CBR przekraczał docelowy bitrate w testach wstępnych (21,1–22,3 Mb/s przy celu 20 Mb/s, krótkie przebiegi diagnostyczne, nie wyniki oficjalne); wartości oficjalne z D07–D09 trafią do raportu — raportowane, nie ukrywane.
- Strumień NVIDIA nie niesie informacji VUI o kolorze (do ustalenia w D10); kolor weryfikowany pomiarem względem konwertera, nie założeniem.
- Resize źródła w trakcie sesji nie jest obsługiwany w etapie kodowania (klatki o innym rozmiarze są odrzucane i liczone `size_mismatch_drops`) — świadome ograniczenie PoC.
- Liczba kopii GPU na klatkę: kopia schedulera (tekstura WGC → tekstura puli) + 1 konwersja BGRA→NV12; wewnętrzne kopie sterownika/MFT **nie są obserwowalne (NIEZWERYFIKOWANE)** — nie twierdzimy „zero-copy”.
- Czas GPU konwersji (znaczniki czasu) nie jest mierzony: zapytania timestamp wokół `VideoProcessorBlt` zwracały 0 (praca silnika wideo nie jest objęta licznikiem 3D); koszt GPU raportowany z liczników silników per proces.
- Wyniki dotyczą jednej maszyny (hybrydowy laptop) i syntetycznych scen; nie dotyczą gier, pełnego ekranu wyłącznego, HDR ani anty-cheatu.

## Weryfikacja / warunki ponownej oceny

Scenariusze D01–D15 ([raport](../phases/PHASE_01_P01_D_HARDWARE_ENCODING.md)) z kryteriami zarejestrowanymi przed pomiarami (`scripts/run-p01d.ps1`), V4 potwierdzane licznikami silników GPU **per PID i LUID**. Ponowna ocena: po P01-F (porównanie z natywnym NVENC/AMF i FFmpeg w wymaganym zakresie), po aktualizacji sterowników, po dodaniu audio/muxera, przy B-klatkach lub wymaganiu metadanych koloru.

## Aktualizacja Task 007 (2026-12-01)

Status zmieniony na **Accepted jako ścieżka badawcza** (koordynator, [D-036](../DECISIONS.md)). Nowe ustalenia pomiarowe wpływające na tę ścieżkę ([raport P01-D §15](../phases/PHASE_01_P01_D_HARDWARE_ENCODING.md#15-task-007--ograniczone-domknięcie-p01-d-2026-12-01)): (1) **tryb niskich opóźnień MFT AMD blokuje `ProcessOutput` na ok. okres klatki** i w pętli jednowątkowej powoduje pominięte sloty; domyślnie wyłączony dla AMD, włączony dla pozostałych (`mfenc::default_low_latency`), z nadpisaniem z linii poleceń; (2) twardy limit zapisu to `SizeGate` (cały pakiet albo nic, bramka zamyka się na stałe); (3) przy wyłączonym trybie niskich opóźnień na AMD głębokość kolejki enkodera rośnie do 4–7 klatek przy pierścieniu 8 — **reguła „w locie < RING−1” jest tu granicą, nie rezerwą**; produkcyjny projekt powinien oddzielić obsługę wyjścia enkodera od wątku przechwytywania zamiast polegać na trybie; (4) kontener techniczny w stałych 60 fps skraca film przy lukach — czasy są w pliku bocznym.
