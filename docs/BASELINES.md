# BASELINES — niezmienne stany bazowe repozytorium

Źródło prawdy dla hashy commitów-baseline. Plik powstaje **po** baseline commicie (hash commita nie może znajdować się w jego własnej zawartości), dlatego nie jest linkowany z dokumentów należących do baseline. `scripts/check-docs.ps1 -Mode Historical` czyta stąd hash i sprawdza **wypakowany commit**, a nie bieżące drzewo robocze (decyzja D-014, [QUALITY_GATES.md §2](QUALITY_GATES.md#2-bramki-dokumentacyjne-scriptscheck-docsps1--dwa-jawne-zakresy-d-014)).

Format wiersza (parsowany przez skrypt, nie zmieniać): `Phase 00 baseline commit: <40 znaków hex>`.

Phase 00 baseline commit: 4c61ca5eb0e506280a2600e99c6ed79c44f309f8

| Pole | Wartość |
|---|---|
| Temat commita | `docs: establish MomentForge project foundation` |
| Data utworzenia | 2026-11-30 |
| Zgoda właściciela | D-012 (zgoda udzielona w sesji Task 002; commit wyłącznie nazwanych plików, bez `git add .`, bez push) |
| Rodzice | brak (commit-korzeń) |
| Liczba plików w commicie | 30 (dokumentacja, `scripts/check-docs.ps1`, konfiguracja repozytorium i oficjalne logo) |
| SHA-256 logo w commicie | `DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9` (zgodny z plikiem roboczym) |
| Zawartość | brak kodu Rust, brak `*.toml`, brak `Cargo.lock` |
| Zdalne repozytorium | brak; nic nie opublikowano |
