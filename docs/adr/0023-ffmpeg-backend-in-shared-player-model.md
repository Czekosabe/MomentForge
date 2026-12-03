# ADR 0023 — Backend FFmpeg (HEVC, D3D11VA) jako alternatywne źródło w modelu odtwarzacza (D-064)

Status: **REKOMENDOWANY — realizacja Task 012 (lokalna, do przeglądu koordynatora)**; wariant B1 zatwierdzony przez właściciela w zakresie zależności. Data: 2026-12-02. Uzupełnia [0022](0022-second-decoder-backend-hevc-plan.md) i [0019](0019-player-architecture-and-audio-output.md).

## Kontekst

REQ-PLY-11 (HEVC); Media Foundation na tej maszynie nie dekoduje HEVC. ADR 0022 zalecał opcję B (FFmpeg LGPL, własne wąskie FFI), docelowo w osobnym procesie. Właściciel zatwierdził wariant **B1**: crate `player-ffmpeg`, własne FFI, `libloading` 0.8.9 jako zależność bezpośrednia, lokalne DLL FFmpeg n8.1.3 LGPL poza repozytorium, brak innych zależności, brak zmian w systemie.

## Decyzja

1. Backend FFmpeg jest **drugą implementacją** tych samych interfejsów (`FrameSource` dla wideo, `TrackSource` dla audio) i działa w tej samej `Session` (zegar audio, mikser, prezenter D3D11). Nie powstaje drugi odtwarzacz. Wybór backendu jest jawny (`OpenOptions.backend`), bez cichego przełączania.
2. **W procesie aplikacji**, nie w procesie pomocniczym: ADR 0020 przyjął minimalne zabezpieczenia w procesie (bramka kontenera, watchdog, ograniczone zamknięcie z liczeniem odłączonych wątków); dekoder wideo działa na wątku z ograniczonym zamknięciem. Proces pomocniczy pozostaje opcją, gdy pojawią się dowody awarii natywnych (projekt i koszty w ADR 0020 §4). To **odstępstwo od rekomendacji ADR 0022** (osobny proces) — świadome, odwracalne (trait `FrameSource` pozwala przenieść dekoder za granicę procesu).
3. Dekodowanie **D3D11VA na urządzeniu aplikacji** (tekstury trafiają do prezentera bez kopii przez pamięć systemową); `HwMode::{Required, Preferred, Software}`; raportowany dowód sprzętu (klatki GPU / pamięć systemowa / silnik wideo GPU procesu).
4. FFI: ręczne, offsety z prawdziwych nagłówków n8.1, ładowanie dynamiczne z jawnego folderu, kontrola ABI (60/62/62/6) i licencji (odmowa dla nie-LGPL), `unsafe` w dwóch plikach (UNSAFE_INVENTORY). Biblioteki ładowane **raz na proces i folder** (ładowanie/zwalnianie przecieka ok. 34 uchwytów na cykl — zmierzone, L-69).
5. Test krzyżowy z niezależnym `ffprobe` (ta sama kompilacja LGPL) chroni offsety; seek mierzony tą samą procedurą co MF (PLY-03R → HEVC-03).

## Konsekwencje

* Nowa zależność bezpośrednia `libloading` (już w `Cargo.lock`), nowy crate `player-ffmpeg`; biblioteki natywne **nie są w repozytorium i nie są publikowane**. Dystrybucja produktu z FFmpeg wymaga osobnego zadania (obowiązki LGPL: wymiana biblioteki, informacja o licencji, kod źródłowy, kompilacja produkcyjna zamiast kuchennej) — **nierozstrzygnięte**.
* Dekodowanie programowe (`HwMode::Software`/`Preferred`) daje klatki w pamięci systemowej, których prezenter GPU jeszcze nie wyświetla — jawna luka.
* Ryzyko bezpieczeństwa: parsowanie nieufnych plików w procesie; mitygacje ADR 0020 + testy plików uszkodzonych (HEVC-02); CVE-2026-64831 (dekoder Vulkan HEVC) nie dotyczy wariantu (nie używamy Vulkan), poprawka w n8.1.3 niezweryfikowana.
* Rozszerzenie na AV1/VP9: dodanie identyfikatorów kodeków i testów; poza zakresem.
