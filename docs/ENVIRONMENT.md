# ENVIRONMENT — zweryfikowane informacje o środowisku lokalnym

Źródło prawdy dla stanu laptopa deweloperskiego. **Data audytu: 2026-11-30** (Phase 00). Audyt nieinwazyjny: polecenia tylko-do-odczytu (CIM/WMI, `nvidia-smi`, `vswhere`, `ffmpeg -encoders/-decoders`) oraz syntetyczne testy enkoderów/dekoderów FFmpeg na generowanym obrazie testowym (`lavfi testsrc2`) z wyjściem do `null` — **bez** przechwytywania ekranu, mikrofonu ani dźwięku, bez uruchamiania gier. Nie zapisano numerów seryjnych, identyfikatorów urządzeń ani danych osobowych.

Legenda statusu: **[ZWERYFIKOWANE]** — potwierdzone poleceniem tego dnia · **[NIEZWERYFIKOWANE]** — nie da się potwierdzić bez testu technicznego · **[BRAK]** — narzędzia nie ma.

## 1. System

| Element | Wartość | Status |
|---|---|---|
| System | Windows 11 Pro, 64-bit (szczegóły wersji i stanu systemu: tylko lokalnie, poza repozytorium) | [ZWERYFIKOWANE] |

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

**Dekodowanie (Task 007, P01-G): V4 dla dekodowania H.264 1080p60 przez Media Foundation osiągnięto na obu GPU (NVIDIA `3|VideoDecode`, AMD `6|Video Codec 0`; PID + LUID); VP9 i AV1 dekodują się do tekstur GPU (V4 niemierzone); HEVC: brak dekodera w MF.** **Stan na 2026-12-01 (Task 006, P01-D): V4 osiągnięto dla sprzętowego kodowania H.264 przez Media Foundation na obu GPU (zintegrowane z workerem, liczniki silników per PID i LUID: NVIDIA `VideoEncode`, AMD `Video Codec 0`); V5 (gra) nie osiągnięto dla żadnego enkodera/dekodera. HEVC (MF): V3 (kodowanie 240 s kończy się poprawnie, liczniki silników nie zbierane); AV1: tylko rozpoznanie. Tabela poniżej to wyniki FFmpeg z 2026-11-30 (V1–V3).** V4 przewidziano w P01-D/P01-G (z użyciem harnessu z P01-0 lub liczników GPU), V5 w P01-A/P01-D i Phase 08. Kod zakończenia 0 przy `-hwaccel` **nie jest** dowodem sprzętowego dekodowania.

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

### 3.2. Liczniki wydajności GPU (zbadane w P01-0, 2026-11-30)

