# ADR 0041 — Rozstrzyganie tabeli możliwości w czasie działania (D-086)

Status: **REKOMENDOWANY — realizacja Task 016**. Data: 2026-12-05. Rozszerza ADR 0036 (D-081). Dotyczy `crates/export-core/src/caps.rs`, `crates/editor/src/export.rs` (`probe_environment`).

## Decyzja

1. `Capabilities::builtin()` = dowody z komputera dowodowego i buildu FFmpeg `n8.1.3`. `Capabilities::resolve(&Environment)` **wycofuje** kodery nieobecne w buildzie lub niestartujące
   (próbne kodowanie 0,1 s, limit 3 s na koder) i degraduje „verified” → „not verified” przy innej wersji FFmpeg. Okno i CLI używają tej samej ścieżki.
2. Zweryfikowane (tabela): MP4 i MKV × H.264 i HEVC + AAC. WebM, AV1, Opus: **niezweryfikowane** (build zawiera `libaom-av1`, `libsvtav1`, `libvpx-vp9`, `libopus` — stare teksty „brak kodera” były nieprawdziwe).
3. `hevc_mf` nie startuje na komputerze dowodowym i jest wycofywany w czasie działania. Bez twierdzeń o Main10/HDR; źródło HEVC/10-bit/HDR → odmowa, bez niejawnej konwersji HDR→SDR i bez cichej zmiany kodeka/kontenera.
4. HEVC w MP4 dostaje znacznik `hvc1`.

## Konsekwencje

Zmiana stanu wpisu tylko ze scenariuszem (EXP-CAP-01/EXP-FMT-01). Wynik nie jest obietnicą dla każdego GPU.
