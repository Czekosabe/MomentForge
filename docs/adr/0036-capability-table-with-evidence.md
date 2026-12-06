# ADR 0036 — Tabela możliwości z dowodem i wybór kodera (D-081)

Status: **REKOMENDOWANY — realizacja Task 015**. Data: 2026-12-05. Dotyczy `crates/export-core/src/caps.rs`.

## Decyzja

1. Każda możliwość (kodek × tryb jakości × kontener × sprzęt) ma stan **`Verified(<id scenariusza>)` / `NotVerified` / `Unsupported(<powód>)`**. Panel oferuje wyłącznie `Verified`; niezweryfikowane są wymienione jako „niedostępne w tej wersji”, a żądanie spoza tabeli (CLI) jest odrzucane przed kodowaniem.
2. Stan zmienia się **tylko** razem ze scenariuszem, który go uzasadnia (zapisany w kodzie id dowodu). Do pomiarów weryfikujących istnieje przełącznik `--experimental-capabilities` (wyłącznie `mf-edittool`; wynik oznaczony `experimental:true`); aplikacja go nie używa.
3. Koder `auto` = pierwszy zweryfikowany wpis dla kodeka w kolejności preferencji (NVENC, potem Media Foundation); **brak cichej zmiany kodera w trakcie** (awaria = błąd).
4. „Sprzętowo” wolno pisać tylko z dowodem licznika silnika GPU (`engtype_VideoEncode`, ≥ 3 niezerowe próbki): NVENC H.264 — ENC-01 (Task 014); Media Foundation — nie wykazane na maszynie testowej.
5. AV1 i WebM nie są obiecywane (brak kodera/muxera w LGPL buildzie); HEVC/MKV oferowane dopiero po zweryfikowaniu (zob. wyniki Task 015, PHASE_05_A §8).
