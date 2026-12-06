# ADR 0046 — Dwufazowe sprawdzanie liczby commitów (DOC-07, D-091)

Status: **REKOMENDOWANY — poprawka bramki znaleziona przy publikacji zakresu `joint-task013-015-c`**. Data: 2026-12-06. Dotyczy `scripts/check-docs.ps1`, `scripts/check-publication.ps1`, `scripts/test-gates.ps1`.

## Problem

`PROJECT_STATE.md` deklaruje „Liczba commitów: N”, a DOC-07 porównywał N z rzeczywistą liczbą. Zakres publikacji jest niezmienny (skrót zakresu jest związany ze zgodą właściciela), więc ta sama treść nie mogła przejść obu faz: przed commitem wymagana jest liczba N−1 (stan bieżący), po commicie N. Faza `PrePush` kończyła się FAIL (DOC-07) mimo kompletu pozostałych kontroli.

## Decyzja

`check-docs.ps1 -CommitDelta 0|1` (domyślnie 0; inna wartość odrzucana). DOC-07 porównuje zadeklarowaną liczbę **dokładnie** z `rzeczywista + delta`. `check-publication.ps1` przekazuje 1 w fazie `PreCommit` (zadeklarowana liczba = liczba po guardowanym commicie) i 0 w `PrePush`. Zakres deklaruje liczbę po commicie. Porównanie pozostaje równością w obu fazach — bramka nie została osłabiona.

## Dowód

Negatywne testy D6–D10 w `test-gates.ps1`: N+1 przechodzi z deltą 1 i nie przechodzi z deltą 0; N nie przechodzi z deltą 1; delta 2 odrzucona.
