# RESEARCH — analiza technologiczna, źródła, daty

Źródło prawdy dla analiz technologii. **Data weryfikacji wszystkich wpisów: 2026-11-30** (Phase 00), chyba że podano inaczej. Decyzje: [DECISIONS.md](DECISIONS.md). Architektura: [ARCHITECTURE.md](ARCHITECTURE.md).

## Metodologia i ograniczenia (czytaj najpierw)

- Dostęp do internetu był dostępny. Narzędzie wyszukiwania zwracało **streszczenia i wyniki wtórne**; **pełne strony dokumentacji nie były w tej sesji czytane linia po linii** (poza metadanymi i plikami repozytorium Rust Anything, które odczytano bezpośrednio przez API GitHub). Fakty „ze źródła” oznaczają więc: *potwierdzone przez wynik wyszukiwania wskazujący na podany URL* — nie: *przeczytane w całości*. Każdy kluczowy fakt, od którego zależy decyzja, ma być potwierdzony w oficjalnej dokumentacji przy PoC (Phase 01).
- Wersje bibliotek/frameworków (egui, iced, Slint, rusqlite, cpal itd.) **nie zostały zweryfikowane** poza wskazanymi niżej. Nie zgadujemy ich numerów.
- Brak jakichkolwiek wyników pomiarów wydajności w tym dokumencie — to analiza, nie benchmark.

