# ADR 0021 — Tożsamość klipu v2 (`fp2`): próbkowanie środka pliku, rozróżnienie egzemplarza od treści (D-062)

Status: **Rekomendowana, do przeglądu koordynatora** (agent, Task 011). Data: 2026-12-02. Uzupełnia [ADR 0018](0018-clip-identity-user-data-and-migrations.md).

## Kontekst

`fp1` (rozmiar + hash pierwszych i ostatnich 64 KiB) nie odróżnia dwóch plików o tym samym rozmiarze i identycznym początku oraz końcu, a różnym środku. Task 011, część B pkt 7, wymaga bezpieczeństwa tożsamości: niejednoznaczność nigdy nie scala danych użytkownika, bez haszowania całej biblioteki przy skanie.

## Decyzja

1. **`fp2-<rozmiar>-<hash>`:** rozmiar + hash 128-bitowy z: pierwszych 64 KiB, ostatnich 64 KiB i **do 16 bloków po 4 KiB z równomiernie rozmieszczonego środka** (`mid_offsets`: n = min(16, q−2), jeden wyśrodkowany blok dla q < 3, bloki nigdy się nie nakładają). Koszt odczytu stały i ograniczony (≤ 128 KiB + 64 KiB), niezależny od rozmiaru pliku (test: rzadki plik 3 GiB).
2. **`fp1-` jest tożsamością do ulepszenia** (`needs_upgrade`), a nie końcową; zmiana klucza `fp1 → fp2` (`rekey`) następuje **tylko z dowodem** (`same_file`: ta sama ścieżka, rozmiar i data modyfikacji jak w zapisie poprzedniego skanu); bez dowodu rekordy nie są przenoszone.
3. **Egzemplarz pliku a treść:** dane użytkownika są kluczowane tożsamością **treści**; kopie i dowiązania twarde widzą te same dane (świadomie); zastąpienie pliku innym filmem pod tą samą nazwą nie dziedziczy danych; zmiana nazwy zachowuje.
4. **Niejednoznaczność nie scala:** gdy dowodu brak, nowa tożsamość dostaje własny rekord; scalanie jest wyłącznie jawne.
5. **Miniatury:** klucz zawiera `uid` i datę modyfikacji, więc po usunięciu i ponownym dodaniu folderu miniatura może zostać użyta ponownie tylko dla tego samego pliku; test pilnuje, że nie pokazujemy miniatury innego filmu.

## Konsekwencje (ryzyko resztkowe, jawne)

Zmiana **wyłącznie w odstępie między próbkami** (np. kilka bajtów między blokami, ten sam rozmiar) nie zmienia `fp2` — to ograniczony koszt wobec haszowania całych plików. Skutek: wspólny znacznik ulubionego/gry dla dwóch plików różniących się tylko w odstępie (nie utrata danych). Zapisane w KNOWN_ISSUES. Pierwszy skan po ulepszeniu odczytuje ≤ ~200 KiB na plik z `fp1`.

## Weryfikacja

`crates/library/tests/identity_safety.rs` (10), `identity.rs` (5), `userdata.rs` (13), test mutacyjny (LIB-ID-R).
