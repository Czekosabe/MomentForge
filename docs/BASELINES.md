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

## Odwzorowanie hashy po jednorazowym przepisaniu lokalnej historii (Task 009, 2026-12-02)

Za zgodą właściciela przepisano pięć lokalnych, nieopublikowanych commitów (usunięcie trailera współautorstwa; autor i committer = `Czekosabe` z adresem GitHub noreply). Treść drzew plików była identyczna (porównane hashe drzew); następnie, za osobną zgodą właściciela, w całej nieopublikowanej historii zredagowano szczegóły stanu systemu operacyjnego z dokumentacji (zmieniły się wyłącznie pliki Markdown; kod i wyniki pomiarów bez zmian), co zmieniło hashe — tabela podaje hash pierwotny i hash opublikowany. Wiersz „Phase 00 baseline commit” powyżej wskazuje nowy hash. Kopia sprzed przepisania: lokalna gałąź `backup/pre-rewrite` (nie jest publikowana).

| Hash sprzed Task 009 | Hash opublikowany | Temat |
|---|---|---|
| `c04d817` | `4c61ca5` | `docs: establish MomentForge project foundation` |
| `c7f33a8` | `af45b21` | `feat(poc): establish validated measurement harness and quality gates` |
| `2db83a9` | `9bc7493` | `feat(poc): validate video capture lifecycle and frame scheduling` |
| `7232f03` | `08a9a6f` | `feat(poc): complete validated capture and process isolation baseline` |
| `e876fed` | `2cfa405` | `feat(poc): establish hardware video encoding baseline` |
