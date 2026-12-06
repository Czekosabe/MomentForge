# ADR 0038 — Strażnik zasobów RES-01 dla kosztownych operacji (D-083)

Status: **REKOMENDOWANY — realizacja Task 015**. Data: 2026-12-05. Dotyczy `scripts/resource-guard.ps1`, `scripts/test-resource-guard.ps1`, Q-21 w `quality.ps1`, `test-gates.ps1`.

## Decyzja

1. Kompilacje, pełne bramki i pomiary uruchamia się przez `resource-guard.ps1` (lub z kontrolą Q-21): **kryteria zarejestrowane z góry** — start wymaga ≥ 8192 MB dostępnej pamięci, commit ≤ 75 %, wolnego dysku (≥ 25 GiB dla ciężkich); **przerwanie** własnego procesu przy < 2560 MB dostępnej pamięci lub commit > 92 %.
2. Przerwane jest wyłącznie **własne drzewo procesów** zidentyfikowane przez PID + czas utworzenia (`taskkill /PID /T /F` po weryfikacji tożsamości); nigdy po nazwie, nigdy cudze procesy (gry, przeglądarki).
3. Kosztowne operacje są **sekwencyjne** (blokada pliku z tożsamością właściciela), `CARGO_BUILD_JOBS` domyślnie 4; brak automatycznych powtórzeń po przerwaniu (`-AcknowledgeStop` wymagany do ponowienia).
4. Zakaz: zamykania gier/aplikacji użytkownika, zmiany pliku stronicowania i globalnych ustawień systemu, ukrytego „czyszczenia pamięci”.
5. Przyczyna niedoboru pamięci w Task 014 **nie jest ustalona**; zgłoszono, że prawdopodobnie działała gra; nie obciążamy MomentForge bez dowodu — dlatego strażnik loguje stan systemu przed i po (`perf-results/task015/guard/resource-guard.jsonl`, poza Git).
