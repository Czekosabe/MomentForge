# ADR 0028 — FFmpeg w oknie biblioteki (tryb eksperymentalny), remux i utwardzenie FFI (D-071)

Status: **REKOMENDOWANY — realizacja Task 013 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Uzupełnia [0023](0023-ffmpeg-backend-in-shared-player-model.md); rozlicza odchylenie od [0022](0022-second-decoder-backend-hevc-plan.md).

## Decyzja

1. **Wybór backendu jest jawny i nigdy nie jest cicho zmieniany.** H.264 zawsze idzie dotychczasową ścieżką Media Foundation. HEVC otwiera się wyłącznie wtedy, gdy właściciel (a) uruchomił okno z `--ffmpeg-dir <folder DLL>` (albo `MF_FFMPEG_DIR`) i (b) zaznaczył „Tryb eksperymentalny FFmpeg (HEVC)”; inaczej klip jest odrzucany z komunikatem, jak to włączyć. Dekodowanie sprzętowe jest wymagane (`HwMode::Required`): programowe dekodowanie to jawny błąd, nie wolna ścieżka. Pierwsza klatka jest pokazywana po otwarciu (seek do początku).
2. Edytor używa FFmpeg do **skanu pakietów i remuxu** (nowe FFI: `av_dict_*`, `avformat_alloc_output_context2`, `avformat_new_stream`, `avcodec_parameters_copy`, `avio_*`, `avformat_write_header`, `av_interleaved_write_frame`, `av_write_trailer`) — tylko kopiowanie pakietów, **bez enkoderów**; wspierane kontenery: MP4/MOV i Matroska/WebM.
3. **Utwardzenie FFI** (rozliczenie L-75): (a) offsety struktur sprawdza `scripts/check-ffmpeg-offsets.ps1` na prawdziwych nagłówkach (68 wartości; skrypt wychwycił w roboczym kodzie Task 013 błędny offset `FMT_IFORMAT` = 16 zamiast 8 — **ten offset nigdy nie był w opublikowanym `db26c22`**, więc nie był to błąd opublikowanej wersji; sprostowanie Task 014); (b) **pinning DLL po SHA-256** (własna implementacja SHA-256 z wektorami NIST) przed załadowaniem; (c) flagi ładowania `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32` z bezwzględnym, kanonicznym folderem (zamiast `LOAD_WITH_ALTERED_SEARCH_PATH`); (d) odrzucenie folderu względnego i nie-folderu; (e) opcje wejścia `protocol_whitelist=file` i `format_whitelist=mov,mp4,m4a,3gp,3g2,mj2,matroska,webm`.
4. **Rozliczenie odchylenia od ADR 0022** (osobny proces pomocniczy): proces **nie został zbudowany**. Backend działa w procesie aplikacji z zabezpieczeniami ADR 0020 + powyższymi; dlatego pozostaje **EKSPERYMENTALNY**: tylko własne, zaufane lub syntetyczne pliki, nie do nieograniczonego przetwarzania plików prywatnych ani nieznanych. Izolacja awarii (osobny proces) jest warunkiem zdjęcia statusu eksperymentalnego.
5. CVE-2026-64831 (dekoder Vulkan HEVC): rozliczone w D-065 (poprawka w przodkach lokalnego buildu; aplikacja nie wybiera Vulkan). Toolchain FFmpeg **nie jest aktualizowany automatycznie**; manifest pomiarowy obejmuje teraz biblioteki natywne (sekcja `natives`: DLL, archiwum, zestaw nagłówków).
6. Dystrybucja FFmpeg (LGPL) pozostaje poza zakresem (D-064).

## Konsekwencje

* Jedyne FFI FFmpeg nadal w `crates/player-ffmpeg` (`ffi.rs`, `lib.rs`, `mux.rs`); `unsafe` wpisany w UNSAFE_INVENTORY.
* Pozostałe ryzyko: TOCTOU między sprawdzeniem sumy a załadowaniem DLL (L-82); odczyt sekwencyjny remuxu rośnie z położeniem ostatniego fragmentu (L-83).