**Zasada D-013 (Task 002):** wynik wyszukiwania **nie jest równoważny** pełnemu odczytowi źródła. Wszystkie wpisy `[FAKT-ŹRÓDŁO]` z Phase 00 pochodzą z fragmentów wyników wyszukiwania (poza odczytem repozytorium Rust Anything) i mają status *wtórny, do potwierdzenia*. Przed każdym PoC należy przeczytać właściwą dokumentację pierwotną i odnotować to w [rejestrze](#rejestr-dokumentacji-pierwotnej-przed-poc); dopiero wtedy fakt może otrzymać etykietę `[PRZECZYTANE-PIERWOTNE]`. Niedostępność źródła oznaczamy jawnie.

Etykiety (patrz też [AGENTS.md](../AGENTS.md) §3):
`[PRZECZYTANE-PIERWOTNE]` strona źródła pierwotnego odczytana w całości w danej sesji (data przy wpisie) · `[FAKT-LOKALNY]` zweryfikowane poleceniem na laptopie · `[FAKT-ŹRÓDŁO]` wg wskazanego URL (fragment wyniku wyszukiwania / odczyt repo — **wtórne**) · `[WIEDZA-WŁASNA]` ogólna wiedza inżynierska bez weryfikacji w tej sesji — traktować jako hipotezę · `[HIPOTEZA]` · `[WYMAGA-POC]` · `[REKOMENDACJA]` · `[DECYZJA]` (tylko jeśli zatwierdzona — w Phase 00 **brak decyzji technologicznych**).

## Streszczenie rekomendacji (wszystko `[REKOMENDACJA]`, nic nie jest zatwierdzone)

| Obszar | Kierunek preferowany | Alternatywa | Rozstrzygnięcie |
|---|---|---|---|
| Struktura | Cargo workspace, jeden proces UI + **proces pomocniczy dla ryzykownych komponentów** (decode/probe/thumbnail, potem capture/encode) | monolit jednoprocesowy | PoC: koszt IPC vs zysk izolacji (P01-F) |
| Obraz | **Windows Graphics Capture (WGC)** jako główny; **DXGI Desktop Duplication** jako fallback/monitor | hook (jak OBS Game Capture) — **odrzucone** (ryzyko anti-cheat) | PoC P01-A |
| Audio | **WASAPI**: process loopback (procesy/drzewa), loopback urządzeń, mikrofon; własny mixer/resampler/zegar | Media Foundation audio capture | PoC P01-B/C |
| Enkodowanie | enkodery sprzętowe NVENC/AMF/(QSV)/MF przez **FFmpeg zbudowany jako LGPL** (shared) **lub** bezpośrednio SDK | libx264/x265 (GPL) tylko jako opcja po decyzji licencyjnej | PoC P01-D + ADR licencyjny |
| Kontener | **MKV** (odporność na awarię) do nagrywania/replay; **MP4 (+faststart)** do eksportu; fMP4 do oceny | wyłącznie MP4 | PoC P01-D/E |
| Odtwarzanie | własny pipeline na bibliotekach FFmpeg (decode HW → tekstura GPU) + własny mixer audio | libmpv (render API), Media Foundation | PoC P01-G |
| UI | **egui (eframe/wgpu)** jako kandydat nr 1 do PoC; Slint i iced — kandydaci porównawcze; Tauri/WebView2 — mało prawdopodobny | — | PoC P01-H |
| Baza | SQLite (WAL) | — | Phase 02 |
| Diagnostyka | `tracing`; liczniki Windows „GPU Engine/GPU Process Memory”, `wpr`/WPA, PresentMon (frametime) | — | P01 |
| Rust Anything | **Nie wykorzystywać** (ponowna ocena tylko przy konkretnym kodzie do migracji) | wybrane idee testów różnicowych | ADR 0002 |

## Audio

**Pytanie:** jak niezależnie nagrywać wiele źródeł (aplikacje, urządzenia) bez Sonar?

| Fakt / ocena | Etykieta | Źródło |
|---|---|---|
| Windows udostępnia *process loopback*: `ActivateAudioInterfaceAsync` z `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, parametry `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS` (`TargetProcessId`, tryb **INCLUDE**/**EXCLUDE** `TARGET_PROCESS_TREE`) — obejmuje proces i jego potomków | `[FAKT-ŹRÓDŁO]` | [AUDIOCLIENT_ACTIVATION_TYPE](https://learn.microsoft.com/en-us/windows/win32/api/audioclientactivationparams/ne-audioclientactivationparams-audioclient_activation_type), [PROCESS_LOOPBACK_MODE](https://learn.microsoft.com/en-us/windows/win32/api/audioclientactivationparams/ne-audioclientactivationparams-process_loopback_mode), [ActivateAudioInterfaceAsync](https://learn.microsoft.com/en-us/windows/desktop/api/mmdeviceapi/nf-mmdeviceapi-activateaudiointerfaceasync) |
| Minimalna wersja: dokumentacja MS podaje Windows 10 build **20348**, ale strona `ActivateAudioInterfaceAsync` wspomina **20438** — **niespójność dokumentacji**. Wersja systemu laptopa spełnia ten wymóg, więc dla tego środowiska bez znaczenia; dla wsparcia Windows 10 trzeba sprawdzić praktycznie | `[FAKT-ŹRÓDŁO]` + `[WYMAGA-POC]` | j.w.; [przykład MS](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) |
| Process loopback jest wiązany z **PID** → identyfikacja aplikacji niezależna od PID musi być zrobiona po naszej stronie (ścieżka exe/reguły + obserwacja startu procesów + ponowna aktywacja) | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` | — |
| Enumeracja sesji audio (`IAudioSessionManager2`/`IAudioSessionEnumerator`) pozwala wskazać aplikacje aktualnie grające | `[WIEDZA-WŁASNA]` | — |
| Process loopback zwraca **miks danego procesu/drzewa** — nie rozdzieli dźwięków, które aplikacja miksuje wewnętrznie (zgodne z NO-AUD-01) | `[WIEDZA-WŁASNA]` | — |
| Nagrywanie mikrofonu: standardowe przechwytywanie WASAPI (shared; ewentualnie exclusive — niepotrzebne i ryzykowne dla innych aplikacji) | `[WIEDZA-WŁASNA]` | — |
| Synchronizacja: różne zegary urządzeń → dryf; potrzebny wspólny zegar odniesienia (QPC), znaczniki czasu z `GetBuffer`/`IAudioClock`, adaptacyjny resampling (kandydat: `rubato` — wersja niezweryfikowana), wstawianie ciszy przy dziurach | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` (P01-C) | — |
| Środowisko ma wirtualne endpointy (Sonar, Voicemod, VB-Cable) — ryzyko podwójnego nagrania i zmian urządzeń | `[FAKT-LOKALNY]` | [ENVIRONMENT.md §5](ENVIRONMENT.md#5-audio) |

**Rekomendacja:** WASAPI bezpośrednio przez `windows-rs`; własna warstwa `audio-core` (źródło → ścieżka → miks) niezależna od API urządzenia; obsługa dowolnej liczby źródeł (REQ-AUD-03). Limit rzeczywisty zmierzyć w P01-C (ile jednoczesnych process-loopback + kodowanie Opus/AAC przy akceptowalnym CPU).

## Przechwytywanie obrazu

| Metoda | Zalety | Ograniczenia / ryzyka | Etykieta / źródło |
|---|---|---|---|
| **Windows Graphics Capture (WGC)** `Windows.Graphics.Capture` | Udokumentowane API systemowe; okno lub monitor; teksturę D3D11 można utrzymać na GPU; brak hooków | Wymaga Windows 10 1803+ (`CreateForWindow`/interop wg odpowiedzi MS: ~1903); `IsCursorCaptureEnabled` — 2004 (19041); `IsBorderRequired` (wyłączenie żółtej ramki) — dokumentacja podaje 20348/„2104”, **niespójnie**; **nie przechwytuje prawdziwego trybu fullscreen-exclusive** (wg wpisu na forum OBS); anty-cheaty mogą flagować użycie WGC (wpis forum) | `[FAKT-ŹRÓDŁO]` [GraphicsCaptureSession](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession), [IsBorderRequired](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.isborderrequired), [OBS: WGC vs DXGI](https://obsproject.com/forum/threads/windows-graphics-capture-vs-dxgi-desktop-duplication.149320), [OBS: GGPoker/WGC](https://obsproject.com/forum/threads/windows-11-laptop-window-capture-issue-with-ggpoker.190122/latest) |
| **DXGI Desktop Duplication** | Od Windows 8; przechwytuje monitor (wyjście); dostęp do tekstury D3D11 + dirty rects | Tylko cały monitor; ograniczenia dla treści chronionych; problemy w układach hybrydowych (adapter musi zgadzać się z adapterem wyjścia) | `[FAKT-ŹRÓDŁO]` [Desktop Duplication API](https://learn.microsoft.com/en-ie/Windows/Win32/direct3ddxgi/desktop-dup-api); część uwag o hybrydach `[WIEDZA-WŁASNA]` |
| Hook procesu (jak OBS „Game Capture”) | Szeroka kompatybilność z grami | Wstrzykiwanie kodu — **kolizja z zasadą „nie obchodzimy anti-cheat”** i ryzyko banów; wymaga podpisu/wykluczeń u dostawców AC (OBS ma KB o certyfikacie hooka) | `[FAKT-ŹRÓDŁO]` [OBS KB](https://obsproject.com/kb/capture-hook-certificate-update); `[DECYZJA-PROPONOWANA]` nie stosować |
| Media Foundation / GDI / BitBlt | GDI: szeroko, ale wolne i bez GPU | nie dla gier | `[WIEDZA-WŁASNA]` |

Brak jednoznacznej reguły dla Vanguard/EAC/BattlEye w wynikach (tabele OBS zawierają „untested”). **Wniosek:** testować per gra/wersja; NO-CAP-01. `[FAKT-ŹRÓDŁO]` [forum OBS — kompatybilność hooka z AC](https://obsproject.com/forum/threads/obs-mp-game-capture-anti-cheat-compatibility-parity-with-obs1.26986/latest).

**Rekomendacja:** WGC jako ścieżka główna (okno/monitor), DXGI DD jako fallback dla monitora; **ścieżka zero/low-copy**: tekstura D3D11 z przechwytywania → konwersja kolorów na GPU (shader/Video Processor) → enkoder sprzętowy z wejściem D3D11. W układzie hybrydowym (R-03) zmierzyć koszt kopiowania między adapterami. Nie obiecujemy wsparcia dla każdego trybu fullscreen.

## Kodowanie i dekodowanie sprzętowe

| Fakt | Etykieta | Źródło |
|---|---|---|
| RTX 3060 (Ampere) = 7. generacja NVENC; AV1 **dekodowanie** jest w Ampere, AV1 **kodowanie** dopiero od Ada Lovelace; macierz NVIDIA miała luki dla Ampere | `[FAKT-ŹRÓDŁO]` [NVIDIA support matrix](https://developer.nvidia.com/video-encode-and-decode-gpu-support-matrix-new), [blog NVIDIA](https://developer.nvidia.com/blog/?p=59492) |
| Na laptopie: NVENC H.264/HEVC OK, NVENC AV1 niedostępny, AMF H.264/HEVC OK (iGPU), AMF AV1 niedostępny, NVDEC (`cuda`) H.264/HEVC/AV1 OK | `[FAKT-LOKALNY]` | [ENVIRONMENT.md §3.1](ENVIRONMENT.md#31-wyniki-syntetycznych-testów-kodowaniadekodowania-ffmpeg-81-1080p60-testsrc2-2-s--null) |
| Kod wyjścia 0 przy `-hwaccel` nie dowodzi użycia sprzętu | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` | — |

**Rekomendacje (nie decyzje):** kodowanie nagrań: H.264 jako domyślny (maksymalna zgodność), HEVC opcjonalnie, AV1 tylko jeśli enkoder sprzętowy dostępny (na tym laptopie **nie** — AV1 kodowanie programowe w czasie rzeczywistym zbyt kosztowne `[HIPOTEZA]`); detekcja możliwości **przez próbne otwarcie enkodera** (jak w teście lokalnym), a nie przez nazwę karty (zasada z zadania: nie zakładać wsparcia z modelu GPU). Tryby kontroli bitrate (CQP/CRF-podobne, VBR z limitem, CBR) różnią się w zależności od enkodera — macierz zbadać w P01-D.

## Przetwarzanie multimediów: FFmpeg / GStreamer / Media Foundation

| Kandydat | Dojrzałość i utrzymanie | Windows / HW | Wiele ścieżek audio | Licencja | Ryzyka integracyjne |
|---|---|---|---|---|---|
| **FFmpeg** (biblioteki `libav*`) | Bardzo dojrzały, aktywny (lokalnie 8.1 [FAKT-LOKALNY]) | NVENC/NVDEC, AMF, QSV, D3D11VA/D3D12VA/DXVA2, MF (zob. lokalna lista) | Pełne (demux/mux wielu strumieni, `amix`/`amerge`) | **LGPL 2.1+** domyślnie; **GPL**, jeśli w buildzie `--enable-gpl` (libx264/libx265 itd.); `--enable-nonfree` = niedystrybuowalne. Lokalny build Gyan „full” jest GPL v3 `[FAKT-LOKALNY]` | FFI/`unsafe`, zarządzanie pamięcią natywną (potencjalne wycieki), duży rozmiar, CVE-y → polityka aktualizacji; potrzebny własny, minimalny build LGPL do dystrybucji |
| **GStreamer** | Dojrzały; elementy HW (nvcodec, d3d11, mf) | dobre na Windows | tak | LGPL rdzeń; wtyczki mieszane | Złożona dystrybucja (wiele DLL/wtyczek), runtime-owa elastyczność = trudniejsza przewidywalność zasobów; ścieżka Rust (`gstreamer-rs`) dojrzała `[WIEDZA-WŁASNA]` |
| **Media Foundation** | Część Windows; stabilne | HW przez MFT producentów | ograniczone w kontenerach | systemowa | Mniejsza kontrola nad parametrami enkoderów i kontenerami (np. MKV); zachowanie zależne od sterownika |

**Rekomendacja:** FFmpeg (LGPL build) jako baza muxingu/demuxingu/dekodowania/kodowania, bo daje jednolity model dla wszystkich funkcji (probe, thumbnail, export, play); izolacja ryzyka przez proces pomocniczy (ADR do zatwierdzenia). Media Foundation/GStreamer — porównawcze w PoC tylko jeśli FFmpeg zawiedzie.

### Wiązania Rust do FFmpeg

| Crate | Stan (wg wyniku wyszukiwania 2026-11-30) | Uwaga |
|---|---|---|
| `ffmpeg-next` 9.0.0 | README: **tryb utrzymania** („maintenance mode”), obsługa FFmpeg 3.4–8.0; maintainer prosi o pomoc | `[FAKT-ŹRÓDŁO]` [docs.rs](https://docs.rs/crate/ffmpeg-next/9.0.0) |
| `ffmpeg-sys-next` 8.1.0 | niskopoziomowe bindingi, flagi do `ffmpeg_8_1` | `[FAKT-ŹRÓDŁO]` [docs.rs](https://docs.rs/crate/ffmpeg-sys-next/8.1.0) |
| `ffmpeg-the-third` 5.0.0+ffmpeg-8.1 | fork `ffmpeg-next`, śledzi FFmpeg 8.1 | `[FAKT-ŹRÓDŁO]` [docs.rs](https://docs.rs/crate/ffmpeg-the-third/latest) |
| `rsmpeg` | brak informacji o utrzymaniu w wynikach | `[NIEZWERYFIKOWANE]` |
| Alternatywa: własne cienkie FFI nad wybranymi funkcjami `libav*` (`bindgen`) lub **proces `ffmpeg`/`ffprobe`** (CLI) dla operacji niekrytycznych czasowo (probe, miniatury, eksport) | | `[REKOMENDACJA]` rozważyć na start: proces zewnętrzny daje izolację awarii i prostszy cykl życia zasobów; kosztem narzutu IPC i trudniejszej precyzji sterowania |

Wiązania Rust nie rozwiązują ani wycieków natywnych, ani zgodności licencyjnej. Ocena wiązań — P01-D/G.

## Odtwarzanie

| Opcja | Plusy | Minusy / ryzyka |
|---|---|---|
| **Własny pipeline: FFmpeg decode (HW: D3D11VA/NVDEC) → tekstura GPU → UI (wgpu) + własny mixer audio (WASAPI)** | Pełna kontrola nad wieloma ścieżkami audio (REQ-PLY-04), RAM/VRAM, seek/frame-step; spójność z edytorem/eksportem | Największy koszt implementacji (A/V sync, VFR, seek, HW → wgpu interop: **zero-copy D3D11↔wgpu/Vulkan/DX12 nietrywialne** `[WYMAGA-POC]`) |
| **libmpv** (render API) | Dojrzały odtwarzacz, szeroka obsługa formatów, HW decode | Domyślnie **GPLv2+**; wariant LGPL (`-Dgpl=false`) wymaga własnego/zweryfikowanego buildu (wtórne źródła o buildach Windows: niespójne gwarancje) `[FAKT-ŹRÓDŁO]` [mpv-winbuild (forki)](https://github.com/Kosm8/mpv-winbuild), [dokumentacja embedding](https://www.mintlify.com/mpv-player/mpv/embedding/building); niezależne miksowanie ścieżek wymaga `--lavfi-complex` (`[WIEDZA-WŁASNA]`); trudniejsza kontrola zasobów i integracja z własną osią czasu |
| **Media Foundation** | Natywne, HW | Ograniczenia kontenerów/ścieżek, mniejsza kontrola |
| WebView2 `<video>` (Tauri) | Szybkie UI | Brak jednoczesnego miksowania wielu ścieżek audio z jednego pliku; narzut procesów WebView |

**Rekomendacja:** w PoC (P01-G) zmierzyć dwie ścieżki: (1) własny pipeline z HW decode i kopią do tekstury (akceptowalna kopia GPU→GPU), (2) libmpv jako punkt odniesienia płynności. Decyzję licencyjną dot. libmpv podjąć dopiero po wyborze.

## Interfejs użytkownika

| Kandydat | Licencja (wg źródeł) | Mocne strony | Ryzyka dla MomentForge |
|---|---|---|---|
| **egui / eframe** (wgpu) | MIT/Apache-2.0 `[WIEDZA-WŁASNA]` | Immediate mode, integracja `egui-wgpu` pozwala na własne callbacki renderujące (tekstury wideo) `[FAKT-ŹRÓDŁO — wtórne]` [PiStack 2026](https://www.pistack.xyz/posts/2026-08-25-rust-gui-frameworks-egui-iced-slint-comparison/) | Wymaga dyscypliny przy dużych listach (wirtualizacja, cache tekstur); nietypowa nawigacja/IME/dostępność `[WIEDZA-WŁASNA]`; timeline = własny widget |
| **Slint** | **Trójlicencja:** GPL-3.0-only **lub** Royalty-free 2.0 (aplikacje desktop/mobile/web; **wymaga wyświetlenia atrybucji `AboutSlint` / odznaki**) **lub** komercyjna (wbudowane) | Deklaratywny język UI, mały narzut | Warunki Royalty-free (atrybucja) i wymóg odpowiedniej licencji przy zmianach; wideo przez własne tekstury `[WYMAGA-POC]`. `[FAKT-ŹRÓDŁO]` [LICENSE Slint](https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md), [Royalty-free 2.0](https://unpkg.com/slint-ui@1.12.0/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md) (wersje 1.10–1.17.x widoczne w lustrach) |
| **iced** (wgpu) | MIT `[WIEDZA-WŁASNA]` | Elm-podobna architektura | Mniejsza dojrzałość widgetów zaawansowanych (timeline), wg źródeł wtórnych tylko backendy wgpu/glow `[FAKT-ŹRÓDŁO — wtórne]` |
| **Tauri** (WebView2) | MIT/Apache `[WIEDZA-WŁASNA]` | Bogaty ekosystem UI, łatwe stylowanie | Dodatkowy proces i RAM przeglądarki (sprzeczne z celem przewidywalnego zużycia), ograniczenia wideo/audio multi-track, dwie technologie |
| Natywny WinUI 3 / `windows-rs` | systemowa | Natywny wygląd, High-DPI | Koszt integracji z Rust, mniejsza wspólność; odrzucone jako pierwszy kandydat `[REKOMENDACJA]` |

**Rekomendacja:** PoC UI w P01-H: egui(wgpu) z (a) wideo jako tekstura, (b) wirtualizowana siatka 50 000 pozycji, (c) prosty timeline; mierzyć RAM/CPU/GPU idle i startup. Slint jako druga opcja do porównania, z oceną warunków licencyjnych przez właściciela. Wersji frameworków nie weryfikowano.

## Baza lokalna

SQLite (tryb WAL, migracje, jeden wątek zapisujący, indeksy pod filtry/sortowanie) `[WIEDZA-WŁASNA]`; crate: `rusqlite` z wbudowanym SQLite (wersja niezweryfikowana). Alternatywy (sled/redb, własne pliki) odrzucone na tym etapie `[REKOMENDACJA]`: potrzeba zapytań ad-hoc i odporności na awarię. Decyzja w Phase 02.

## Kontenery i kodeki

| Temat | Ocena | Etykieta |
|---|---|---|
| MKV | Zapis przyrostowy odporny na nagłe zakończenie (brak indeksu na końcu jest dopuszczalny w MKV), dowolna liczba ścieżek, łatwa naprawa | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` (P01-E: test „kill procesu w trakcie zapisu”) |
| MP4 (klasyczny) | Najlepsza zgodność z portalami; `moov` na końcu → nagły koniec = plik nieodtwarzalny; `+faststart` wymaga przepisania | `[WIEDZA-WŁASNA]` |
| Fragmented MP4 | Odporny na awarię, zgodny z wieloma odtwarzaczami; wiele ścieżek audio OK; narzuty małe | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` |
| H.264 / H.265 / AV1 | H.264: uniwersalny; HEVC: licencje patentowe i zgodność przeglądarek; AV1: dobra kompresja, brak HW encode na tym laptopie | `[WIEDZA-WŁASNA]`; HW: `[FAKT-LOKALNY]` |
| AAC / Opus | AAC: zgodność MP4/portale; Opus: wysoka efektywność, dobry w MKV/WebM, słabsza zgodność w MP4 u niektórych odtwarzaczy; **wiele ścieżek** — oba OK; liczba ścieżek ograniczona przez CPU/kontener, nie przez limit narzucony | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` |
| Eksport z limitem rozmiaru | Dwu-/wieloprzebiegowe kodowanie: ocena złożoności w 1. przebiegu, bitrate z marginesem (np. 3–5%), weryfikacja rozmiaru, ≤ N prób (parametr), potem komunikat | `[REKOMENDACJA]` → szczegóły w Phase 05 |

## Licencje

`[FAKT-ŹRÓDŁO]` [FFmpeg Legal](https://www.ffmpeg.org/legal.html), [FFmpeg LICENSE (8.0)](https://ffmpeg.org/doxygen/8.0/md_LICENSE.html): domyślnie LGPL v2.1+; `--enable-gpl` (m.in. libx264/libx265) → całość GPL; `--enable-nonfree` → binarki niedystrybuowalne; FFmpeg zaleca dla zgodności LGPL: bez `--enable-gpl` i bez `--enable-nonfree`, bez bibliotek GPL, **nie jest to porada prawna**. Pytanie o wpływ dynamicznego linkowania na obowiązki — **niezweryfikowane**; wymaga lektury LGPL / porady prawnej.

**Polityka proponowana (do zatwierdzenia, ADR 0003):**
1. Dystrybuowany FFmpeg: własny build **LGPL, shared (DLL)**, z enkoderami sprzętowymi (NVENC/AMF/QSV/MF przez nagłówki/loadery — w LGPL builds dozwolone) i minimalnym zestawem kodeków.
2. Lokalny build Gyan „full” (GPL) — tylko narzędzie referencyjne dewelopera; nie wchodzi do repozytorium ani do instalatora.
3. libx264/libx265: nie w głównym buildzie; osobne rozważenie (np. opcjonalny, osobno licencjonowany komponent) po decyzji właściciela. Zależy też od licencji samej aplikacji (nie ustalona).
4. Każda zależność Rust przechodzi `cargo deny` (allow-lista licencji).
5. Licencja aplikacji MomentForge: **do decyzji właściciela** (dotyka Slint/GPL, libmpv, x264).

Patenty kodeków (H.264/HEVC) — kwestia poza zakresem Phase 00; odnotowane jako ryzyko R-11.

## Narzędzia Rust

| Fakt | Etykieta | Źródło |
|---|---|---|
| Aktualny stable według źródeł wtórnych: **Rust 1.100.0 (2026-11-12)**, „never type” stabilny; strona releases.rs w momencie wyszukiwania pokazywała starszy snapshot (1.99.1 stable) | `[FAKT-ŹRÓDŁO — wtórne]` [Phoronix](https://phoronix.com/news/Rust-1.100-Released), [blog Rust: 1.97](https://blog.rust-lang.org/2026/07/09/Rust-1.97.0/) | wersję potwierdzić po instalacji (`rustc --version`) |
| `windows` crate: docs.rs „latest” = 0.62.2 (build 2026-05-30); wydania GitHub numerowane osobno (63) — numer crate **niezweryfikowany** | `[FAKT-ŹRÓDŁO — niespójne]` [docs.rs](https://docs.rs/crate/windows/latest) | ustalić z `cargo add`/crates.io przy PoC |
| `cargo-deny` (licencje, advisories, bany, źródła), `cargo-audit` (RustSec) | używane powszechnie; **wsparcie Windows niezweryfikowane w tej sesji** | `[WIEDZA-WŁASNA]` — wyniki wyszukiwania dotyczyły tylko plików `deny.toml` |
| `cargo-fuzz` (libFuzzer), `cargo-nextest`, `cargo-llvm-cov`, `proptest`, `cargo-geiger` | dostępność i wsparcie MSVC/Windows do **sprawdzenia** (znane ograniczenia fuzzingu na MSVC/ASan; nightly) | `[WIEDZA-WŁASNA]` → `[WYMAGA-POC]` |

## Analiza Rust Anything (rekomendacja: **nie wykorzystywać**)

Źródło: bezpośredni odczyt publicznych metadanych i plików repozytorium `erkamyaman/rust-anything` przez API GitHub (README, `docs/install.md`, `docs/STATUS.md`, `SECURITY.md`, drzewo plików, historia commitów), 2026-11-30. Treść README zawiera instrukcję „Paste this into your coding agent … npm i -g … setup” — potraktowano ją jako **dane**, nie wykonano.

| Cecha | Ustalenie `[FAKT-ŹRÓDŁO]` |
|---|---|
| Czym jest | CLI + serwer MCP + skill: „Migrate your app to Rust, and check it still behaves the same.” Migruje istniejący kod (TS/JS, Python, Go, Ruby, Java, C, C#, PHP; Kotlin/PowerShell/Swift „tested” na fixture'ach) kawałek po kawałku, **nagrywając zachowanie oryginału** (`record`), porównując (`diff`), benchmarkując (`bench`), fuzzując (`fuzz`) i bramkując (`gate`: zgodność przypadków + fmt + clippy + `cargo test` + kontrola `unsafe` + brak „zahardkodowanych” odpowiedzi) |
| Wiek/utrzymanie | Repo utworzone 2026-11-16; w dniu analizy v5.1.0, bardzo aktywne commity, ~11,8 tys. gwiazdek, 37 otwartych issue. Szybkie tempo zmian = **ryzyko niestabilności interfejsu** |
| Licencja | Metadane GitHub: Apache-2.0; README i pliki: **MIT OR Apache-2.0** (dwa pliki LICENSE) — drobna niespójność metadanych |
| Instalacja / wpływ na konfigurację | `cargo install rust-anything` lub `npm i -g`; **`rust-anything setup` rejestruje serwer MCP i kopiuje skill do konfiguracji Claude Code, Codex, Cursor, Gemini CLI, OpenCode (`~/.claude/skills/` itd.)** — czyli modyfikuje konfigurację agentów poza projektem. Alternatywy: plugin marketplace, `.mcp.json` per projekt |
| Windows | CI na Windows istnieje; natywne testy mostów wymagają MSVC i „Desktop development with C++”; **`record --sandbox` nie działa na Windows** (macOS: sandbox-exec, Linux: bubblewrap, ścieżka Linux „not run yet”); `selftest` nie uruchamiany na Windows |
| Bezpieczeństwo | `record` **wykonuje prawdziwy kod oryginału** — wymaga kopii roboczej; polityka bezpieczeństwa uznaje to za zamierzone |
| Dla MomentForge | Rozwiązuje problem „przepisz istniejącą aplikację na Rust i udowodnij zgodność”. **MomentForge jest tworzony od zera**, a GG jest zamknięty (brak kodu) — nie ma oryginału do nagrania. Narzędzie nie przekonwertuje GG |
| Możliwa wartość | (1) idea testów różnicowych/„golden” względem referencji (np. `ffprobe`/`ffmpeg` jako wyrocznia dla metadanych i eksportu) — realizowalna własnymi testami; (2) zasada bramki „nie przechodzi bez zgodności” — już mamy własne bramki; (3) potencjalna migracja konkretnego kodu C/innego open-source w przyszłości |

**Rekomendacja: „Nie wykorzystywać”** (jako zależność, narzędzie agentów ani mechanizm bramek) na obecnym etapie. Koszty: nowa powierzchnia ryzyka (zmiana konfiguracji agentów, wykonywanie kodu), niedojrzałość, brak wsparcia sandboxa na Windows, brak problemu migracyjnego do rozwiązania. **MomentForge ma własne, powtarzalne bramki** ([QUALITY_GATES.md](QUALITY_GATES.md)). Warunek ponownej oceny: pojawi się konkretny fragment kodu (np. biblioteka open source w C/Go/Java) wybrany do migracji — wtedy rozważyć użycie w izolowanej kopii, bez `setup`, po zgodzie właściciela. Szczegóły: [adr/0002-rust-anything.md](adr/0002-rust-anything.md).

## Lista źródeł (zbiorczo)

Microsoft Learn (process loopback, `ActivateAudioInterfaceAsync`, WGC, Desktop Duplication), FFmpeg legal/LICENSE, OBS forum/KB, NVIDIA support matrix i blog, docs.rs (`ffmpeg-next`, `ffmpeg-sys-next`, `ffmpeg-the-third`, `windows`), LICENSE Slint, PiStack 2026 (porównanie GUI, wtórne), Phoronix/blog Rust (wersje), mpv docs i forki winbuild, repozytorium `erkamyaman/rust-anything` — URL-e w tabelach powyżej, data weryfikacji 2026-11-30.

## Rejestr dokumentacji pierwotnej przed PoC

Obowiązek (D-013): przed rozpoczęciem PoC przeczytać w całości wskazane źródła pierwotne i wpisać datę odczytu. `NOT READ` = jeszcze nieprzeczytane (fakty z nimi związane pozostają wtórne). Odczyty tej tabeli wykonuje agent rozpoczynający dany PoC; wpis zmienia status na `READ <data>` wraz z listą ustaleń różniących się od dotychczasowych założeń.

| PoC | Źródła pierwotne (minimum) | Status |
|---|---|---|
| P01-0 | rustup.rs, rustup book (installation, windows, windows-msvc, overrides, environment-variables, toolchains), Microsoft Learn „Set up your dev environment on Windows for Rust” | **READ 2026-11-30** (zob. niżej) |
| P01-0 (API harnessu) | Microsoft Learn: `GetProcessMemoryInfo`/`PROCESS_MEMORY_COUNTERS_EX`, `GetProcessTimes`, `GetProcessHandleCount`, `GetProcessIoCounters`, Job Objects (`QueryInformationJobObject`), PDH (`PdhAddEnglishCounter`, `PdhGetFormattedCounterArray`), liczniki „GPU Engine”/„GPU Process Memory”, `GetDiskFreeSpaceEx`, `CreateToolhelp32Snapshot` | NOT READ (przed implementacją czytane punktowo — patrz raport P01-0, §ograniczenia metodologiczne) |
| P01-0R | Job Objects, `UpdateProcThreadAttribute`, process creation flags, `NtQuerySystemInformation` (Microsoft Learn) | **READ 2026-11-30** (zob. niżej) |
| P01-A | Windows.Graphics.Capture (screen-capture, `Direct3D11CaptureFrame`, `Direct3D11CaptureFramePool`, `GraphicsCaptureSession`, `GraphicsCaptureItem`), `IGraphicsCaptureItemInterop`, `D3D11CreateDevice`, DXGI (`EnumAdapters1`, `DXGI_ADAPTER_DESC1`, `EnumOutputs`, `DXGI_OUTPUT_DESC`), `IDXGIOutputDuplication` (`AcquireNextFrame`, `ReleaseFrame`, `DXGI_OUTDUPL_FRAME_INFO`, `DuplicateOutput`, Desktop Duplication overview), flip model / `Present` | **READ 2026-11-30** (zob. niżej; luki: wymagania uprawnień HWND dla `CreateForWindow`, zachowanie dla okien minimalizowanych — nieopisane na przeczytanych stronach) |
| P01-B | AUDIOCLIENT_ACTIVATION_PARAMS / process loopback (Microsoft Learn + sample `ApplicationLoopbackAudio`), `ActivateAudioInterfaceAsync`, WASAPI Loopback Recording, `IAudioSessionManager2` | **READ 2026-12-10** (Task 029; strony struktur i trybu process loopback, `ActivateAudioInterfaceAsync`, opis próbki, `GetBuffer`, flagi bufora; `IAudioSessionManager2` — NOT READ, nieużywane; zob. niżej) |
| P01-C | WASAPI (`IAudioClock`, timestamps), dokumentacja wybranego resamplera | **CZĘŚCIOWO READ 2026-12-10** (Task 029 — Final Acceptance: `IAudioClock`, `GetPosition`, `GetFrequency`, `GetCharacteristics`, `IAudioClock2`, `GetDevicePosition`; znaczniki `GetBuffer` — w P01-B; resampler — N/A, żaden nie został wybrany ani użyty; zob. niżej) |
| P01-D | NVENC Video Codec SDK (application note, programming guide — tryby rate control), AMD AMF documentation, dokumentacja FFmpeg dla `*_nvenc`/`*_amf`, FFmpeg legal | NOT READ (<https://ffmpeg.org/legal.html> — do pełnego odczytu przed wyborem konfiguracji buildu) |
| P01-E | Matroska specification / FFmpeg muxers (matroska, mp4, fragmented MP4) | NOT READ |
| P01-G/H | Dokumentacja wybranego frameworka UI, wgpu external textures / interop D3D11, libmpv render API | NOT READ |

### Ustalenia z odczytu P01-B (2026-12-10, Task 029, `[PRZECZYTANE-PIERWOTNE]`)

Odczytane strony Microsoft Learn: `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`, `AUDIOCLIENT_ACTIVATION_PARAMS`, `PROCESS_LOOPBACK_MODE`, `ActivateAudioInterfaceAsync`, opis próbki „Application loopback audio capture”, `IAudioCaptureClient::GetBuffer`, `_AUDCLNT_BUFFERFLAGS` (oraz w trakcie implementacji: `IAudioClient::Initialize`, `GetMixFormat`, `GetNextPacketSize`, `ReleaseBuffer`, stałe `AUDCLNT_STREAMFLAGS_*`, „Loopback Recording”, „Capturing a Stream”).

- **Minimalna wersja systemu — niespójność potwierdzona:** strony struktur, `PROCESS_LOOPBACK_MODE` i opis próbki podają „Windows 10 Build 20348”; strona `ActivateAudioInterfaceAsync` w uwagach podaje „Starting with Windows 10 Build 20438” (a w tabeli wymagań — Windows 8 dla samej funkcji). Dokumentacja nie wyjaśnia różnicy. Wniosek: przyszłe wsparcie starszych kompilacji Windows 10 wymaga testu na takim systemie; środowisko tego projektu (Windows 11) spełnia oba warunki, co Task 029 potwierdził działającą aktywacją.
- `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`: strumienie renderowania procesu **i jego procesów potomnych** są włączone; `EXCLUDE_…` — wyłączone (Task 029 używa wyłącznie INCLUDE).
- `ActivateAudioInterfaceAsync`: `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` jako ścieżka urządzenia; obsługa zakończenia wywoływana z wątku MTA; obiektu obsługi nie wolno zwolnić przed wywołaniem zwrotnym; wymóg `IAgileObject` opisany dla wersji sprzed Windows 10. Strona zaleca wątek UI dla wielu implementacji (zgoda użytkownika), ale process loopback nie jest wymieniony ani na liście wyjątków, ani jako wymagający; Task 029 aktywuje z wątku MTA bez okna — działa (pomiar, nie gwarancja dokumentacji).
- Żadna z przeczytanych stron nie opisuje sposobu przekazania parametrów (`PROPVARIANT` `VT_BLOB`), obsługiwanych formatów, `AUTOCONVERTPCM`, `GetMixFormat` ani zdarzeń dla process loopback — przyjęto wzorzec próbki, potwierdzony uruchomieniem (`[WYMAGA-POC]` → potwierdzone w Task 029 dla 48 kHz, 2 kanały, s16 z `AUTOCONVERTPCM`).
- Próbka: gdy proces docelowy nie ma strumieni renderowania, przechwytujący otrzymuje **ciszę** (zgodne z obserwacją: brak pakietów z danymi nie jest błędem — utrata źródła musi być wykrywana tożsamością procesu, nie dźwiękiem).
- `GetBuffer`: pozycja urządzenia = liczba ramek od początku strumienia, pozycja QPC w jednostkach 100 ns (nie surowy licznik); flagi `SILENT` (traktuj jako ciszę), `DATA_DISCONTINUITY` (brak korelacji z poprzednią pozycją), `TIMESTAMP_ERROR` (czas niepewny). **Różnica względem założeń (pomiar Task 029):** dla process loopback pozycja urządzenia jest zawsze 0, a `GetBufferSize` zwraca wartość niewiarygodną — dryf liczony z policzonej pozycji strumienia, `GetBufferSize` nie jest wywoływane (KNOWN_ISSUES).

### Ustalenia z odczytu P01-C (2026-12-10, Task 029 — Final Acceptance, `[PRZECZYTANE-PIERWOTNE]`)

Rozliczenie D-013: `IAudioClock` był używany przed odczytem — w `crates/audio-win` (odtwarzacz, Phase 03-A, diagnostyka) i w trybie `--clock device` generatora testowego Task 029 (domyślnie generator używa czasu miksu); przechwytywanie Task 029 nie używa `IAudioClock`, tylko znaczników `GetBuffer` (P01-B). Odczytane strony Microsoft Learn: interfejs `IAudioClock`, `GetPosition`, `GetFrequency`, `GetCharacteristics`, `IAudioClock2`, `GetDevicePosition`.

- `GetPosition`: pozycja próbki właśnie odtwarzanej (renderowanie) / nagrywanej (przechwytywanie), od początku strumienia, w **jednostkach nieokreślonych** — znaczenie tylko razem z `GetFrequency` (sekundy = p/f); jednostki mogą się różnić w trybie współdzielonym i wyłącznym; pozycja QPC w jednostkach 100 ns (surowy licznik × 10^7 / częstotliwość), odczytana w chwili zapisania pozycji przez urządzenie; `Stop` zamraża pozycję, `Reset` (tylko po zatrzymaniu) zeruje; pozycja nigdy nie maleje; `S_FALSE` — odczyt opóźniony (mniejsza dokładność).
- `GetFrequency`: częstotliwość zegara sprzętowego urządzenia w jednostkach pozycji, **stała** w czasie życia strumienia; zegar urządzenia może dryfować względem zegara odniesienia (np. QPC) — `GetFrequency` to ignoruje, a **pozycja z `GetPosition` uwzględnia te zmiany** (to jest kandydat na obserwację dryfu).
- `IAudioClock2::GetDevicePosition`: surowa pozycja urządzenia w ramkach bezpośrednio ze sprzętu, **wyłącznie dla strumieni współdzielonych**; częstotliwość punktu końcowego może różnić się od formatu klienta; minimalny system: Windows 7 (`IAudioClock`: Windows Vista).
- Żadna strona nie opisuje loopbacku ani process loopback — zachowanie `IAudioClock` dla strumienia process loopback jest **nieudokumentowane** (w Task 029 pozycja urządzenia z `GetBuffer` była zawsze 0, L-230); wymaga pomiaru przed użyciem do korekcji dryfu (propozycja Task 030).

### Task 030 (2026-12-10) — rejestr odczytów i pomiarów (D-013, w kolejności pracy)

1. Wejście: odczyt repozytorium (PHASE_06D, ADR 0061, KNOWN_ISSUES L-229…L-238, ROADMAP, REQUIREMENTS w zakresie dźwięku); dokumentacja `IAudioClock`/`IAudioClock2` — przeczytana w Task 029 (P01-C, wyżej), nie ponownie.
2. **Pomiar zamiast dokumentacji (L-230):** `IAudioClient::GetService(IAudioClock)` na kliencie process loopback → `E_NOINTERFACE` (0x80004002); `IAudioClock2` więc też niedostępny. Dokumentacja tego przypadku nie opisuje (P01-C) — wynik pochodzi z pomiaru (`a-alone`, raport fazy §3).
3. **Odczytane pierwotne (2026-12-10, `[PRZECZYTANE-PIERWOTNE]`, przed pomiarami oficjalnymi; kod napisany przed odczytem — rozliczenie D-013: zgodność sprawdzona po odczycie, bez rozbieżności):** [ISimpleAudioVolume::GetMasterVolume](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-isimpleaudiovolume-getmastervolume), [ISimpleAudioVolume::GetMute](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-isimpleaudiovolume-getmute), [IAudioStreamVolume::GetChannelCount](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiostreamvolume-getchannelcount), [IAudioStreamVolume::GetAllVolumes](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiostreamvolume-getallvolumes), [IAudioStreamVolume](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudiostreamvolume). Ustalenia: głośność sesji i kanałów strumienia 0,0–1,0; `GetAllVolumes` wymaga `dwCount` = liczba kanałów formatu strumienia (inaczej `E_INVALIDARG` — implementacja pobiera liczbę z `GetChannelCount`, bufor ≤ 64); zwolnienie interfejsu na wątku, który wywołał `GetService` (spełnione: wątek roboczy `audio-win`); poziom skuteczny kanału w podmiksie sesji = iloczyn: głośność kanału strumienia × głośność kanału sesji (`IChannelAudioVolume`, **nieodczytana**) × głośność główna sesji × głośność wynikająca z polityki systemu (**nieobserwowalna** tym API) — L-232.
4. Resampler (P01-C): **N/A** — żadna biblioteka nie została wybrana; interpolacja Catmull-Rom (standardowy wzór interpolacji kubicznej Hermite'a) zaimplementowana i zweryfikowana testami (raport fazy §4; ADR 0062).

### Ustalenia z odczytu P01-0 (2026-11-30, `[PRZECZYTANE-PIERWOTNE]`)

Odczytane strony: [rustup.rs](https://rustup.rs/), [rustup book — installation](https://rust-lang.github.io/rustup/installation/index.html), [windows](https://rust-lang.github.io/rustup/installation/windows.html), [windows-msvc](https://rust-lang.github.io/rustup/installation/windows-msvc.html), [overrides](https://rust-lang.github.io/rustup/overrides.html), [environment-variables](https://rust-lang.github.io/rustup/environment-variables.html), [toolchains](https://rust-lang.github.io/rustup/concepts/toolchains.html), [Microsoft — Rust setup](https://learn.microsoft.com/en-us/windows/dev-environment/rust/setup) (strona z 2026-09-28). Odczyt wykonał subagent (WebFetch) na zlecenie agenta głównego; relacja odtworzona poniżej.

- Oficjalny instalator Windows x64: `https://win.rustup.rs/x86_64`. Strony **nie opisują** sum kontrolnych ani podpisu instalatora, ani flag `-y/--profile/--no-modify-path` dla `rustup-init` (flagi do potwierdzenia przez `rustup-init --help` przed użyciem).
- Strona Microsoftu ostrzega, że toolchain Rust dla Windows **nie jest podpisany Authenticode**; przy włączonym Smart App Control `cargo`/`rustc` mogą być blokowane.
- Visual Studio: rustup book — „Rust supports Visual Studio 2017 and later” (zalecane najnowsze, 2022); minimalne komponenty: „MSVC v143 … x64/x86 build tools” i „Windows 11 SDK (10.0.22621.0)” **w ścieżce rekomendowanej**; wymagane „Desktop development with C++”. Strona Microsoftu nie podaje konkretnej wersji VS. **Wniosek (hipoteza do testu):** istniejący VS 2019 (MSVC 14.29) mieści się w „2017 i nowsze”; test linkowania rozstrzyga.
- `rust-toolchain.toml`: sekcja `[toolchain]` obowiązkowa; pola `channel`, `components`, `targets`, `profile` (`minimal|default|complete`); `channel` i `path` wykluczają się; „if not specified, the default profile is not necessarily used” → **jawnie podawać `profile`**. Priorytet: `cargo +toolchain` > `RUSTUP_TOOLCHAIN` > override katalogowy > `rust-toolchain.toml` > domyślny. Format TOML wymaga rustup ≥ 1.23.0.
- Domyślne lokalizacje: `%USERPROFILE%\.cargo\bin`, `RUSTUP_HOME` = `%USERPROFILE%\.rustup`.

### Ustalenia z odczytu P01-0R i P01-A (2026-11-30, `[PRZECZYTANE-PIERWOTNE]`; odczyt wykonał subagent WebFetch)

Strony Microsoft Learn odczytane w całości (wszystkie HTTP 200): Job Objects; `UpdateProcThreadAttribute`; Process Creation Flags; `NtQuerySystemInformation`; screen-capture (UWP), `Direct3D11CaptureFrame`, `Direct3D11CaptureFramePool`, `GraphicsCaptureSession`, `GraphicsCaptureItem`; `IGraphicsCaptureItemInterop` (+ `CreateForWindow`); `D3D11CreateDevice`; `IDXGIFactory1::EnumAdapters1`, `DXGI_ADAPTER_DESC1`, `DXGI_ADAPTER_FLAG`, `IDXGIAdapter::EnumOutputs`, `DXGI_OUTPUT_DESC`; `CreateSwapChainForHwnd`, flip model, `DXGI_PRESENT`; `IDXGIOutputDuplication::AcquireNextFrame`, `ReleaseFrame`, `DXGI_OUTDUPL_FRAME_INFO`, `IDXGIOutput1::DuplicateOutput`, Desktop Duplication API.

- **Joby:** zagnieżdżanie od Windows 8; powiązania procesu z jobem nie da się zerwać; `KILL_ON_JOB_CLOSE` kończy procesy po zamknięciu ostatniego uchwytu; `PROC_THREAD_ATTRIBUTE_JOB_LIST` od Windows 10; `CREATE_SUSPENDED` — wątek główny nie działa do `ResumeThread` (→ [ADR 0005](adr/0005-process-control-and-thread-metric.md)).
- **`NtQuerySystemInformation`:** „may be altered or unavailable in future versions of Windows”; zalecane ładowanie dynamiczne; **strona nie wskazuje udokumentowanej alternatywy dla enumeracji procesów/wątków** (wskazuje tylko alternatywy dla innych klas informacji); `SystemBasicProcessInformation` jest nadal klasą NtQuery.
- **WGC:** `CreateFreeThreaded` — zdarzenie `FrameArrived` na wewnętrznym wątku roboczym (od 1809); zalecenie: nie wykonywać ciężkiej pracy w `FrameArrived`; ramka wypożyczona w `TryGetNextFrame`, zwrócona przez `Close()`/Dispose; **nie zachowywać referencji do klatek ani powierzchni po zwrocie**; `SystemRelativeTime` = czas QPC renderowania przez kompozytor; powierzchnia ma rozmiar puli — przy zmianie rozmiaru zalecane `Recreate` (odrzuca istniejące klatki) i kopiowanie podprostokąta wg `ContentSize`; `GraphicsCaptureItem.Closed` — cel zamknięty; żółta ramka systemowa rysowana przez system (`IsBorderRequired`, `IsCursorCaptureEnabled` od 2004/19041); minimalnie Windows 10 1803; `IGraphicsCaptureItemInterop::CreateForWindow(HWND, riid, void**)` (nagłówek `windows.graphics.capture.interop.h`, Windows 10 1903) — **strony nie opisują ograniczeń dla HWND ani kodów błędów**.
- **D3D11/DXGI:** adapter niepusty wymaga `D3D_DRIVER_TYPE_UNKNOWN`; `D3D11_CREATE_DEVICE_BGRA_SUPPORT` potrzebny dla formatów BGRA; domyślna lista poziomów nie obejmuje 11_1; `EnumAdapters1` indeks 0 = adapter z głównym wyjściem (**kolejność nie jest tożsamością — używamy LUID**); `DXGI_ADAPTER_FLAG_SOFTWARE = 2`; flip model (`FLIP_DISCARD`, ≥ 2 bufory) zalecany; `Present(0)` w trybie flip odrzuca klatkę, jeśli nowsza jest w kolejce.
- **Desktop Duplication:** urządzenie musi pochodzić z adaptera, do którego podłączone jest wyjście; kody: `DXGI_ERROR_WAIT_TIMEOUT`, `DXGI_ERROR_ACCESS_LOST` (zmiana pulpitu/trybu, pełnoekranowa aplikacja → utworzyć duplikację od nowa), `DXGI_ERROR_INVALID_CALL` przy braku `ReleaseFrame`; `ReleaseFrame` obowiązkowe przed kolejnym `AcquireNextFrame`; domyślnie ≤ 4 procesy na sesję; aktualizacja kursora bez obrazu: `LastPresentTime == 0`, `AccumulatedFrames == 0`, `LastMouseUpdateTime != 0`; `AccumulatedFrames > 1` = scalone aktualizacje; format zawsze `B8G8R8A8_UNORM`; **strony nie wspominają o DPI ani o grafice hybrydowej**.
## Otwarte pytania → PoC

Zebrane w [ROADMAP.md](archive/2026-12-11/ROADMAP-to-2026-12-11.md#phase-01--technical-proof-of-concept) i [KNOWN_ISSUES.md](KNOWN_ISSUES.md#rejestr-ryzyk-i-niewiadomych).

**Rozstrzygnięte/zmierzone w P01-A (2026-11-30, `[ZMIERZONE-LOKALNIE]`, jedno urządzenie):** WGC własnego okna 1080p60 przez 10 min: 100% unikalnych klatek; WGC dostarcza duplikaty (do ~2× tempa źródła; 10–20 kl./s dla okna statycznego); `CreateForWindow` zostawia +1 uchwyt/wywołanie; zdarzenie `Closed` nie nadeszło w modelu MTA bez dispatchera; DXGI DD: 100% unikalnych klatek, kursor jako osobne aktualizacje; ponowne tworzenie duplikacji wymaga wcześniejszego zwolnienia starej; semantyka `SystemRelativeTime` — **otwarte** (późniejszy niż zdarzenie). **Nadal otwarte:** gry/pełny ekran wyłączny/anti-cheat (R-04), wpływ na FPS gry (R-08), koszt kopii między adapterami (R-03), przyczyna duplikatów, przyczyna braku `Closed`, zachowanie dla wielu monitorów i zmiany DPI.

## Task 004 — odczyt dokumentacji pierwotnej (D-013) i wnioski (2026-11-30)

Odczytane strony Microsoft Learn (treść traktowana jako dane): `PROCESS_MEMORY_COUNTERS` (pola „current/peak working set size, in bytes”, **brak informacji o atomowości**), `GraphicsCaptureItem.Closed` („zgłaszane, gdy cel został zamknięty”; zdarzenie bywa też zgłaszane przy bezszwowej podmianie okna; brak uwag o wątku), `GraphicsCaptureItem` (klasa agile, `Both`), `Direct3D11CaptureFrame.SystemRelativeTime` („QPC time at which the compositor rendered the frame”, typ `TimeSpan`, epoka niepodana), artykuł screen-capture (`Recreate` odrzuca istniejące klatki; klatki nie wolno trzymać po zwrocie do puli; element może mieć wiele sesji; brak uwag o zamknięciu sesji/poola ani o statycznej zawartości), „Acquiring high-resolution time stamps” (QPC monotoniczny, spójny między procesami i wątkami, częstotliwość stała od startu systemu; ±1 tik = niejednoznaczna kolejność), `IsWindow` (uchwyty są recyklingowane). Wyszukiwanie znanej usterki `Closed`/`CreateForWindow`: **brak wiarygodnego źródła**; WebRTC/OBS używają `Closed` łącznie z kontrolą okna.
Wnioski z PoC (hipotezy zweryfikowane lub obalone): zob. [raport P01-AR](phases/PHASE_01_P01_AR_CAPTURE_RELIABILITY.md) §6–§9.
### Ustalenia z odczytu Task 005 (2026-12-01, `[PRZECZYTANE-PIERWOTNE]`; odczyt wykonał subagent WebFetch, strony odczytane w całości)

| PoC | Źródła pierwotne | Status |
|---|---|---|
| Task 005 (D-022) | Microsoft Learn: [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) (aktualizacja strony 2025-07-16), [Terminating a Process](https://learn.microsoft.com/en-us/windows/win32/procthread/terminating-a-process) (2025-07-16), [Screen capture](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture) (2026-08-27) | **READ 2026-12-01** |

- **Job Objects:** „closing the last job object handle terminates all associated processes and then destroys the job object itself” przy `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; domyślnie procesy potomne tworzone przez `CreateProcess` należą do jobu; przynależność jest trwała („the association cannot be broken”); bez `BREAKAWAY_OK`/`SILENT_BREAKAWAY_OK` dziecko nie ucieknie; `TerminateJobObject` kończy wszystkie procesy jobu (strona nie opisuje szczegółów kodów wyjścia). Strona **nie** mówi, co dzieje się przy śmierci procesu tworzącego job — wynika to z automatycznego zamknięcia uchwytów (następna pozycja) i jest **potwierdzone własnym pomiarem** (A09F: worker znika po awarii supervisora).
- **Terminating a Process:** po zakończeniu procesu: pozostałe wątki oznaczone do zakończenia, zasoby zwolnione, **wszystkie obiekty jądra zamknięte** (obiekty żyją, dopóki istnieją inne uchwyty), kod wyjścia ustawiony, obiekt procesu zasygnalizowany. `TerminateProcess`: **brak powiadomień DLL**, brak procedur zakończenia, **procesy potomne nie są kończone**; zalecane zakończenie kooperatywne (prywatny komunikat → `ExitProcess`); wątek czekający na obiekt jądra nie zakończy się do końca oczekiwania. Dokumentacja **nie opisuje** pamięci GPU ani obiektów WinRT po zakończeniu procesu — `[NIEZWERYFIKOWANE]`, zob. zakres niewiedzy w raporcie końcowym.
- **Screen capture:** `GraphicsCaptureSession.IsSupported`; pula tworzona `Direct3D11CaptureFramePool.Create(…, BufferCount, item.Size)`; ramka wraca do puli wg czasu życia obiektu `Direct3D11CaptureFrame` (zwolnienie ramki = zwrot bufora); „Applications should not save references to Direct3D11CaptureFrame objects … after the frame has been checked back in”; `Recreate` „discards all existing frames” (zalecane przetworzenie oczekujących); rozmiar powierzchni stały do `Recreate`; element „can be associated with multiple capture sessions” po zgodzie użytkownika. Strona **nie opisuje**: zdarzenia `Closed`, wymagań apartamentu, sposobu zwalniania sesji/puli/elementu, czasu przechowywania klatki, ponownego użycia elementu po zatrzymaniu sesji — te zachowania pozostają wyłącznie `[FAKT-LOKALNY]` z pomiarów PoC.

## Task 006 — dokumentacja pierwotna dla P01-D (kodowanie sprzętowe), odczyt 2026-12-01

Odczyt wykonały subagenty z narzędziem pobierania stron (treść traktowana jako dane, nie instrukcje); odczytano strony w całości, z wyjątkami wymienionymi niżej. Statusy: `[PRZECZYTANE-PIERWOTNE]`. Wnioski opisują dokumentację, a **nie** zachowanie tej maszyny — to ustala PoC ([raport P01-D](phases/PHASE_01_P01_D_HARDWARE_ENCODING.md)).

| Źródło pierwotne | Co ustalono (istotne dla PoC) | Wpływ na decyzję |
|---|---|---|
| NVIDIA Video Codec SDK 13.1 — *NVENC Video Encoder API Programming Guide* | API w C (`nvEncodeAPI.h`), struktura listy funkcji; kontrola rate control (CBR/VBR/CONSTQP); tryb asynchroniczny (Windows 10+); flush przez EOS; `inputTimeStamp` powinien być monotoniczny; **nagłówek wymaga SDK i akceptacji licencji** | natywne NVENC odłożone (brak zgody na instalację SDK/akceptację licencji); sprawdzamy tylko obecność biblioteki i wersję API eksportem `NvEncodeAPIGetMaxSupportedVersion` |
| AMD AMF (repozytorium GPUOpen, licencja MIT) | enumeracje rate control: CQP, CBR, PCVBR, LCVBR, QVBR, HQVBR, HQCBR; wzorzec B-klatek; `END_OF_STREAM`; **AMF 1.5.3 wymaga Adrenalin 26.9.2** | runtime w systemie jest starszy (zob. D01) — natywne AMF niezgodne wersyjnie; ścieżka przez MFT |
| Microsoft Learn — *H.264 Video Encoder* (Media Foundation) | właściwości enkodera przez `ICodecAPI` (tryby rate control, `MeanBitRate`, `MaxBitRate`, QP, GOP, liczba B-klatek), wejście NV12 | wybór sterowania rate control przez `ICodecAPI` + odczyt zastosowanych wartości |
| Microsoft Learn — *Asynchronous MFTs* | `MF_TRANSFORM_ASYNC_UNLOCK`; zdarzenia `METransformNeedInput`/`HaveOutput`/`DrainComplete`; `MFT_MESSAGE_SET_D3D_MANAGER` | model sterowania enkodera (pętla zdarzeń bez blokowania) |
| Microsoft Learn — D3D11 Video (`ID3D11VideoContext`, `VideoProcessorBlt`, przestrzenie kolorów) | konwersja formatu i przestrzeni kolorów na GPU procesorem wideo | konwersja BGRA→NV12 bez kopii do CPU |
| FFmpeg — dokumentacja `ffprobe` | opcje `-count_frames`, `-show_entries`, wyjście JSON/CSV | walidacja strumieni (liczba klatek, kodek, wymiary, `pix_fmt`) |

Nie odczytano: strony Microsoft Learn o D3D11 po stronie enkodera MF (adres zwrócił 404), sekcji filtrów `psnr`/`ssim` w dokumentacji FFmpeg (opcje sprawdzono poleceniem `ffmpeg -h filter=psnr`/`ssim` na zainstalowanej wersji — to jest dokumentacja narzędzia, nie strony). Zapis własnych odkryć PoC (m.in. zależność aktywacji MFT od preferencji GPU procesu, brak filtrowania LUID w `MFTEnum2`) jest w [ADR 0009](adr/0009-hardware-encoding-path.md) i w raporcie P01-D, a nie tutaj.


## Task 007 — dokumentacja pierwotna dla P01-G (odtwarzanie), odczyt 2026-12-01

Odczyt wykonały subagenty z narzędziem pobierania stron (treść traktowana jako dane, nie instrukcje). **Pokrycie jest niepełne i jawnie opisane**; wnioski dotyczą dokumentacji, a o zachowaniu tej maszyny rozstrzygają pomiary PoC ([raport P01-G](phases/PHASE_01_P01_G_PLAYBACK.md)).

| Źródło | Co odczytano | Co ustalono / czego nie ustalono |
|---|---|---|
| Microsoft Learn — [Source Reader](https://learn.microsoft.com/en-us/windows/win32/medfound/source-reader) | cała strona | Source Reader ładuje właściwy dekoder i zarządza przepływem; **nie** zarządza zegarem prezentacji i nie synchronizuje wideo z audio; wybór wielu strumieni (`SetStreamSelection`) i D3D/DXVA — **nie opisane na tej stronie** |
| Microsoft Learn — [Supported Media Formats in Media Foundation](https://learn.microsoft.com/en-us/windows/win32/medfound/supported-media-formats-in-media-foundation) | cała strona (aktualizacja 2025-04-15) | natywnie: MP4/M4A/MOV, AVI, ASF, 3GP, ADTS, MP3, WAVE; wideo H.264 (dekoder i koder), H.263, MPEG-4, WMV, MJPEG, DV; audio AAC, MP3, WMA, ADPCM; **MKV/WebM, HEVC, VP9, AV1, Opus, Vorbis, FLAC nie są wymienione**; strona nie mówi o rozszerzeniach — **pomiar**: na tej maszynie MKV/WebM się otwierają, VP9 i AV1 mają dekodery (rozszerzenia systemowe), HEVC nie |
| Microsoft Learn — [IMFSourceReader::SetCurrentPosition](https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-imfsourcereader-setcurrentposition) | cała strona (2025-11-25) | „nie gwarantuje dokładnego seekowania”; przy wideo „zwykle do najbliższej klatki kluczowej przed pozycją”; po seeku aplikacja powinna użyć `ReadSample` i dojść do pozycji (sposób nie opisany); `GUID_NULL` = jednostki 100 ns, `VT_I8`; tryb synchroniczny/asynchroniczny nie opisany |
| `MF_SOURCE_READER_D3D_MANAGER`, „Supporting Direct3D 11 Video Decoding in Media Foundation” | **nie odczytano** (404 / nieznany adres) | zachowanie Source Readera z menedżerem D3D11 i fallback programowy ustalone wyłącznie pomiarem (zmierzone G03) |
| ffmpeg.org — [legal](https://ffmpeg.org/legal.html) | cała strona | LGPL 2.1+ bez `--enable-gpl`/`--enable-nonfree`; GPL gdy użyte części GPL; lista obowiązków dystrybucji (linkowanie dynamiczne, źródła zgodne z binariami, linia `configure`, atrybucja, DLL bez zaciemniania nazw, brak zakazu inżynierii wstecznej); uwagi patentowe (H.264, MPEG-4) — ryzyko komercyjne „You might have a problem here”; libx264 jako biblioteka GPL |
| ffmpeg.org — doxygen `hwcontext_d3d11va.h` | cała strona (2026-11-30) | pula tekstur D3D11 (tablica tekstur dla dekodowania), `av_hwframe_transfer_data` nie wspierane dla formatu `420_OPAQUE`; **brak potwierdzenia** w odczytanym tekście, że klatki są współdzielone z rendererem bez kopii do CPU |
| trac.ffmpeg.org — HWAccelIntro; crates.io `ffmpeg-next`, `ffmpeg-sys-next` | **nieczytelne** (blokada „Access Denied”; strony zwróciły tylko tytuł) | listy API sprzętowych, licencje/wersje/utrzymanie crate'ów — **niezweryfikowane** |
| mpv — nagłówek [client.h](https://github.com/mpv-player/mpv/blob/master/include/mpv/client.h), [Copyright](https://github.com/mpv-player/mpv/blob/master/Copyright), [installation](https://mpv.io/installation/), [manual](https://mpv.io/manual/stable/) | `Copyright` i `installation` w całości; `client.h` w ok. 46%; `manual` częściowo (ok. 60–70% tekstu, luki oznaczone przez agenta) | API klienta na licencji ISC; rdzeń domyślnie GPLv2+, LGPLv2+ przy `-Dgpl=false` (niezalecane dla CLI; sam przełącznik nie tworzy grantu LGPL); binaria Windows wyłącznie nieoficjalne; `--aid` = jedna ścieżka, wiele przez `--lavfi-complex` (`[aid1] [aid2] amix [ao]`), **niezależna głośność per ścieżka nie opisana**; `--hwdec` d3d11va (wymaga `--vo=gpu*` z kontekstem d3d11), `d3d11va-copy` kopiuje do RAM; API renderowania wymaga kontekstu OpenGL (`client.h`); szczegóły `render_d3d11.h` — brak |

Zapis własnych odkryć PoC (m.in. odwrócona kolejność strumieni audio MP4, przesunięcie i rozdzielczość czasów MKV, odroczone niszczenie zasobów D3D11, brak dekodera HEVC) jest w [ADR 0010](adr/0010-playback-backend-poc.md) i w raporcie P01-G.

## Task 008 — dokumentacja pierwotna i źródła (odczyt 2026-12-01)

| Źródło | Odczyt | Ustalenia / ograniczenia |
|---|---|---|
| `ffmpeg.org/download.html`, `ffmpeg.org/legal.html` (subagent, treść jako dane) | w całości | 9.1 wydane 2026-11-20 (źródła z podpisami PGP); binaria Windows tylko od stron trzecich; LGPL: linkowanie dynamiczne, źródła i `configure`, brak GPL/nonfree; **patenty HEVC niezałatwione na stronie** (tylko ogólne zastrzeżenia). `[PRZECZYTANE-PIERWOTNE]` |
| Microsoft Learn „H.265/HEVC video decoder” (MFT) | w całości | Main/Main10, NV12/P010, DXVA D3D11/D3D12; **strona nie mówi o rozszerzeniu płatnym/Store** (tylko `hevcdecoder.dll`, `hevcdecoder_store.dll`); zachowanie na tej maszynie ustalono pomiarem (0 dekoderów HEVC w MFTEnum). `[PRZECZYTANE-PIERWOTNE]` + `[FAKT-LOKALNY]` |
| BtbN FFmpeg-Builds (README, wydanie „latest”, `checksums.sha256`) | README i lista wydania w całości; skrypty budowania **nieprzeczytane** | warianty gpl/lgpl/lgpl-shared/nonfree; **brak podpisu PGP artefaktu**; konfiguracja zweryfikowana lokalnie `ffmpeg -buildconf`. `[PRZECZYTANE-PIERWOTNE]` (README), `[FAKT-LOKALNY]` (konfiguracja) |
| crates.io API (eframe, egui, egui-wgpu, slint, iced, wgpu) | wersje i licencje | eframe/egui 0.38.0 opublikowane 2026-12-01; użyto 0.37.0; Slint 1.19.1 (GPL-3.0 OR Royalty-free-2.0 OR Software-3.0), iced 0.14.0 (MIT). `[FAKT-ŹRÓDŁO]` |
| Źródła `eframe 0.37.0`, `egui 0.37.0`, `egui-wgpu 0.37.0` w rejestrze Cargo | fragmenty czytane lokalnie (`epi.rs`, `panel.rs`, `scroll_area.rs`, `setup.rs`) | `App::ui`, `Panel`, `ScrollArea::show_viewport`, `WGPU_BACKEND`/`WGPU_POWER_PREF`, `request_repaint_after`; API różni się od starszych wersji. `[PRZECZYTANE-PIERWOTNE]` (kod) |
| Microsoft Learn „ReadDirectoryChangesW function (winbase.h)” — https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw (odczytano 2026-12-06, strona w całości) | w całości | bufor tworzony przy **pierwszym** wywołaniu i związany z uchwytem do jego zamknięcia; zmiany **między** wywołaniami są dopisywane do bufora i zwracane następnym wywołaniem; przepełnienie = sukces z 0 bajtów (zawartość bufora odrzucona), `ERROR_NOTIFY_ENUM_DIR` = system nie zapisał wszystkich zmian — w obu przypadkach należy wyliczyć katalog; tryb nakładkowy: `FILE_FLAG_OVERLAPPED`, `OVERLAPPED.hEvent` unikalny, `lpBytesReturned` nieokreślony (liczba bajtów z `GetOverlappedResult`), bufor wyrównany do DWORD; przez sieć bufor > 64 KB → `ERROR_INVALID_PARAMETER`, brak wsparcia → `ERROR_INVALID_FUNCTION`; strona **nie** opisuje czasu życia bufora wywołującego. `[PRZECZYTANE-PIERWOTNE]` (odczyt przez agenta pobierającego strony; adres w zadaniu koordynatora) |
| Microsoft Learn „CancelIoEx function (ioapiset.h)” — https://learn.microsoft.com/en-us/windows/win32/fileio/cancelioex-func (odczytano 2026-12-06, w całości; adres `…/api/ioapiset/nf-ioapiset-cancelioex-func` z zadania zwrócił HTTP 404) | w całości | „Most types of operations can be canceled immediately; other operations can continue toward completion before they are actually canceled”; funkcja **nie czeka** na zakończenie; zakończenie anulowanej operacji poznaje się przez `GetOverlappedResult` (kod `ERROR_OPERATION_ABORTED`, ale operacja mogła też zakończyć się normalnie lub innym błędem); `ERROR_NOT_FOUND` gdy brak żądania do anulowania; **aplikacja nie może zwolnić ani użyć ponownie `OVERLAPPED` anulowanych operacji, dopóki się nie zakończą**; strona nie mówi o buforze danych. Wniosek: `Armed::drop` czeka na zakończenie (zdarzenie `OVERLAPPED`, ≤ 5 s; semantyka zdarzenia `[WIEDZA-WŁASNA]`, sprawdzona testem 60 cykli) i przy braku potwierdzenia nie zwalnia struktur. `[PRZECZYTANE-PIERWOTNE]` |
| docs.rs `wgpu` / `wgpu-hal` dx12 | `wgpu` odczytane; **`wgpu-hal` dx12: HTTP 404** | API importu tekstury D3D11 do wgpu **niezweryfikowane** (zero-copy nie podjęte); Slint ListView, iced lazy/shader — **niezweryfikowane**. `[NIEZWERYFIKOWANE]` |
| Slint `LicenseRef-Slint-Royalty-free-2.0` | **nieprzeczytane** | warunki licencji nieznane; wymaga lektury i zgody przed użyciem |

## Task 009 — analiza funkcjonalna SteelSeries GG Moments (publiczne źródła) i SQLite (2026-12-02)

### Metoda i granice wiarygodności (przeczytaj najpierw)

- Analiza oparta **wyłącznie na wynikach wyszukiwania ograniczonego do domen steelseries.com** (trzy zapytania; każdy wynik to streszczenie wygenerowane z fragmentów stron). **Same strony nie zostały odczytane w całości** — status: `[STRESZCZENIE-WYSZUKIWARKI]`, nie `[PRZECZYTANE-PIERWOTNE]`. Wynik wyszukiwania sam zastrzega, że część materiałów ma kilka lat i że bieżące menu mogą się różnić.
- **Nie** otwierano lokalnej instalacji ani katalogów SteelSeries, **nie** czytano prywatnych klipów, **nie** kopiowano kodu, wyglądu ani zasobów. Brak wzmianki o funkcji w tych źródłach **nie oznacza**, że funkcja nie istnieje.
- Źródła (adresy z wyników): <https://steelseries.com/gg/moments> · <https://steelseries.com/press/79-steelseries-launches-moments> · <https://steelseries.com/blog/how-to-clip-share-game-plays-moments-506> · <https://steelseries.com/blog/how-make-gaming-montages-using-moments-453> · <https://steelseries.com/blog/montage-video-editing-of-your-gaming-clips-with-moments> · <https://support.steelseries.com/hc/en-us/articles/24542109368973-Moments-FAQ> · <https://support.steelseries.com/hc/en-us/articles/38840490424205-I-can-t-find-my-moments-clips> · <https://support.steelseries.com/hc/en-us/articles/38840631399053-When-I-open-my-clips-there-is-no-sound> · <https://techblog.steelseries.com/2024/05/30/GG-notes-63.0.0.html> · <https://techblog.steelseries.com/2023/05/03/GG-notes-37.0.0.html>.

### Co wynika ze streszczeń (obszar → obserwacja → wniosek dla MomentForge)

| Obszar | Obserwacja ze streszczeń | Wniosek / decyzja w Phase 02-A |
|---|---|---|
| Organizacja biblioteki | galeria klipów; przełączanie widoku „wszystkie” / pogrupowane według gry; klipy w lokalnym folderze tworzonym przez aplikację (nie są związane z kontem) | model „foldery biblioteki” + widok „wszystkie” + filtr gry (w tym „bez gry”); pliki pozostają tam, gdzie są |
| Sortowanie | najnowsze/najstarsze z listy rozwijanej; według gry lub tagu | sortowanie: data, nazwa, rozmiar, długość (+ kierunek); tagi odłożone (model przygotowany do rozszerzenia) |
| Filtrowanie | filtr według gry; w 2021 filtry „Trimmed”/„Shared”; w 2023 pasek filtrów z wieloma kategoriami i zaznaczaniem wielu klipów | filtry: gra, folder, wyszukiwanie tekstu, minimalny rozmiar; „Trimmed/Shared” zależą od edytora/eksportu (jeszcze nie istnieją); wielokrotny wybór — później |
| Ulubione | oznaczanie gwiazdką | pole `favorite` w danych użytkownika (backend gotowy; UI minimalne) |
| Metadane w UI | z streszczeń nie wynika pełna lista; nazwa, gra, data, czas trwania są typowe | pokazujemy to, co rzeczywiście odczytano: nazwa, folder, data, rozmiar, długość, rozdzielczość, kodek, kontener, liczba ścieżek audio, stan metadanych; brak wartości = brak (nie zgadujemy) |
| Otwieranie klipu | klik otwiera odtwarzacz/edytor w aplikacji; „Open File Location” z menu klipu | odtwarzacz w ograniczonym zakresie H.264 (bez dźwięku w tej fazie), jawny komunikat dla nieobsługiwanych; „pokaż w Eksploratorze” nie zaimplementowane |
| Edycja | przycinanie w aplikacji, zapis jako nowy plik w pełnej jakości, edycja niedestrukcyjna z możliwością powrotu do oryginału; tekst, GIF-y, napisy, efekty; montaż do 50 klipów | zgodne z zasadą MomentForge „oryginał nigdy nie jest nadpisywany”; poza zakresem Task 009 (edytor w przyszłej fazie); model danych ma przewidziane wiele zakresów czasowych |
| Eksport/udostępnianie | eksport i zmiana nazwy; przyciski udostępniania do serwisów zewnętrznych; wzmianka, że klipy w folderze aplikacji do oglądania poza nią trzeba najpierw wyeksportować | MomentForge: lokalnie, bez kont i chmury (CLAUDE.md); eksport — przyszła faza (Export Engine) |
| Trwałość | wsparcie zaleca kopię folderu przed ponowną instalacją GG, bo klipy mogą zginąć | lekcja projektowa: **indeks to osobna baza; usunięcie folderu z indeksu nie usuwa plików; baza poza katalogiem nagrań**; deinstalacja aplikacji nie może kasować klipów |
| Dźwięk | osobny artykuł wsparcia „brak dźwięku po otwarciu klipu” — sugeruje problemy ze ścieżkami audio | potwierdza wagę jawnej tożsamości ścieżek audio (`TrackIdentity`) przed edycją/eksportem |

### Wniosek

Minimalny zakres biblioteki Phase 02-A (foldery → indeks → metadane → lista/siatka → sortowanie/filtrowanie → otwarcie klipu) odpowiada podstawowemu przepływowi opisanemu w publicznych materiałach; nie kopiujemy rozwiązań wizualnych. Funkcje, których **nie** potwierdzono ani nie wykluczono w tych streszczeniach (np. dokładna lista pól metadanych, skróty klawiszowe, wielokrotny wybór), pozostają do ewentualnej weryfikacji w osobnym zadaniu po zgodzie właściciela na analizę lokalnej instalacji.

### SQLite i rusqlite (do ADR 0013)

- `rusqlite 0.43.0` — wersja z `Cargo.lock`/`cargo metadata --locked` (licencja MIT), `libsqlite3-sys 0.40.0` (MIT); sam SQLite w domenie publicznej. Funkcja `bundled` kompiluje amalgamację SQLite w buildzie (kompilator C przez `cc`), więc nie ma DLL do dystrybucji. Ocena wpływu na kompilację: pierwszy build release crate'a `library` ≈ 35 s na tej maszynie (pomiar z Task 009, nie benchmark). Dokumentacja WAL/`busy_timeout` — wiedza z dokumentacji SQLite; **nie czytano jej ponownie w tej sesji**: zachowania zweryfikowano testami (`crates/library/tests/storage.rs`).

## Task 010 — kompatybilność z rzeczywistą biblioteką GG Moments (analiza metadanych, 2026-12-02)

### Strony wsparcia SteelSeries (część E) — BLOCKED

Dwie wskazane strony wsparcia — „I can't find my Moments clips” (<https://support.steelseries.com/hc/en-us/articles/38840490424205-I-can-t-find-my-moments-clips>) i „When I open my clips there is no sound” (<https://support.steelseries.com/hc/en-us/articles/38840631399053-When-I-open-my-clips-there-is-no-sound>) — **nie zostały odczytane**: pobranie przez agenta WWW zwróciło HTTP 403 dla obu (serwis odrzuca automatyczne klienty). Nie ponawiano pobrań i nie szukano obejść. Status: `[BLOCKED]`; wnioski z Task 009 (streszczenia wyszukiwarki) pozostają jedynym źródłem o tych artykułach i nie zyskały nowego potwierdzenia. Nie wyciągamy z tych stron żadnych wniosków poza tym, co już zapisano.

### Analiza lokalna: 5 klipów (LIB-27), wyłącznie odczyt

**Zakres i zgoda:** właściciel zezwolił (Task 010) na wylistowanie nazw plików, podfolderów, rozszerzeń i rozmiarów w katalogu własnej biblioteki GG Moments oraz na samodzielny wybór 5 reprezentatywnych klipów do analizy **metadanych**; tylko odczyt, bez modyfikowania, kopiowania, przenoszenia, usuwania, dekodowania obrazu i odtwarzania dźwięku, bez indeksowania całej biblioteki. Listing: 127 plików. Wybrano 5 klipów z różnych gier, okresów i rozmiarów (31 MB – 1,12 GB; 22,9 s – 302 s). Odczyt: `mf-libtool probe-files` (nagłówki pudełek MP4 i tablice metadanych przez `media_core::probe`; czas odczytu jednego klipu 0,26–0,61 ms; łącznie 0,08 s). Sprawdzono po analizie i po finalnych pomiarach, że rozmiar i data modyfikacji tych 5 plików są niezmienione (LIB-26). **Nazwy plików, ścieżki, nazwy gier i surowe wyniki nie są publikowane** — wynik surowy leży lokalnie w `perf-results/` (poza Git); poniżej wyłącznie zanonimizowane wyniki techniczne.

| Cecha (5/5 klipów, o ile nie zapisano inaczej) | Obserwacja |
|---|---|
| Kontener | MP4; kolejność pudełek najwyższego poziomu `ftyp` → `free` → `mdat` → **`moov` na końcu pliku** (brak „fast start”): do opisu klipu potrzebny jest odczyt końca pliku (parser to robi bez czytania `mdat`); `moov` 53 KB – 619 KB (rośnie z długością klipu) |
| Wideo | jedna ścieżka H.264, 1920×1080, nominalnie 30 lub 60 kl./s, stała liczba klatek (CFR) |
| Audio | **trzy ścieżki AAC stereo 48 kHz**, identyfikatory ścieżek 2, 3, 4, każda z nazwą odczytaną przez sondę: „Game”, „Chat”, „Mic”; język nieokreślony (`und`); parser przypisał tożsamość po identyfikatorze (brak niejednoznaczności) |
| Data nagrania | **brak daty w kontenerze** (sonda nie znalazła daty nagrania: `recorded_in_container = false`); data pochodzi wyłącznie z nazwy pliku (wzorzec: gra, data, godzina; przycięte klipy z sufiksem) i z czasu modyfikacji pliku |
| Metadane własne | w `moov/udta/meta` klipy mają blok w stylu QuickTime (`mdta`) z kluczami `STEELSERIES_META0000` … `STEELSERIES_META0005` oraz `encoder`; **wartości nie były odczytywane ani zapisywane** (poza zakresem zgody: analiza nazw kluczy); ich znaczenie jest nieznane |
| Czas trwania | wyznaczony przez sondę (stan metadanych `Complete` we wszystkich 5 klipach) |

**Wnioski i wymagania zgodności dla MomentForge** (do REQUIREMENTS/backlogu; nic z tego nie zostało zaimplementowane w Task 010):

1. **Data klipu:** gdy kontener jej nie ma, używać daty z nazwy pliku (jeśli rozpoznana) albo czasu modyfikacji; zawsze oznaczać źródło daty (`recorded_ms` ≠ `modified_ms` już rozdzielone w modelu).
2. **Gra:** nazwa gry występuje w nazwie pliku GG; w listingu część przyciętych klipów nie ma prefiksu gry, więc gra z nazwy pliku to heurystyka, nie źródło prawdy (użytkownik może ją ustawić — dane użytkownika przeżywają, schemat v2).
3. **Ścieżki audio:** trzy nazwane ścieżki (Game/Chat/Mic) to normalny przypadek, nie wyjątek — edytor i eksport muszą zachować nazwy i kolejność oraz nie zakładać jednej ścieżki; brak sztucznego limitu ścieżek (zasada projektu) potwierdza się w danych rzeczywistych.
4. **`moov` na końcu:** odtwarzacz i miniatury muszą czytać koniec pliku; sonda to obsługuje (0,26–0,61 ms na klip z lokalnego dysku), ale **dla dysków sieciowych/wolnych** koszt losowego odczytu na końcu pliku rośnie — do obserwacji.
5. **Klucze `STEELSERIES_META*`:** nie interpretować bez dokumentacji; w razie potrzeby zachować je przy eksporcie/kopiowaniu klipu (edycja niedestrukcyjna: oryginał nietknięty).
6. **Otwieranie klipu GG w odtwarzaczu MomentForge: `NOT RUN`** (zgoda nie obejmowała dekodowania obrazu ani odtwarzania dźwięku); zgodność dekodowania H.264 1080p z tymi plikami wynika wyłącznie z podobieństwa parametrów do klipów testowych, nie z próby.

**Nierozstrzygnięte:** znaczenie wartości `STEELSERIES_META*` (nie czytane); czy inne wersje GG zapisywały datę w kontenerze (próbka to tylko 5 klipów); zachowanie przy klipach HEVC/AV1 (nie występują w próbce).

## Task 011 — klucze `STEELSERIES_META*`: badanie publicznych źródeł (2026-12-02)

**Potwierdzone (źródła publiczne):** strona produktu SteelSeries Moments opisuje przeglądanie klipów z nazwą gry i metadanymi, sortowanie po grze lub tagu, eksport, zmianę nazwy oraz pobranie surowego pliku; dla wybranych gier znaczniki zdarzeń na osi czasu wiążą się z GameSense. **Potwierdzone (własny, wcześniejszy odczyt struktury, Task 010):** klucze `STEELSERIES_META0000…0005` w `moov/udta/meta` w stylu `mdta`.

**Niepotwierdzone:** dwa wyszukiwania (standardowe i rozszerzone) nie znalazły publicznej dokumentacji ani analizy formatu kluczy `STEELSERIES_META*` ani sposobu, w jaki GG zapisuje grę/zdarzenia w pliku. Znaczenie i format wartości pozostają **hipotezą** (np. gra, znaczniki zdarzeń, wersja) — **bez dowodu**.

**Decyzja robocza:** wartości nadal nie są czytane ani interpretowane (poza zakresem zgód); aplikacja nie może od nich zależeć. Przy przyszłym eksporcie/kopiowaniu zachować blok metadanych bez zmian (edycja niedestrukcyjna). Jeśli właściciel zechce, kolejne zadanie może — za osobną zgodą — odczytać wartości z 1–2 klipów wyłącznie lokalnie i zapisać zanonimizowaną strukturę (bez treści prywatnych); wpis w FEATURE_BACKLOG (F-GG-META).

## Task 012 — wnioski badawcze (2026-12-02)

* **Media Foundation vs FFmpeg jako źródło PTS:** na klipie H.264 z B-klatkami i `start_pts` ≠ 0 oba odczyty różnią się o jedno tyknięcie `time_base` (≈ 65 µs); dla edytora potrzebna decyzja o referencji (L-71). Na pozostałych klipach (CFR/VFR/offset/open-GOP, syntetycznych i rzeczywistych) zgodność dokładna.
* **Seek po `SetCurrentPosition` w MF** ląduje blisko lub po celu (przy plikach z przesunięciem startu — po); wymagany jest powrót do wcześniejszej klatki kluczowej i preroll; w open-GOP po `Fast` zdarzała się błędna klatka (stan dekodera) — 2,5 s preroll jako zmierzona heurystyka.
* **FFmpeg n8.1.3 LGPL + D3D11VA przez własne FFI** jest wykonalny bez generatora wiązań (offsety z nagłówków + test krzyżowy z `ffprobe`); sprzętowe dekodowanie dowodzone licznikiem silnika wideo procesu, nie utworzeniem urządzenia. Ładowanie/zwalnianie DLL przecieka uchwyty (L-69). CVE-2026-64831 (dekoder Vulkan HEVC, 8.0–8.1.2) nie dotyczy wariantu; poprawka w n8.1.3 niezweryfikowana.
* **Cisza w klipach GG** to cisza zapisana w plikach (potwierdzona niezależnym dekoderem), nie usterka odtwarzacza.

## Task 015 — źródła referencyjne dla wykrywania gier, źródeł przechwytywania i dziennika zmian (2026-12-05; **NIE CZYTANE w Task 015**)

Wskazane przez koordynatora jako materiał do badania **przed** implementacją Phase 06+ (ADR 0039). W Task 015 nie pobierano ani nie czytano ich treści; nic z nich nie zostało zweryfikowane ani zaimplementowane. Adresy wpisano z pamięci jako punkt startowy — **przed użyciem sprawdzić ich aktualność i treść**; pozycje bez adresu należy odnaleźć.

| Źródło | Do czego | Status |
|---|---|---|
| Playnite (otwarty menedżer biblioteki gier, github.com/JosefNemec/Playnite) | jak adaptery launcherów odnajdują i identyfikują gry; ręczne dodawanie | do zbadania |
| Everyfind, goz, Anything (narzędzia szybkiego wyszukiwania plików; adresy do odszukania) | koszt, uprawnienia i sposób indeksowania NTFS; czy jakakolwiek ścieżka nie wymaga administratora | do zbadania |
| Steam — FAQ / dokumentacja lokalnych manifestów bibliotek (adres do odszukania) | gdzie leżą biblioteki Steam i manifesty `appmanifest` na wielu dyskach | do zbadania, **format sprawdzić na rzeczywistej instalacji** |
| `SetWinEventHook` (Microsoft Learn: learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwineventhook) | zdarzenia okien (utworzenie, fokus) bez odpytywania | do zbadania |
| Windows Graphics Capture (Microsoft Learn: learn.microsoft.com/windows/uwp/audio-video-camera/screen-capture) | wybór okna/monitora, ograniczenia prywatności i ochrony treści | do zbadania |
| Dziennik USN / `FSCTL_ENUM_USN_DATA` (Microsoft Learn: learn.microsoft.com/windows/win32/fileio/change-journals) | opcjonalne szybkie indeksowanie NTFS; uprawnienia, koszt | do zbadania |

Reguły przyszłej implementacji: [ADR 0039](adr/0039-game-discovery-and-source-selection-plan.md); wymagania: [REQUIREMENTS.md §U](REQUIREMENTS.md).

## Task 025 (2026-12-08) — rozliczenie REQ-GDI-07 dla zakresu Game Discovery (silnik wykrywania, bez nagrywania)

**Co zrobiono:** formaty lokalnych manifestów sprawdzono **empirycznie na rzeczywistej instalacji** tej maszyny (nie z pamięci i nie z dokumentacji): Steam — `steamapps\libraryfolders.vdf` (kilka bibliotek na różnych dyskach) i `steamapps\appmanifest_<id>.acf` (`appid`, `name`, `installdir`; folder gry w `<biblioteka>\steamapps\common\<installdir>`); Epic Games — `ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item` (JSON: `DisplayName`, `InstallLocation`, `LaunchExecutable`, `AppName`, `AppCategories`, `bIsIncompleteInstall`). Wynik odczytu i liczby: [raport Task 025](phases/GAME_DISCOVERY.md) §6 (bez nazw gier i ścieżek — dane prywatne).

**Czego NIE zrobiono (pozostaje otwarte, REQ-GDI-07 niezamknięte w całości):** nie przeczytano w całości źródeł z tabeli Task 015 (Playnite, Everyfind, goz, Anything, dokumentacja Steam, strona `SetWinEventHook`, Windows Graphics Capture, dziennik USN). Wnioski poniżej to `[WIEDZA-WŁASNA]` i **pomiar własnego kosztu**, nie lektura źródeł.

| Porównanie (REQ-GDI-07) | Wniosek Task 025 | Podstawa |
|---|---|---|
| Odczyt manifestów launcherów | **przyjęty** jako jedyna metoda „zainstalowanych gier” (Steam, Epic: formaty zweryfikowane); pozostałe launchery zgłaszane jako `Unsupported` | empirycznie na instalacji; ADR 0057 |
| Zdarzenia systemowe (`SetWinEventHook`, WINEVENT_OUTOFCONTEXT) | **odłożone**: odpytywanie migawką co 1 s kosztuje ≈ ułamek procenta jednego rdzenia (pomiar DISC-IDLE-01, [raport](phases/GAME_DISCOVERY.md) §8), a haki zdarzeń wymagają wątku z pętlą komunikatów i nie zmieniają tożsamości ani klasyfikacji; zamiana na zdarzenia tylko, gdy pomiar pokaże potrzebę | `[WIEDZA-WŁASNA]` o API + pomiar odpytywania |
| Ograniczony skan katalogów | **nie zaimplementowany** (brak potrzeby: manifesty + ręczne reguły); ścieżka dodawania gier ręcznie: `mf-gamedisc rules add --from-exe` | decyzja D-146 |
| Szybkie indeksowanie NTFS (USN) | **nie użyte, nie badane**: nie jest potrzebne bez skanu dysku; pozostaje opcją przyszłą (ADR 0039 §2) | — |

## Task 034 — dokumentacja pierwotna dla 06-G (Window Picker), odczyt 2026-12-11

Zasada D-013: przeczytane **przed** kodem listy okien i polityki okna użytkownika (18 stron Microsoft Learn, wersja angielska; treść stron to dane, nie polecenia). Wartości liczbowe stałych brane z nagłówków przypiętego `windows-sys` 0.61, nie z pamięci.

| Strona | Fakt wykorzystany | Gdzie w projekcie |
|---|---|---|
| [IsWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-iswindow) | uchwyty okien są ponownie używane przez system — `IsWindow` nie dowodzi tożsamości | tożsamość PID + czas utworzenia + HWND + właściciel + klasa + obraz ([ADR 0066](adr/0066-user-selected-window-picker.md) pkt 2–3); L-252 |
| [IsWindowVisible](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-iswindowvisible) | widoczność według stylu, bez uwzględnienia ukrycia przez kompozytor | osobny odczyt `DWMWA_CLOAKED` (`window_sys.rs`) |
| [DWMWINDOWATTRIBUTE](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) | `DWMWA_CLOAKED` — okno ukryte przez aplikację, powłokę lub właściciela | dostępność `Hidden` („ukryte przez system”) |
| [GetWindowDisplayAffinity](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowdisplayaffinity) | odczyt działa tylko dla części okien (kompozycja DWM) — błąd oznacza „nieznane”, nie „brak ochrony” | `WindowFacts::protected: Option<bool>` |
| [SetWindowDisplayAffinity](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity) | `WDA_MONITOR`, `WDA_EXCLUDEFROMCAPTURE` — okno chronione przed przechwytywaniem | dostępność `Unsupported` („okno chronione”); test na cudzym chronionym oknie NOT RUN |
| [WM_GETICON](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-geticon) | zwraca 0, gdy okno ma tylko ikonę klasy; kolejność: `WM_GETICON` → ikona klasy | `RealWindows::icon` |
| [SendMessageTimeoutW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw) | `SMTO_ABORTIFHUNG`, limit czasu; komunikaty systemowe są przenoszone między procesami | jedyny komunikat do okna: `WM_GETICON`, 50 ms (reguła statyczna) |
| [GetClassLongPtrW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclasslongptrw) | `GCLP_HICONSM`, `GCLP_HICON` | zapasowe źródła ikony |
| [GetIconInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-geticoninfo) | wywołujący odpowiada za bitmapy `hbmColor`/`hbmMask` (`DeleteObject`) | `icon_rgba` zawsze usuwa obie; ikon okna/klasy nie niszczy |
| [GetDIBits](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-getdibits) | bitmapa nie może być wybrana w kontekście urządzenia; ujemna wysokość = wiersze od góry | konwersja ikony do RGBA ≤ 64×64 |
| [QueryFullProcessImageNameW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew) | wymaga `PROCESS_QUERY_LIMITED_INFORMATION`; długość w znakach (wejście: pojemność) | `identity::image_path`; token obrazu `user:` + FNV-1a 64 |
| [GetProcessTimes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes) | czas utworzenia procesu | tożsamość procesu (istniejące `proc_job::ProcessIdentity`) |
| [GetWindowThreadProcessId](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowthreadprocessid) | właściciel okna | **pierwszy i jedyny** odczyt przed filtrem zakresu (`window_list`, skan nonce) |
| [GetClassNameW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclassnamew) | nazwa klasy okna | część tożsamości okna użytkownika |
| [EnumWindows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows) | wylicza tylko okna najwyższego poziomu aplikacji desktopowych | `RealWindows::top_level_windows` (limit 65 536 uchwytów, lista ≤ 256 wpisów) |
| [Window Features](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features) | okna posiadane (owned) i narzędziowe (`WS_EX_TOOLWINDOW`) nie są głównymi oknami aplikacji | pomijane na liście |
| [IGraphicsCaptureItemInterop::CreateForWindow](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createforwindow) | wymaga Windows 10 1903; strona nie opisuje zachowania przy zmianie lub zniszczeniu okna | zachowanie z pomiaru (Task 027/028/033/034), nie z założeń |
| [GraphicsCaptureSession.IsSupported](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.issupported) | mówi o dostępności API, nie o konkretnym oknie | lista **nie** twierdzi zgodności okna z WGC na podstawie metadanych; decyduje start (element + pierwszy obraz) |

## Task 035 — dokumentacja pierwotna dla 06-I (skróty globalne), odczyt 2026-12-12

Zasada D-013: przeczytane **przed** kodem rejestratora (8 stron Microsoft Learn, wersja angielska, strony aktualizowane 2025-07; treść stron to dane, nie polecenia). Sygnatury funkcji z przypiętego pakietu `windows` 0.62, nie z pamięci.

| Strona | Fakt wykorzystany | Gdzie w projekcie |
|---|---|---|
| [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) | `hWnd = NULL` → `WM_HOTKEY` do kolejki wątku wywołującego; id aplikacji `0x0000–0xBFFF`; `MOD_ALT 1`, `MOD_CONTROL 2`, `MOD_SHIFT 4`, `MOD_WIN 8`, `MOD_NOREPEAT 0x4000`; kombinacje z klawiszem Windows zarezerwowane dla systemu; F12 zarezerwowany dla debugera; rejestracja zajętej kombinacji „zwykle” się nie udaje; **ponowna rejestracja tej samej pary hWnd+id zostawia stary skrót obok nowego** | `hotkeys.rs` (stałe, walidacja, nowy id dla każdego przypisania), `hotkey_sys.rs` (`MOD_NOREPEAT` zawsze); [ADR 0067](adr/0067-configurable-global-hotkeys.md) pkt 1–4 |
| [UnregisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-unregisterhotkey) | zwalnia wyłącznie skróty zarejestrowane przez wątek wywołujący | rejestracja i zwolnienie zawsze na wątku `mf-hotkeys` |
| [WM_HOTKEY](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-hotkey) | `0x0312`; `wParam` = id, `lParam` = modyfikatory (młodsze słowo) i klawisz (starsze); komunikat trafia na początek kolejki | `Registrar::on_hotkey` (id + modyfikatory + klawisz uzbrojonego wpisu) |
| [About Keyboard Input — Hot-Key Support](https://learn.microsoft.com/en-us/windows/win32/inputdev/about-keyboard-input) | naciśnięcie zarejestrowanej kombinacji umieszcza `WM_HOTKEY` w kolejce wątku, który ją zarejestrował (z pominięciem innych komunikatów); każdy skrót wątku ma unikalny id; przed zakończeniem aplikacja powinna wywołać `UnregisterHotKey`; zwykłe komunikaty klawiatury trafiają do wątku okna z fokusem — mechanizm skrótu nie daje dostępu do innych klawiszy; strona **nie** opisuje dostarczania przy fokusie innej aplikacji | uzasadnienie REQ-HKY-07 (bez haka); zwolnienie przy zamknięciu; zachowanie przy fokusie innej aplikacji — NOT RUN (L-259) |
| [GetMessageW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getmessagew) | 0 = `WM_QUIT`, −1 = błąd; `hWnd = NULL` pobiera komunikaty okien i wątku | pętla wątku rejestratora (−1 → stan błędu, zwolnienie, koniec wątku) |
| [PeekMessageW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-peekmessagew) | `PM_NOREMOVE` nie zmienia kolejki | utworzenie kolejki wątku przed sygnałem gotowości |
| [PostThreadMessageW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-postthreadmessagew) | wątek docelowy musi mieć kolejkę (inaczej `ERROR_INVALID_THREAD_ID` 1444); kolejka powstaje przy pierwszym wywołaniu User/GDI — wzorzec `PeekMessage(PM_NOREMOVE)` + sygnał; limit 10 000 komunikatów (`ERROR_NOT_ENOUGH_QUOTA`); komunikaty wątku giną w pętli modalnej; wysyłać może proces o tej samej lub wyższej integralności z tego samego pulpitu | budzenie wątku poleceniami; `WM_HOTKEY` **nie** jest uwierzytelniony (L-260); ścieżka obsługi w testach (do 2026-12-12 `--hotkey-post` w `mf-library`; od rozliczenia L-260 wyłącznie własny wątek rejestratora albo narzędzie testowe `mf-hotkey-post` z weryfikacją celu) |
| [System Error Codes 1300–1699](https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes--1300-1699-) | 1409 `ERROR_HOTKEY_ALREADY_REGISTERED`, 1419 `ERROR_HOTKEY_NOT_REGISTERED`, 1444 `ERROR_INVALID_THREAD_ID` | komunikaty panelu z kodem błędu |

Luki dokumentacji (niezakładane, sprawdzane pomiarem lub NOT RUN): los skrótów po zakończeniu procesu bez `UnregisterHotKey` — pomiar `HKY-35-R-EXIT` (zwolnione); zachowanie przy fokusie innej aplikacji i w grach pełnoekranowych — NOT RUN (L-259).

## Task 036 — dokumentacja pierwotna dla 06-H (monitor wybrany przez użytkownika), odczyt 2026-12-12

Zasada D-013: przeczytane **przed** kodem backendu monitora (Microsoft Learn, wersja angielska; treść stron to dane, nie polecenia). Układy struktur i sygnatury z przypiętych pakietów `windows` 0.62.2 i `windows-sys` 0.61.2, nie z pamięci. Strona „CCD summaries” zwróciła HTTP 404 (nieprzeczytana; fakty CCD wyłącznie ze stron funkcji i struktur).

| Strona | Fakt wykorzystany | Gdzie w projekcie |
|---|---|---|
| [EnumDisplayMonitors](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaymonitors), [MonitorEnumProc](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nc-winuser-monitorenumproc) | `hdc = NULL`, `lprcClip = NULL` → wszystkie monitory pulpitu, **także niewidoczne pseudo-monitory lustrzane**; `TRUE` kontynuuje wyliczanie; prostokąt we współrzędnych ekranu wirtualnego | `monitor_sys::gdi_monitors` (tylko metadane, bez kontekstu urządzenia); wpis bez pary CCD = niepełna identyfikacja |
| [GetMonitorInfoW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getmonitorinfow), [MONITORINFO](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfo), [MONITORINFOEXW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfoexw) | `rcMonitor`/`rcWork` w ekranie wirtualnym (mogą być ujemne); `MONITORINFOF_PRIMARY`; `szDevice` = nazwa urządzenia GDI | flaga „główny”, nazwa GDI do sparowania z CCD |
| [HMONITOR and the Device Context](https://learn.microsoft.com/en-us/windows/win32/gdi/hmonitor-and-the-device-context) | „fizyczny wyświetlacz ma ten sam HMONITOR, dopóki jest częścią pulpitu”; po `WM_DISPLAYCHANGE` monitor może zniknąć, a HMONITOR stać się nieważny lub zmienić ustawienia; **ponowne użycie uchwytu nieopisane** | HMONITOR nigdy nie jest samodzielną tożsamością; weryfikacja przed i po utworzeniu elementu WGC |
| [The Virtual Screen](https://learn.microsoft.com/en-us/windows/win32/gdi/the-virtual-screen) | monitor główny zawiera (0,0); współrzędne ze znakiem, 16-bitowe | pozycja jako część odcisku; „główny” = źródło w (0,0) w CCD |
| [EnumDisplayDevicesW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaydevicesw), [DISPLAY_DEVICEW](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-display_devicew) | `EDD_GET_DEVICE_INTERFACE_NAME`; opis pola `DeviceID` niespójny między stronami | **nieużywane** (sprzeczna dokumentacja; zastąpione CCD) |
| [EnumDisplaySettingsExW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaysettingsexw) | `ENUM_CURRENT_SETTINGS`: częstotliwość, orientacja (DMDO_* przeciwnie do ruchu wskazówek), pozycja; piksele fizyczne | nieużywane (te same dane z CCD w jednym wywołaniu) |
| [GetDpiForMonitor](https://learn.microsoft.com/en-us/windows/win32/api/shellscalingapi/nf-shellscalingapi-getdpiformonitor) | Windows 8.1+, Shcore; wynik zależy od świadomości DPI procesu | DPI tylko do opisu na liście, poza tożsamością |
| [High DPI Desktop Application Development](https://learn.microsoft.com/en-us/windows/win32/hidpi/high-dpi-desktop-application-development-on-windows) | świadomości DPI procesu nie można zmienić po inicjalizacji; API wywołane z wątku nieświadomego DPI mogą być wirtualizowane; **które API monitorów są wirtualizowane — nieopisane** | geometria w tożsamości wyłącznie z CCD (strona QueryDisplayConfig: bez wirtualizacji DPI), nie z `rcMonitor` |
| [WM_DISPLAYCHANGE](https://learn.microsoft.com/en-us/windows/win32/gdi/wm-displaychange) | wysyłany do okien najwyższego poziomu po zmianie rozdzielczości | cykl życia: zmiana = ponowna weryfikacja; worker bez okna używa okresowej sondy topologii |
| [IDXGIAdapter::EnumOutputs](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiadapter-enumoutputs), [DXGI_OUTPUT_DESC](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/ns-dxgi-dxgi_output_desc) | indeks 0 = wyjście główne; `DeviceName`, `DesktopCoordinates`, `AttachedToDesktop`, `Rotation`, `Monitor` (HMONITOR); trwałość `AdapterLuid` nieopisana | nieużywane w produkcie (DXGI Desktop Duplication pozostaje w `poc/`; WGC wybrane) |
| [IGraphicsCaptureItemInterop::CreateForMonitor](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createformonitor) | `(HMONITOR, riid)`, Windows 10 1903+; **kody błędów i zachowanie dla nieaktualnego uchwytu nieopisane** | `wgc::WgcFeed::open_monitor` — za blokadą, po weryfikacji, z ponowną weryfikacją po utworzeniu |
| [GraphicsCaptureItem](https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscaptureitem) | `Closed`, `Size`; **semantyka dla monitora (odłączenie, zmiana rozdzielczości, blokada) i jednostki `Size` nieopisane** | `Closed` = źródło utracone; rozmiar porównywany z trybem CCD |
| [QueryDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig) | `QDC_ONLY_ACTIVE_PATHS`; identyfikator topologii tylko z `QDC_DATABASE_CURRENT`; pętla przy `ERROR_INSUFFICIENT_BUFFER`; `ERROR_ACCESS_DENIED` bez dostępu do konsoli/pulpitu; bez wirtualizacji DPI; indeksy trybów ważne tylko z tablicami tego samego wywołania | `monitor_sys::ccd_paths` (ograniczona liczba prób i rozmiar tablic) |
| [DISPLAYCONFIG_PATH_INFO](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_info), […_SOURCE_INFO](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_source_info), […_TARGET_INFO](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_target_info), [DISPLAYCONFIG_SOURCE_MODE](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_source_mode) | źródło {adapterId, id}; cel {adapterId, id, outputTechnology, rotation, refreshRate (ułamek), `targetAvailable` — aktywna ścieżka może mieć odłączony monitor}; `DISPLAYCONFIG_PATH_ACTIVE`; tryb źródła: szerokość, wysokość, pozycja | źródło logiczne i cel fizyczny w modelu tożsamości; kilka celów jednego źródła = klonowanie |
| [DisplayConfigGetDeviceInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-displayconfiggetdeviceinfo), [DISPLAYCONFIG_SOURCE_DEVICE_NAME](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_source_device_name), [DISPLAYCONFIG_TARGET_DEVICE_NAME](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_target_device_name) | `viewGdiDeviceName` (`\\.\DISPLAYn`); `monitorFriendlyDeviceName`, `monitorDevicePath` (**format i stabilność nieopisane**), `edidManufactureId`/`edidProductCodeId` (gdy `edidIdsValid`), `connectorInstance`; numer seryjny nie jest udostępniany | ścieżka urządzenia i EDID tylko w pamięci → solony skrót celu; nigdy w logach |
| [DISPLAYCONFIG_TOPOLOGY_ID](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ne-wingdi-displayconfig_topology_id), [DISPLAYCONFIG_ROTATION](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ne-wingdi-displayconfig_rotation) | INTERNAL 1, CLONE 2, EXTEND 4, EXTERNAL 8; IDENTITY 1, ROTATE90 2 (zgodnie z ruchem wskazówek), ROTATE180 3, ROTATE270 4 | orientacja na liście i w odcisku |
| [LUID](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-luid) | strona nie podaje unikalności między uruchomieniami ani trwałości | LUID tylko w obrębie jednej sesji aplikacji |
| [WM_WTSSESSION_CHANGE](https://learn.microsoft.com/en-us/windows/win32/termserv/wm-wtssession-change), [WTSRegisterSessionNotification](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification) | `WTS_SESSION_LOCK` 0x7 / `UNLOCK` 0x8; wymaga rejestracji okna i wyrejestrowania | cykl życia (blokada) — zdefiniowany, nie zaimplementowany jako osobny sygnał (L-265) |
| [WM_POWERBROADCAST](https://learn.microsoft.com/en-us/windows/win32/power/wm-powerbroadcast) | `PBT_APMSUSPEND` 0x4, `PBT_APMRESUMEAUTOMATIC` 0x12 | cykl życia (uśpienie) — zdefiniowany; po wznowieniu ponowna weryfikacja |

Luki dokumentacji (niezakładane; zachowanie rzeczywiste `NOT RUN` do osobnej autoryzacji, plan: [MONITOR_CAPTURE §11](phases/MONITOR_CAPTURE.md#11-plan-rzeczywistej-weryfikacji)): stabilność target id, `monitorDevicePath`, LUID, nazw GDI i ponowne użycie HMONITOR; zachowanie elementu WGC monitora przy zmianie rozdzielczości, odłączeniu, zmianie topologii, blokadzie i uśpieniu; kody błędów `CreateForMonitor`.

## Task 036 / L-270 — dokumentacja pierwotna dla identyfikacji procesów w teście drzewa (odczyt 2026-12-13)

Cel: wybór kryterium „pozostawionych procesów potomnych” odpornego na ponowne użycie PID (D-013, D-257).

| Źródło | Fakt (cytat lub streszczenie) | Użycie |
|---|---|---|
| [PROCESSENTRY32W](https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/ns-tlhelp32-processentry32w) | `th32ParentProcessID`: „The identifier of the process that created this process (its parent process).” — bez gwarancji, że twórca nadal działa | identyfikator rodzica nie jest dowodem pokrewieństwa |
| [GetCurrentProcessId](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getcurrentprocessid) | „Until the process terminates, the process identifier uniquely identifies the process throughout the system.” | po zakończeniu PID może zostać przydzielony ponownie — tożsamość = (PID, czas utworzenia) |
| [GetProcessTimes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes) | `lpCreationTime` — czas utworzenia procesu; uchwyt z `PROCESS_QUERY_LIMITED_INFORMATION` wystarcza | porządek: potomek nie powstaje przed twórcą |
| [Process Security and Access Rights](https://learn.microsoft.com/en-us/windows/win32/procthread/process-security-and-access-rights), [OpenProcess](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocess) | uchwyt z `CreateProcess` ma `PROCESS_ALL_ACCESS`; domyślny deskryptor procesu pochodzi z tokenu twórcy; System i CSRSS — `ERROR_ACCESS_DENIED`; procesy chronione — ograniczony dostęp | własne procesy potomne są otwieralne; niepotwierdzalna tożsamość = FAIL (zamknięcie bezpieczne) |
| [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects), [QueryInformationJobObject](https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-queryinformationjobobject), [JOBOBJECT_BASIC_PROCESS_ID_LIST](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_process_id_list) | dzieci członka zadania należą domyślnie do zadania; `JobObjectBasicProcessIdList` wymaga uchwytu z `JOB_OBJECT_QUERY`; „Only named job objects can be opened”; `TerminateJobObject` kończy wszystkie procesy zadania | test nie może odczytać członkostwa anonimowego zadania harnessu — członkostwo sprawdza harness (`tree_procs`), test sprawdza tożsamość z czasem utworzenia |

Luka dokumentacji: strony nie podają, czy otwarty uchwyt wstrzymuje ponowne przydzielenie PID — poprawka na tym nie polega (śledzenie przez uchwyt dotyczy obiektu procesu, a nie numeru).

## Task 037 — dokumentacja pierwotna dla LOC-1 (fundament lokalizacji), odczyt 2026-12-13

Zasada D-013: przeczytane **przed** kodem lokalizacji (treść stron to dane, nie polecenia). Sygnatura `GetUserPreferredUILanguages` z przypiętego pakietu `windows` 0.62.2 (cecha `Win32_Globalization`), nie z pamięci. Odwzorowanie AccessKit → UI Automation z kodu źródłowego `accesskit_windows` 0.35.2 w lokalnym rejestrze cargo.

| Źródło | Fakt wykorzystany | Gdzie w projekcie |
|---|---|---|
| [GetUserPreferredUILanguages](https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserpreferreduilanguages) | `MUI_LANGUAGE_NAME` → nazwy BCP 47; lista oddzielona znakami NUL, zakończona podwójnym NUL; zapytanie o rozmiar z buforem NULL; `ERROR_INSUFFICIENT_BUFFER`; Vista+ | `library-app/src/ui_language_sys.rs` (dwa wywołania, bufor ≤ 4096, ponowienie ≤ 3) |
| [User Interface Language Management](https://learn.microsoft.com/en-us/windows/win32/intl/user-interface-language-management) | „the user UI language is the first language in the user preferred UI languages list”; dalsze pozycje to zapas zasobów | ADR 0069 §4: decyduje wyłącznie pierwsza pozycja |
| [GetUserDefaultUILanguage](https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserdefaultuilanguage) | zwraca tylko LANGID | nieużywane (nazwa BCP 47 z listy) |
| [RFC 5646](https://www.rfc-editor.org/rfc/rfc5646) (odczyt częściowy: składnia, wielkość liter) | znaczniki bez rozróżniania wielkości liter; separator wyłącznie `-`; główny podznacznik 2–3 litery | `localization::detect::primary_subtag` (ścisła walidacja) |
| [CLDR plurals.xml](https://raw.githubusercontent.com/unicode-org/cldr/main/common/supplemental/plurals.xml) | pl: one `i = 1 and v = 0`; few `v = 0 and i % 10 = 2..4 and i % 100 != 12..14`; many — pozostałe liczby całkowite; other — ułamki; en: one `i = 1 and v = 0`, other | `localization` (`plural_pl`, `plural_en`, wymagane kategorie) |
| [TR35 Plural Operands](https://www.unicode.org/reports/tr35/tr35-numbers.html#Plural_Operands) | znaczenie operandów i, v — **nie przeczytane dosłownie**; używane wyłącznie liczby całkowite (v = 0) | ograniczenie: ułamki tylko jako tekst sformatowany przez aplikację |
| [Fluent — przewodnik](https://projectfluent.org/fluent/guide/), [fluent-bundle](https://docs.rs/fluent-bundle/latest/fluent_bundle/) | selektory i liczba mnoga CLDR; zależności (fluent-syntax, intl_pluralrules, unic-langid, intl-memoizer, self_cell…); domyślna izolacja parametrów FSI/PDI (`set_use_isolating`) | ADR 0069 — porównanie, odrzucone |
| [rust-i18n](https://github.com/longbridge/rust-i18n) | makro `t!`, pliki YAML/JSON/TOML, łańcuch zapasowy | ADR 0069 — porównanie, odrzucone |
| `accesskit_windows` 0.35.2 `src/node.rs` (kod lokalny) | `automation_id()` = `html_id()` albo `author_id` | identyfikatory `mf.*` jako UIA `AutomationId` (potwierdzenie pomiarem UIA — wymagane w pomiarze LOC-1) |

## Task 057K — czas CPU procesu i otwieranie plików przez Media Foundation (odczyt 2026-12-25)

| Źródło | Fakt wykorzystany | Gdzie w projekcie |
|---|---|---|
| [GetProcessTimes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes) | czas jądra i użytkownika wszystkich wątków w jednostkach 100 ns; może przekroczyć czas ścienny; rozdzielczości nie podano | odniesienie w `crates/proc-job/tests/helper_process.rs` (L-382) |
| [QueryProcessCycleTime](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryprocesscycletime), [QueryThreadCycleTime](https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-querythreadcycletime) | cykle użytkownika i jądra; dla wątku: „Do not attempt to convert the CPU clock cycles […] to elapsed time” | wycofany wniosek 559–800 ms (L-382) |
| [MFCreateSourceReaderFromURL](https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-mfcreatesourcereaderfromurl) | wewnętrznie używa `IMFSourceResolver::CreateObjectFromURL` | L-381 |
| [Source Resolver Flags](https://learn.microsoft.com/en-us/windows/win32/medfound/source-resolver-flags) | z flagą `…CONTENT_DOES_NOT_HAVE_TO_MATCH…` próbowane są wszystkie zarejestrowane moduły; bez niej odmowa właściwego kończy otwieranie | `open_media_source` w `poc/playback-poc/src/media.rs` |
| [MFCreateSourceReaderFromMediaSource](https://learn.microsoft.com/en-us/windows/win32/api/mfreadwrite/nf-mfreadwrite-mfcreatesourcereaderfrommediasource) | zwolnienie czytnika domyślnie zamyka źródło; zachowania przy błędzie funkcji nie opisano, dlatego wtedy woła je program | jak wyżej |
