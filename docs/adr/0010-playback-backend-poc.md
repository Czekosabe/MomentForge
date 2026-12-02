# ADR 0010 — Backend odtwarzacza w PoC P01-G: Media Foundation Source Reader (D-039)

Status: **Accepted jako kandydat badawczy** (koordynator, Task 008) — **nie** ostateczny backend odtwarzania; HEVC: [ADR 0011](0011-hevc-backend-ffmpeg-lgpl.md). Pierwotnie: Proposed (Task 007, część C). **To nie jest ostateczny wybór backendu odtwarzacza produktu**; rozstrzygnięcie po P01-H i po decyzji o obsłudze HEVC (poniżej). Dotychczasowy wybór Media Foundation dla **kodowania** ([ADR 0009](0009-hardware-encoding-path.md)) nie rozstrzyga tego wyboru automatycznie — wynika z osobnej analizy.
Data: 2026-12-01 · Decydent: agent (propozycja), zatwierdzenie: koordynator/właściciel · Podstawa: [raport P01-G](../phases/PHASE_01_P01_G_PLAYBACK.md), [RESEARCH.md](../RESEARCH.md) (Task 007), [REQUIREMENTS](../REQUIREMENTS.md) (PLY, AUD-09, EDT-10, SCL).

## Kontekst

P01-G ma pokazać, czy lokalne pliki można szybko otwierać, dekodować sprzętowo, płynnie przewijać i czy kilka niezależnych ścieżek audio da się jednocześnie dekodować i miksować z niezależną głośnością. Nie wolno zakładać, że obecność wielu ścieżek w pliku oznacza możliwość ich miksowania, ani że otwarcie pliku oznacza dekodowanie sprzętowe. Zgody: bez pobierania bibliotek natywnych i SDK bez prezentacji źródła, wersji, licencji i zakresu (nie udzielono).

## Porównanie kandydatów (na podstawie dokumentacji pierwotnej odczytanej 2026-12-01 oraz pomiarów PoC)

| Kryterium | Media Foundation (Source Reader) | FFmpeg/libav | libmpv |
|---|---|---|---|
| Licencja / dystrybucja | składnik systemu Windows, **brak nowej biblioteki i licencji** | LGPL 2.1+ **bez** `--enable-gpl`/`--enable-nonfree` (strona legal FFmpeg); obowiązki: linkowanie dynamiczne, źródła dokładnie odpowiadające binariom, linia `configure`, atrybucja, brak zakazu inżynierii wstecznej; **lokalny `ffmpeg` to build GPL — nie nadaje się do dystrybucji**; uwagi patentowe (H.264/HEVC) dla produktów komercyjnych | API klienta ISC, **rdzeń domyślnie GPLv2+**, LGPLv2+ tylko przy `-Dgpl=false` („nie zalecane dla CLI”); binaria dla Windows wyłącznie nieoficjalne (shinchiro, zhongfly, CI) |
| Kontenery | MP4 natywnie; **MKV i WebM otwierają się na tej maszynie** (zmierzone, G01/G02), choć strona „Supported Media Formats” ich nie wymienia | bardzo szeroko (własne demuxery) | jw. (FFmpeg) |
| Kodeki wideo | H.264 natywnie; **VP9 i AV1 przez rozszerzenia systemowe obecne na tej maszynie** (zmierzone); **HEVC: brak dekodera** (kontener się otwiera, `0xC00D5212`) | wszystkie istotne, w tym HEVC (programowo; sprzętowo przez d3d11va/dxva2/nvdec — dokumentacja `HWAccelIntro` była nieczytelna) | jw. |
| Kodeki audio | AAC natywnie; Opus rozpoznany w WebM i dekodowany (zmierzone); Vorbis/FLAC niesprawdzone | szeroko | jw. |
| Dekodowanie sprzętowe i tekstury GPU | `IMFDXGIDeviceManager` + Source Reader → próbki `IMFDXGIBuffer` (tekstury D3D11, bez kopii do CPU); dokumentacja Source Readera o D3D/DXVA **nieczytelna** (strona 404) — potwierdzone **empirycznie** (zmierzone, G03) | `AV_PIX_FMT_D3D11`/`hwcontext_d3d11va` (nagłówek przeczytany; potwierdzenia braku kopii do CPU w źródle nie odczytano) | `--hwdec=d3d11va` wymaga `--vo=gpu`/`gpu-next` z kontekstem d3d11; `*-copy` kopiuje do RAM; API renderowania wymaga kontekstu OpenGL (wg przeczytanego `client.h`) |
| Seek | `SetCurrentPosition`: „zwykle do **najbliższej klatki kluczowej przed** pozycją”, brak gwarancji dokładności; aplikacja „advance” przez `ReadSample` (strona) — dokładny seek wykonany własnym doczytaniem (zmierzone) | pełna kontrola (`av_seek_frame`, flagi, własne doczytanie) | `seek` absolutny/dokładny po stronie playera |
| Wiele ścieżek audio jednocześnie | jeden czytnik na ścieżkę (zmierzone: 1/2/4/8, niezależna głośność i mute we własnym mikserze); **kolejność strumieni MP4 jest odwrócona względem pliku, MKV/WebM naturalna** (zmierzone) | wiele dekoderów, własny mikser | **`--aid` wybiera jedną ścieżkę**; wiele jednocześnie tylko przez `--lavfi-complex` (`amix`); niezależna głośność per ścieżka **nie opisana** w przeczytanym tekście |
| Integracja z Rust | crate `windows` (już w projekcie), brak nowych zależności | wymaga bibliotek natywnych (DLL + nagłówki) i wiązań; stan i licencje crate'ów `ffmpeg-next`/`-sys` **niezweryfikowane** (strony nieczytelne) | wymaga `mpv-2.dll`/nagłówków i wiązań; nieoficjalne dystrybucje |
| Złożoność PoC | niska–średnia | średnia–wysoka (budowa/dystrybucja, własny renderer) | średnia (osadzenie) — ale ograniczona kontrola nad miksem i identyfikacją ścieżek |

