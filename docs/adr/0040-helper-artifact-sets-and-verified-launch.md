# ADR 0040 — Zestawy artefaktów i zweryfikowane uruchomienie `mf-mediahelper` (D-085)

Status: **REKOMENDOWANY — realizacja Task 016**. Data: 2026-12-05. Dotyczy `crates/editor/src/helperguard.rs`, `isolated.rs`, `crates/proc-job`, `scripts/write-artifact-manifest.ps1`. Częściowo zamyka L-95.

## Decyzja

1. Każdy build ma **zestaw artefaktów** `mf-artifacts.txt` (`set: <id>` + `SHA256  nazwa`) dla `mf-mediahelper`, `mf-library`, `mf-edittool`; nie ma jednego skrótu „na zawsze”.
2. Helper uruchamiany jest tylko ze ścieżki **bezwzględnej**, bez reparse points na ścieżce, wpisany w manifeście; plik otwierany **raz** z `FILE_SHARE_READ`, hashowany przez
   uchwyt i **trzymany otwarty** do końca życia `VerifiedHelper` (zamknięcie okna TOCTOU w zakresie podmiany/zapisu pliku). Katalog roboczy helpera = jego katalog.
3. Brak lub niezgodność manifestu → odmowa przed uruchomieniem, czytelny komunikat; brak cichego powrotu do procesu okna.

## Czego to NIE jest

Manifest to **powiązanie integralności z buildem, nie podpis**: nie broni przed kimś, kto może zapisywać w katalogu aplikacji (zmieni też manifest). Job Object **nie jest piaskownicą**;
helper działa z uprawnieniami użytkownika, bez administratora. Pełne rozstrzygnięcie: instalator z podpisanymi binariami i niezapisywalnym katalogiem (poza zakresem).

## Konsekwencje

Po każdym ręcznym `cargo build` trzeba uruchomić `write-artifact-manifest.ps1` (`launch-editor-demo.ps1` i `freeze-measurement.ps1` robią to same). Dowód: 6 testów `helperguard`, test integracyjny, FFI-R02.