| Element | Ustalenie | Status |
|---|---|---|
| Dostępne zestawy liczników | „GPU Engine” (Utilization Percentage, Running Time; 828 instancji w chwili badania), „GPU Process Memory” (Shared Usage, Dedicated Usage, Non Local Usage, Local Usage, Total Committed; 190 instancji), „GPU Adapter Memory” (3 adaptery), „GPU Local/Non Local Adapter Memory” | [ZWERYFIKOWANE] `Get-Counter -ListSet`, bez uprawnień administratora |
| Język | UI en-US, ustawienia regionalne pl-PL; nazwy zestawów dostępne po angielsku; harness używa `PdhAddEnglishCounterW`, więc nie zależy od języka | [ZWERYFIKOWANE] |
| Nazewnictwo instancji | silniki: `pid_<PID>_luid_0x…_phys_<n>_eng_<n>_engtype_<Typ>`; pamięć: `pid_<PID>_luid_0x…_phys_<n>` → filtrowanie po PID, rozróżnienie adapterów po LUID | [ZWERYFIKOWANE] |
| Adaptery | 3 różne LUID w licznikach PDH **zmapowane na adaptery DXGI** (P01-A, A01, 2026-11-30; po LUID, nie po kolejności): AMD iGPU `0x00000000_0x00011420` (jedyny z wyjściami, panel `\\.\DISPLAY1`), NVIDIA RTX 3060 Laptop `0x00000000_0x0001233B` (bez wyjść), **Microsoft Basic Render Driver** `0x00000000_0x000122C1` (adapter programowy) | [ZWERYFIKOWANE] |
| Wyświetlacz | jeden aktywny monitor `\\.\DISPLAY1` na adapterze AMD: 1920×1080 fizycznie (DPI 120 = skala 125%, pulpit wirtualizowany 1536×864 dla procesów bez świadomości DPI), 144 Hz; RTX 3060 **bez wyjść** (układ hybrydowy: obraz przechodzi przez iGPU) | [ZWERYFIKOWANE] (P01-A) |
| Typy silników | 3D, Compute 0/1, Copy, Cuda, VideoEncode, VideoDecode, Video Codec 0, Video Decode 1, Video JPEG, OFA_0, Security, Timer 0, VR, LegacyOverlay, High Priority Compute… — **nazwy zależą od producenta** (NVIDIA: `VideoEncode`/`VideoDecode`; AMD: `Video Codec 0`/`Video Decode 1`), brak jednolitego „Video Encode” | [ZWERYFIKOWANE] lista nazw; mapowanie semantyczne **[NIEZWERYFIKOWANE]** |
| Odczyt per proces przez harness | `mf-harness gpu-probe --pid <dwm.exe>`: 46 wierszy silników na 2 adapterach, 4 wiersze pamięci (dedykowana/współdzielona) | [ZWERYFIKOWANE] (zob. [raport P01-0 §7](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md#7-liczniki-gpu-p010-13)) |
| Potwierdzenie obciążenia silnika kodowania podczas kodowania sprzętowego (poziom V4) | nie wykonano | **NOT RUN** — P01-D |

Reguły: niedostępny licznik = `NA`/błąd, proces bez instancji = `NO_INSTANCE`, **nigdy zero**; wartości całych adapterów nie są przypisywane procesom.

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
| Rust: `rustup`, `rustc`, `cargo` | **ZAINSTALOWANE 2026-11-30 (P01-0, za zgodą właściciela D-010)** — rustup **1.29.3** (edbc831ce 2026-11-02); `rustc` **1.100.1** (20ddd0171 2026-11-25, LLVM 23.1.5); `cargo` 1.100.1 (3acc79c0c 2026-11-05); `clippy` 0.1.100; `rustfmt` 1.11.0-stable. Host i target: `x86_64-pc-windows-msvc`; profil minimal + rustfmt + clippy | [ZWERYFIKOWANE] poleceniami `rustc -Vv`, `cargo -V`, `cargo clippy -V`, `rustfmt -V`, `rustup show` (zapis w [raporcie P01-0](phases/PHASE_01_P01_0_TOOLCHAIN_AND_HARNESS.md)). Instalator pobrany z `https://win.rustup.rs/x86_64`; SHA-256 zgodny z opublikowanym (`…/rustup-init.exe.sha256` na static.rust-lang.org); **instalator niepodpisany Authenticode** (zgodnie z ostrzeżeniem Microsoftu). Lokalizacje: `%USERPROFILE%\.cargo`, `%USERPROFILE%\.rustup`. **PATH użytkownika nie został zmieniony** (`--no-modify-path`); **brak globalnego toolchaina domyślnego** (`rustup default none`); wersja przypięta w `rust-toolchain.toml` (`1.100.1`); skrypty dodają `.cargo\bin` do PATH tylko w swojej sesji (`scripts/env.ps1`) |
| Visual Studio / MSVC | VS Community **2019** 16.11.43; MSVC toolset 14.29.30133; **linker `link.exe` 14.29.30158.0** (`…\VC\Tools\MSVC\14.29.30133\bin\HostX64\x64\link.exe`, wskazany przez `rustc --print=link-args`); katalog `…\Visual Studio\2022` pusty/niezarejestrowany | [ZWERYFIKOWANE] **kompilacja, linkowanie i uruchomienie binarium x64 działają** z tym toolsetem (debug i release; PE Machine = 0x8664). Nie instalowano VS/Build Tools/SDK |
| Windows SDK | tylko **10.0.19041.0** (`d3d11.h` i `kernel32.lib` obecne; **brak** `audioclientactivationparams.h`) | Wersja użyta przez linker: **10.0.19041.0** — wniosek z faktu, że jest to jedyny zainstalowany SDK (`Windows Kits\10\Lib`) i linkowanie się powiodło; szczegóły linkera nie były wypisywane przy sukcesie (**nie potwierdzone bezpośrednio logiem linkera**). Dla `windows-rs`/`windows-sys` nagłówki SDK nie są potrzebne; narzędzia C/C++ mogą wymagać SDK ≥ 10.0.20348/22000 |
| `cl`/`link` w PATH | nie (wymagany Developer Prompt/`vcvars`) | normalne |
| Git | 2.38.1.windows.1 (stary — wydanie z 2022) | opcjonalna aktualizacja |
| GitHub CLI `gh` | obecne, zalogowane (używane **wyłącznie** do odczytu publicznego repozytorium w analizie) | — |
| FFmpeg / FFprobe | **8.1** `full_build` (gyan.dev, instalacja `winget Gyan.FFmpeg`; winget raportuje dostępne 9.1). Konfiguracja: **`--enable-gpl --enable-version3`**, nvenc, amf, qsv, d3d11va/d3d12va, mediafoundation, x264, x265, svt-av1, libopus, vulkan, libplacebo… | **Tylko do dewelopmentu/testów referencyjnych — nie jest dystrybuowalny jako część aplikacji** (GPL, [RESEARCH.md](RESEARCH.md#licencje)) |
| Node.js | v22.11.0 (nie wymagany przez projekt) | — |
| Python | tylko wbudowany w MySQL Shell (nie nadaje się jako ogólne środowisko) | niewymagany teraz |
| `winget` | obecne | — |
| CMake, Clang, mpv/libmpv, GStreamer, 7-Zip, PresentMon | **[BRAK]** | wg potrzeb Phase 01 (PresentMon do frametime — oficjalne wydanie Intel; zweryfikować licencję przed użyciem) |
| `cargo-audit` 0.23.0, `cargo-deny` 0.22.2 | **ZAINSTALOWANE 2026-11-30 (Task 003, zgoda D-017)** lokalnie w `tools/cargo-tools` (ignorowane przez Git; `scripts/install-cargo-tools.ps1`, `cargo install --locked --root`), bazy advisory w `tools/`; polityka `deny.toml` | — |
| Narzędzia Windows do pomiarów | `wpr` ✔, `typeperf` ✔; liczniki wydajności **„GPU Engine”** i **„GPU Process Memory”** dostępne ✔ | wystarczą do pierwszych pomiarów GPU/VRAM procesu bez instalacji dodatkowych narzędzi |
| `nvidia-smi` | ✔ | — |

## 7. Podsumowanie braków i niewiadomych

**Braki blokujące Phase 01:** brak (Rust zainstalowany w P01-0; cargo-audit/deny w Task 003). Pozostają niezainstalowane: PresentMon, narzędzia fuzzingu.
**Do zweryfikowania:** linkowanie przez MSVC 14.29; adapter użyty przez AMF/D3D11VA; MUX/ścieżka klatek gry w układzie hybrydowym; VRAM iGPU; realne użycie silników Video Encode/Decode; przepustowość dysków; wpływ planu zasilania i uruchomionych procesów SteelSeries na pomiary.
**Środowisko ≠ cel dystrybucji:** testy tylko na jednym laptopie (AMD+NVIDIA). Zachowanie na Intel QSV, AMD dGPU i Windows 10 jest **[NIEZWERYFIKOWANE]** — zob. [KNOWN_ISSUES.md](KNOWN_ISSUES.md) R-12.

## Dopisek Task 008 (2026-12-01)

- **Ekran:** panel 1920×1080 **144 Hz**, skala systemowa 125% (logicznie 1536×864), podłączony do **iGPU AMD** (hybrydowy laptop; NVIDIA renderuje i dekoduje) — `[FAKT-LOKALNY]` (`Win32_VideoController`, `System.Windows.Forms.Screen`).
- **Narzędzie pomiarowe poza produktem:** `tools/ffmpeg-lgpl/` (BtbN `n8.1.3-1018-g945159fc5b-20261130`, LGPL v3, shared; SHA-256 archiwum `7f94eabd…0b5f59` zgodny z `checksums.sha256` wydania) — ignorowane przez Git, bez PATH.
- **Zależności UI:** `eframe 0.37.0` + `wgpu 30.0.2` (DX12); wymuszone zmiennymi `WGPU_BACKEND=dx12`, `WGPU_POWER_PREF=high` w skrypcie pomiarowym.
