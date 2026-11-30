# ENVIRONMENT — zweryfikowane informacje o środowisku lokalnym

Źródło prawdy dla stanu laptopa deweloperskiego. **Data audytu: 2026-11-30** (Phase 00). Audyt nieinwazyjny: polecenia tylko-do-odczytu (CIM/WMI, `nvidia-smi`, `vswhere`, `ffmpeg -encoders/-decoders`) oraz syntetyczne testy enkoderów/dekoderów FFmpeg na generowanym obrazie testowym (`lavfi testsrc2`) z wyjściem do `null` — **bez** przechwytywania ekranu, mikrofonu ani dźwięku, bez uruchamiania gier. Nie zapisano numerów seryjnych, identyfikatorów urządzeń ani danych osobowych.

Legenda statusu: **[ZWERYFIKOWANE]** — potwierdzone poleceniem tego dnia · **[NIEZWERYFIKOWANE]** — nie da się potwierdzić bez testu technicznego · **[BRAK]** — narzędzia nie ma.

## 1. System

| Element | Wartość | Status |
|---|---|---|
| System | Windows 11 Pro, 64-bit | [ZWERYFIKOWANE] |

**Polityka dot. wersji systemu:** każdy pomiar zapisuje wersję systemu lokalnie (`os_build` w `meta.json` harnessu; metadane nie są publikowane); **wyniki są ważne dla konkretnej konfiguracji systemu** i po zmianie konfiguracji (system lub sterowniki) kluczowe pomiary należy powtórzyć, a nie porównywać „na ślepo”.
| Model | Acer Nitro AN515-45 (laptop) | [ZWERYFIKOWANE] |
| Plan zasilania (w chwili audytu) | Ultimate Performance | [ZWERYFIKOWANE] — wpływa na pomiary, zob. §6 |
| Konsekwencja dla projektu | wymagania wersji systemu dla *process loopback capture* i pełnego WGC (cursor toggle) są spełnione przez system testowy | [ZWERYFIKOWANE] wersja; wymagania API wg dokumentacji MS (niespójnej: 20348 vs 20438, zob. [RESEARCH.md](RESEARCH.md#audio)) |

## 2. CPU / RAM

| Element | Wartość | Status |
|---|---|---|
| CPU | AMD Ryzen 5 5600H with Radeon Graphics, 6 rdzeni / 12 wątków, max ~3,3 GHz (wg WMI) | [ZWERYFIKOWANE] |
| RAM | 31,36 GiB (2 × 16 GiB, 3200 MHz); wolne w chwili audytu ~16,7 GiB | [ZWERYFIKOWANE] |

## 3. GPU (układ hybrydowy)

| GPU | Szczegóły | Status |
|---|---|---|
| NVIDIA GeForce RTX 3060 Laptop GPU | sterownik 32.0.16.2101 (nvidia-smi: 621.01); VRAM **6144 MiB** (nvidia-smi); architektura Ampere (7. gen. NVENC wg NVIDIA — [RESEARCH.md](RESEARCH.md#kodowanie-i-dekodowanie-sprzętowe)) | [ZWERYFIKOWANE] |
| AMD Radeon(TM) Graphics (iGPU Ryzena) | sterownik 31.0.21921.1000 (2024-08-19); WMI raportuje 512 MiB (wartość z WMI jest niewiarygodna — ograniczenie 32-bit/pamięć współdzielona) | [ZWERYFIKOWANE] istnienie; **VRAM [NIEZWERYFIKOWANE]** |
| Wyświetlacz | 1920×1080 @ 144 Hz raportowany na **iGPU AMD**; dla RTX brak aktywnego trybu | [ZWERYFIKOWANE] raport WMI |

**Implikacja (HIPOTEZA, wymaga PoC):** panel jest podpięty do iGPU, a gry zwykle renderuje RTX → klatki gry mogą być kopiowane między adapterami; przechwytywanie (WGC/DXGI DD) i kodowanie na różnych GPU może wprowadzać kopię GPU→GPU/CPU. Czy laptop ma przełącznik MUX — **[NIEZWERYFIKOWANE]**. Ryzyko: [KNOWN_ISSUES.md](KNOWN_ISSUES.md) R-03.

### 3.1. Wyniki syntetycznych testów kodowania/dekodowania (FFmpeg 8.1, 1080p60 `testsrc2`, 2 s → `null`)

**Poziomy weryfikacji sprzętowej (obowiązujący słownik w całym projekcie).** Wynik na wyższym poziomie nie wynika automatycznie z niższego:

| Poziom | Znaczenie | Co z niego NIE wynika |
|---|---|---|
| **V1 — obecność na liście** | enkoder/dekoder/hwaccel jest skompilowany w FFmpeg (`-encoders`, `-decoders`, `-hwaccels`) | że sprzęt, sterownik lub urządzenie go obsługuje |
| **V2 — inicjalizacja** | enkoder/dekoder dał się otworzyć (brak błędu „No capable devices”, `CreateComponent` itp.) | że klatki faktycznie przeszły przez sprzęt |
| **V3 — test syntetyczny zakończony** | próbka syntetyczna została przetworzona, kod wyjścia 0 | że użyto sprzętu (FFmpeg może po cichu wrócić do dekodowania programowego, szczególnie przy `-hwaccel`); nie dowodzi jakości, stabilności ani wydajności |
| **V4 — potwierdzone użycie właściwego silnika GPU** | liczniki „GPU Engine” (`engtype_VideoEncode`/`VideoDecode`) lub równoważne pokazują obciążenie właściwego silnika **właściwego adaptera** podczas testu | rzeczywistej wydajności w nagrywaniu gry |
| **V5 — rzeczywista wydajność w nagrywaniu gry** | pomiar FPS/frametime gry, utraty klatek, CPU/GPU podczas realnego nagrywania | — |

**Stan na 2026-11-30: wszystkie wyniki poniżej to V1–V3. Poziomu V4 i V5 nie osiągnięto dla żadnego enkodera/dekodera.** V4 przewidziano w P01-D/P01-G (z użyciem harnessu z P01-0 lub liczników GPU), V5 w P01-A/P01-D i Phase 08. Kod zakończenia 0 przy `-hwaccel` **nie jest** dowodem sprzętowego dekodowania.

Tylko to, co faktycznie uruchomiono. Wszystkie testy: kod wyjścia i komunikat jak niżej (kolumna „Poziom”: najwyższy osiągnięty).

| Enkoder | Wynik testu | Najwyższy poziom | Uwagi |
|---|---|---|---|
| `h264_nvenc` | exit 0 | V3 | RTX 3060; użycie silnika Video Encode **niepotwierdzone** (V4 brak) |
| `hevc_nvenc` | exit 0 | V3 | j.w. |
| `av1_nvenc` | exit 127: „No capable devices found” | V1 (V2 nieudane) | zgodne z Ampere bez kodowania AV1 |
| `h264_amf` | exit 0 | V3 | adapter wybrany przez AMF — **nie ustalono który** (iGPU?) |
| `hevc_amf` | exit 0 | V3 | j.w. |
| `av1_amf` | exit 8: `CreateComponent(AMFVideoEncoderHW_AV1) failed` | V1 (V2 nieudane) | iGPU Vega bez kodowania AV1 |
| `h264_mf` (Media Foundation) | exit 0 | V3 | nie ustalono, czy MFT sprzętowy czy programowy |
| `h264_qsv`/`hevc_qsv`/`av1_qsv` | NOT RUN | V1 | enkoder na liście; brak GPU Intel w laptopie |

| Dekodowanie (`-hwaccel`) | H.264 | HEVC | AV1 (SVT-AV1, 720p) |
|---|---|---|---|
| `cuda` (NVDEC) | V3 (exit 0) | V3 (exit 0) | V3 (exit 0) |
| `d3d11va` | V3 (exit 0) | V3 (exit 0) | exit 69 „hwaccel initialisation returned error” — V1 (V2 nieudane) |
| `dxva2` | V3 (exit 0) | V3 (exit 0) | exit 69 — V1 (V2 nieudane) |
| `d3d12va` | exit 0 z komunikatem „requires tier 1 support, but it is not implemented” — **V3, najpewniej dekodowanie programowe** (niezweryfikowane) | j.w. | exit 69 „not supported on this device” — V1 |
| `amf` | V3 (exit 0) | V3 (exit 0) | exit 127 „Decoder initialization failed” — V1 |

Uwaga do tabeli dekodowania: V3 przy `-hwaccel` oznacza wyłącznie „proces zakończył się kodem 0”; **nie** potwierdza dekodowania sprzętowego (FFmpeg dopuszcza ciche przejście na dekodowanie programowe).

**Ostrożność interpretacji:** (1) kod wyjścia 0 przy `-hwaccel` **nie dowodzi** użycia sprzętu (FFmpeg może po cichu przejść na programowe dekodowanie) — realne użycie GPU (silnik Video Decode/Encode) wymaga pomiaru (V4) w Phase 01; (2) `d3d11va`/`dxva2` używają domyślnego adaptera (prawdopodobnie iGPU Vega, który nie dekoduje AV1) — brak wyniku „AV1 przez D3D11VA” nie przesądza o możliwościach RTX 3060 (NVDEC AV1 działa przez `cuda`); (3) jakość/stabilność/wydajność enkoderów nie była oceniana — tylko możliwość otwarcia.

## 4. Pamięć masowa

| Wolumin | Typ | Rozmiar | Wolne (audyt) | Status |
|---|---|---|---|---|
| C: (NTFS) | NVMe SSD (SAMSUNG, 512 GB klasy) | 475,8 GB | 70,6 GB | [ZWERYFIKOWANE] |
| D: (NTFS) — tu leży projekt | NVMe SSD (KINGSTON, 1 TB klasy) | 953,9 GB | 287 GB | [ZWERYFIKOWANE] typ dysków; mapowanie wolumin→dysk fizyczny [NIEZWERYFIKOWANE] (wnioskowane z rozmiarów) |

Stan zdrowia obu dysków wg `Get-PhysicalDisk`: Healthy. Przepustowość zapisu/odczytu **nie mierzona** (→ Phase 01, [PERFORMANCE.md](PERFORMANCE.md)).

## 5. Audio

Urządzenia/sterowniki widoczne w systemie (nazwy produktów, bez identyfikatorów): Realtek Audio (Speakers), NVIDIA High Definition Audio, AMD Streaming Audio Device, NVIDIA Virtual Audio Device, Voicemod Virtual Audio Device, VB-Audio Virtual Cable, **SteelSeries Sonar Virtual Audio Device** (endpointy: Gaming, Chat, Media, Microphone), słuchawki/mikrofon Arctis 7+ (status „Unknown” = prawdopodobnie odłączone w chwili audytu).

Procesy SteelSeries (Engine, GG, Moments, Sonar, Prism) były **uruchomione** podczas audytu. Wnioski: (a) środowisko zawiera wiele wirtualnych endpointów — PoC audio musi testować zachowanie MomentForge w obecności Sonar/Voicemod/VB-Cable i unikać podwójnego nagrywania ([REQ-AUD-07](REQUIREMENTS.md#e-audio-engine-aud--krytyczne)); (b) przy testach porównawczych GG Moments może konkurować o zasoby/źródła — przed pomiarami zamknąć GG i odnotować to w protokole pomiaru. Rzeczywiste przechwytywanie audio **nie było** wykonywane.

## 6. Narzędzia deweloperskie

| Narzędzie | Stan | Proponowana akcja (wymaga zgody właściciela) |
|---|---|---|
| Rust: `rustc`, `cargo`, `rustup` | **[BRAK]** (brak w PATH; brak `~/.cargo`, `~/.rustup`) | Instalacja przez `rustup` (oficjalny instalator, `winget install Rustlang.Rustup` lub rustup-init z rustup.rs), toolchain `stable-x86_64-pc-windows-msvc` + `clippy`, `rustfmt`. Aktualny stable wg źródeł wtórnych: 1.100 (2026-11-12) — [RESEARCH.md](RESEARCH.md#narzędzia-rust) |
| Visual Studio / MSVC | VS Community **2019** 16.11.43; MSVC toolset 14.29.30133 (`cl.exe`, `link.exe` x64 obecne); katalog `…\Visual Studio\2022` jest pusty/niezarejestrowany | [ZWERYFIKOWANE] obecność; **[NIEZWERYFIKOWANE]** czy `rustc` poprawnie zlinkuje z tym toolsetem — sprawdzić przy instalacji Rust; ewentualnie dodać VS Build Tools 2022 |
| Windows SDK | tylko **10.0.19041.0** (`d3d11.h` i `kernel32.lib` obecne; **brak** `audioclientactivationparams.h`) | Dla `windows-rs` nagłówki SDK nie są potrzebne (metadane w crate), ale narzędzia C/C++ (np. budowa zależności natywnych) mogą wymagać nowszego SDK (≥ 10.0.20348/22000) |
| `cl`/`link` w PATH | nie (wymagany Developer Prompt/`vcvars`) | normalne |
| Git | 2.38.1.windows.1 (stary — wydanie z 2022) | opcjonalna aktualizacja |
| GitHub CLI `gh` | obecne, zalogowane (używane **wyłącznie** do odczytu publicznego repozytorium w analizie) | — |
| FFmpeg / FFprobe | **8.1** `full_build` (gyan.dev, instalacja `winget Gyan.FFmpeg`; winget raportuje dostępne 9.1). Konfiguracja: **`--enable-gpl --enable-version3`**, nvenc, amf, qsv, d3d11va/d3d12va, mediafoundation, x264, x265, svt-av1, libopus, vulkan, libplacebo… | **Tylko do dewelopmentu/testów referencyjnych — nie jest dystrybuowalny jako część aplikacji** (GPL, [RESEARCH.md](RESEARCH.md#licencje)) |
| Node.js | v22.11.0 (nie wymagany przez projekt) | — |
| Python | tylko wbudowany w MySQL Shell (nie nadaje się jako ogólne środowisko) | niewymagany teraz |
| `winget` | obecne | — |
| CMake, Clang, mpv/libmpv, GStreamer, 7-Zip, PresentMon | **[BRAK]** | wg potrzeb Phase 01 (PresentMon do frametime — oficjalne wydanie Intel; zweryfikować licencję przed użyciem) |
| `cargo-deny`, `cargo-audit`, `cargo-nextest`, `cargo-fuzz`, `cargo-llvm-cov` | **[BRAK]** (brak Cargo) | po instalacji Rust (`cargo install --locked …`, wymaga zgody) |
| Narzędzia Windows do pomiarów | `wpr` ✔, `typeperf` ✔; liczniki wydajności **„GPU Engine”** i **„GPU Process Memory”** dostępne ✔ | wystarczą do pierwszych pomiarów GPU/VRAM procesu bez instalacji dodatkowych narzędzi |
| `nvidia-smi` | ✔ | — |

## 7. Podsumowanie braków i niewiadomych

**Braki blokujące Phase 01:** brak Rust toolchain (wymaga zgody na instalację).
**Do zweryfikowania:** linkowanie przez MSVC 14.29; adapter użyty przez AMF/D3D11VA; MUX/ścieżka klatek gry w układzie hybrydowym; VRAM iGPU; realne użycie silników Video Encode/Decode; przepustowość dysków; wpływ planu zasilania i uruchomionych procesów SteelSeries na pomiary.
**Środowisko ≠ cel dystrybucji:** testy tylko na jednym laptopie (AMD+NVIDIA). Zachowanie na Intel QSV, AMD dGPU i Windows 10 jest **[NIEZWERYFIKOWANE]** — zob. [KNOWN_ISSUES.md](KNOWN_ISSUES.md) R-12.
