# ADR 0011 — Dodatkowy backend dla HEVC: FFmpeg/libav w konfiguracji LGPL (D-040)

Status: **Proposed — rekomendacja badawcza, bez migracji i bez integracji.** Zatwierdzenie: koordynator/właściciel. Data: 2026-12-01 (Task 008). Powiązania: [ADR 0010](0010-playback-backend-poc.md) (Media Foundation — kandydat badawczy), REQ-PLY-11, REQ-STO-02, [raport P01-G §17.6](../phases/PHASE_01_P01_G_PLAYBACK.md#176-hevc--spike-z-ffmpeg-lgpl-zgoda-właściciela-adr-0011), [RESEARCH](../RESEARCH.md), [DEPENDENCIES](../DEPENDENCIES.md).

## Kontekst

HEVC jest istotnym wymaganiem produktu (format przechowywania nagrań o mniejszym rozmiarze; REQ-STO-02, REQ-PLY-11). Media Foundation na tej maszynie **nie ma dekodera HEVC** (`0xC00D5212`; wymagałby rozszerzenia systemowego — Microsoft opisuje dekoder jako składnik MFT `hevcdecoder.dll`, strona nie podaje licencjonowania; **wymaganie od każdego użytkownika samodzielnego zakupu rozszerzenia jest wykluczone decyzją koordynatora**). Potrzebny jest drugi backend, którego ewentualny fundament posłuży też edytorowi i eksportowi.

## Fakty (źródła: ffmpeg.org/legal.html, download.html, repozytorium BtbN FFmpeg-Builds, odczyt 2026-12-01; pomiary lokalne)

- FFmpeg jest na licencji **LGPL 2.1+**; staje się GPL po włączeniu części GPL (`--enable-gpl`) i niedystrybuowalny po `--enable-nonfree`. Obowiązki LGPL (strona *legal*): linkowanie **dynamiczne** (DLL), źródła dokładnie odpowiadające dystrybuowanym binariom, opis konfiguracji (`configure`) w katalogu źródeł, brak bibliotek GPL (w szczególności `libx264`), atrybucja. Strona *legal* **nie rozstrzyga patentów** (H.264/MPEG: „możesz mieć problem” dla produktów komercyjnych; HEVC tam nie jest omówiony) — **konfiguracja LGPL nie rozstrzyga licencji i patentów kodeków**.
- FFmpeg sam publikuje tylko źródła (`ffmpeg-9.1.tar.xz` z podpisami PGP, wydanie 9.1 z 2026-11-20); gotowe binaria Windows pochodzą od stron trzecich (gyan.dev — buildy GPL; **BtbN — warianty `gpl`, `lgpl`, `lgpl-shared`, `nonfree`**).
- **Zweryfikowany artefakt spike'a:** BtbN `ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip`, 81 579 969 B, SHA-256 `7f94eabdb39b346b705bd10a1f72c4327a7c7c026cbd5c20a2b0f019a30b5f59` (zgodny z `checksums.sha256` wydania „latest” z 2026-11-30; **brak podpisu PGP dla tego artefaktu** — pochodzenie = konto BtbN na GitHubie, repozytorium przeniesione na organizację `FFmpeg-Builds`, HTTP 301), `ffmpeg n8.1.3-1018-g945159fc5b-20261130`. Konfiguracja (`ffmpeg -buildconf`): `--enable-version3 --enable-shared --disable-static`, **bez** `--enable-gpl`/`--enable-nonfree`, `--disable-libx264 --disable-libx265`; to „kuchenny” build z dziesiątkami bibliotek (m.in. libkvazaar LGPL, libplacebo, libssh, libbluray, libzmq, vapoursynth, librsvg) i DLL `avcodec-62.dll` 94 MB — **nie nadaje się do dystrybucji**; produkt wymagałby własnego, odchudzonego buildu (`--enable-version3`/LGPL, tylko potrzebne dekodery/demuxery/hwaccele, źródła + `configure` + licencje zależności).
- `ffmpeg.exe` z archiwum użyty wyłącznie jako **narzędzie pomiarowe CLI**; nie ma wiązań Rust, nie ma `unsafe`, nie ma linkowania.

## Wyniki spike'a (HEVC Main 1080p60, syntetyczne; `run-hevc-spike.ps1`, kryteria zarejestrowane przed pomiarem)

Otwarcie MP4 i MKV, dekodowanie sprzętowe przez **`d3d11va` na NVIDIA i AMD** (V4: `3|VideoDecode` 4,86% oraz `6|Video Codec 0` 29,5%, 1200/1200 klatek, CPU ≈ 0%), pierwsza klatka (CLI) mediana 393 ms (hw), oś czasu CFR 3600 klatek — **PASS**; dokładny seek: MKV 0/20 błędnych, **MP4 1/20 błędny** (otwarty GOP: seek tuż przed klatką kluczową zwraca klatkę kluczową zamiast poprzedzającej klatki B; ta sama odpowiedź w trybie programowym, więc to semantyka wyboru klatki kluczowej wg DTS, nie dekoder GPU) — **FAIL zachowany**; zwalnianie zasobów — **NOT RUN** (wymaga wiązania). Rozdzielenie od H.264: nie mierzono VP9/AV1 przez FFmpeg.

## Porównanie z Media Foundation Source Reader (stan wiedzy po Task 008)

| Kryterium | Media Foundation Source Reader | FFmpeg/libav LGPL (spike) |
|---|---|---|
| HEVC na tej maszynie | **brak dekodera** | działa (sprzętowo `d3d11va`, V4 na obu GPU) |
| H.264 sprzętowo, tekstury GPU, seek, mikser | **zmierzone w P01-G** | dekodowanie zmierzone tylko dla HEVC (CLI) |
| Nowa zależność / licencja | brak | tak: DLL, własny build, obowiązki LGPL, ryzyko patentowe |
| Dostęp do tekstur D3D11 w procesie | tak (`IMFDXGIBuffer`) | `AV_PIX_FMT_D3D11` w bibliotece (nie sprawdzone — brak wiązania) |
| Metadane ścieżek | brak identyfikatora/nazwy/języka (MP4) | pełny dostęp w demuxerze (nie sprawdzone) |
| Rozmiar | 0 | 94 MB `avcodec` w buildzie kuchennym (odchudzony — niezmierzony) |

## Rekomendacja (do decyzji; nie migracja)

1. **Media Foundation Source Reader pozostaje backendem H.264/VP9/AV1 w PoC** (ADR 0010).
2. **FFmpeg LGPL jako kandydat na backend uzupełniający dla HEVC** (i potencjalny fundament edytora/eksportu), pod warunkami: (a) własny, odchudzony build LGPL ze źródeł z podpisem PGP (`ffmpeg-9.1.tar.xz`/`n8.1.x`) — wymaga toolchaina (MSYS2/mingw) i osobnej zgody na instalację; (b) przegląd licencji wszystkich włączonych bibliotek i dokument patentowy HEVC (poza zakresem inżynierii — decyzja prawna); (c) osobny PoC wiązania (bindgen/ręczne FFI lub proces pomocniczy) z dowodami: tekstury D3D11 bez kopii do CPU, zwalnianie zasobów w 100+ cyklach, dokładny seek z wyborem poprzedniej klatki kluczowej, wiele ścieżek audio, stabilność przy uszkodzonych plikach; (d) proces pomocniczy jako alternatywa izolacji (ADR 0008 — wzorzec).
3. libmpv — alternatywa (rdzeń GPLv2+ domyślnie, binaria nieoficjalne, brak API niezależnej głośności per ścieżka — patrz ADR 0010); **nie integrowany** i nie planowany równolegle z FFmpeg.
4. Dopóki (1)–(3) nie zostaną zatwierdzone: **REQ-PLY-11 pozostaje otwarte**; HEVC w produkcie = „nieobsługiwane z jawnym komunikatem” (bez cichej degradacji).

## Konsekwencje i ryzyka

- Zależność od buildów stron trzecich: brak podpisu → konieczny własny build do dystrybucji.
- LGPL wymaga dostarczenia źródeł i możliwości podmiany DLL; patenty HEVC (pule licencyjne) są odrębnym ryzykiem niezależnym od licencji FFmpeg.
- Dwa backendy = dwie ścieżki kodu (tożsamość ścieżek, seek, zegar) — wymagają wspólnej abstrakcji (`TrackMeta`/`container.rs` z Task 008 jest backendowo niezależny).
