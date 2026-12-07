# ADR 0054 — Bezpieczny dokładny seek i kontrakt publikacji smart rendering (D-127…D-130)

Status: **Przyjęty** (Task 022; smart rendering nadal eksperyment). Uzupełnia [ADR 0053](0053-experimental-smart-render-and-access-proof.md).

## Kontekst
Media Foundation dostarcza błędne klatki po seeku w strumieniu H.264 z odświeżaniem stopniowym (L-150). Walidator v2 miał luki (L-151, L-154), a CLI mogło zostawiać pliki robocze po zabiciu procesu.

## Decyzja
1. **Seek:** klasa dokładnego seeku z `edit_core::gop` (SEI punktów odzyskiwania). Odświeżanie stopniowe: dokładne dekodowanie sekwencyjne od klatki 0 w granicy 30 s; poza nią `ExactUnavailable` (bez klatki, z komunikatem). Nie zmieniamy silnika ani nie dodajemy nieograniczonej pamięci podręcznej.
2. **Walidator v2.1** jako nowe pliki; wynik wiąże się z operacją (identyfikator, SHA-256 źródła/wyniku przed i po, skrót planu, wersja i skróty skryptów); zapis atomowy; plik `.seal` czytany przez Rust.
3. **CLI:** plan → `.work-<id>` (marker właściciela pid + czas startu) → zamknięty kandydat → walidacja → sprawdzenie plomby i ponowne haszowanie → publikacja `hard_link` bez nadpisania. Procesy zewnętrzne tylko przypięte (SHA-256) i w Job Object (limity czasu, kill-on-close). Python/ffmpeg są wyłącznie narzędziami laboratoryjnymi; brak walidatora = odmowa.
4. Rekomendacja B: moduł pozostaje eksperymentalny.

## Konsekwencje
Bezpieczeństwo: brak publikacji bez ważnej plomby; odzyskiwanie po zabiciu (K1–K6). Koszt: walidacja ≈ 70 % całości (L-155). Ograniczenie seeku: L-157.