## Decyzja

Do PoC P01-G wybieramy **Media Foundation Source Reader** (odczyt: demux + dekodowanie przez systemowe MFT; D3D11 device manager → próbki jako tekstury GPU), z własnym zegarem odtwarzania, własnym mikserem audio (jeden czytnik na ścieżkę, ograniczone kolejki) i „rendererem” bez okna (konwersja NV12→BGRA procesorem wideo D3D11 do powierzchni poza ekranem). Powody: **brak nowej zależności natywnej i nowej licencji** (zgoda na instalacje nie istnieje), spójność ze stosem projektu (`windows`), możliwość zmierzenia całego łańcucha i jawne dowody ścieżki dekodowania. FFmpeg/libav i libmpv **pozostają kandydatami** (nie integrowane; wymagałyby prezentacji źródła, wersji, licencji i zakresu oraz zgody).

## Zmierzone ograniczenia tej ścieżki (na tej maszynie) i konsekwencje

1. **HEVC nie jest dekodowane** (brak rozszerzenia systemowego): produkt wymaga albo wymogu/instrukcji instalacji rozszerzenia HEVC (komponent systemowy, osobna decyzja i licencja Microsoftu), albo drugiego backendu (FFmpeg, LGPL) jako fallbacku — **decyzja otwarta** (REQ-STO-02 dopuszcza HEVC jako format przechowywania).
2. Tożsamość ścieżki audio **nie może** wynikać z indeksu strumienia Source Readera (MP4: odwrócona kolejność); wymaga metadanych kontenera (nazwa, język, numer ścieżki) — do zbadania w Phase 03.
3. Metadane tempa klatek w MKV bywają błędne (30 zamiast 60 fps w próbce), a czasy MKV mają rozdzielczość 1 ms i przesunięcie początkowe (≈21 ms w próbce); dokładny seek musi opierać się na zmierzonych odstępach klatek, nie na metadanych.
4. D3D11 zwalnia zasoby dopiero przy `Flush` kontekstu (zmierzone: 8,5 MiB na instancję prezentera); zamknięcie odtwarzacza musi zwolnić zasoby i wykonać `Flush`.
5. Zegar główny to zegar systemowy (PoC nie ma urządzenia audio); synchronizacja z zegarem sprzętowym audio, wyświetlanie w oknie i VSync **nie są badane**.
6. Nazwa dekodera MFT nie jest dostępna z atrybutów transformaty (pole puste); dowodem ścieżki są: tekstury `IMFDXGIBuffer`, deklaracja `MF_SA_D3D11_AWARE` oraz liczniki silników GPU per PID i LUID.

## Weryfikacja / warunki ponownej oceny

Scenariusze G01–G12 ([raport P01-G](../phases/PHASE_01_P01_G_PLAYBACK.md)), kryteria zarejestrowane przed pomiarami (`scripts/run-p01g.ps1`). Ponowna ocena: po P01-H (UI i renderer), przy wymaganiu HEVC bez rozszerzenia systemowego, przy wymaganiu miksowania z urządzeniem audio i synchronizacji A/V, przy odtwarzaniu plików z VFR/B-klatkami o nietypowych znacznikach czasu, po aktualizacji systemu/sterowników.
