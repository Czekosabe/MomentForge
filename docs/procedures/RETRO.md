# RETRO — krótka retrospektywa po zadaniu (MomentForge)

**Kiedy:** na końcu każdego zadania, po bramkach i przed raportem końcowym. **Wynik:** maksymalnie 10 linii istotnych wniosków w raporcie fazy (sekcja „Retrospektywa”); nie przepisuj przebiegu sesji.

**Granice:** retrospektywa może **rekomendować** zmiany; nie autoryzuje przebudowy instrukcji (`CLAUDE.md`, `AGENTS.md`), bramek, kryteriów ani kontraktów — to wymaga osobnej decyzji koordynatora. Nie zmienia budżetu ani zakresu zadania.

## Kategorie (sprawdź każdą, zapisz tylko to, co istotne)

1. **Nawigacja** — gdzie szukanie informacji kosztowało najwięcej (pliki, ukryte zależności między dokumentami/skryptami)? Czy pomógłby jeden odsyłacz w miejscu, które agent i tak czyta?
2. **Brakujące kontrole automatyczne** — jaki błąd agenta mogła wykryć kontrola (test, `check-docs`, `quality.ps1`, `test-gates`, skrypt)? Najpierw sprawdź, czy kontrola już istnieje, ale nie jest uruchamiana lub jest zepsuta — to jest ustalenie, nie powód do nowej.
3. **Ekonomia narzędzi** — które wywołania były kosztowne (czas, budżet, kontekst) i jak je skrócić bez utraty siły dowodu (np. zawężony przypadek zamiast pełnego przebiegu w pracy deweloperskiej)?
4. **Nieefektywne instrukcje** — zasady, które nie zmieniły zachowania, powtarzają się w kilku dokumentach albo są sprzeczne; reguły mechaniczne, które powinny stać się testem.
5. **Dostęp do informacji** — czego zabrakło (log, dowód, narzędzie tylko do odczytu, zapis decyzji), żeby działać szybciej i pewniej?

## Zasada nadrzędna

Powtarzalny błąd **mechaniczny** (stały wzorzec, zakazane API, położenie pliku, format dokumentu, liczba commitów) usuwa się kontrolą automatyczną z testem negatywnym, a nie kolejnym akapitem instrukcji. Instrukcje zostawia się dla decyzji wymagających oceny. Klasa błędu, która wystąpiła co najmniej dwa razy, jest usuwana na najwyższym możliwym poziomie: architektura → typy → kontrola, której komunikat wskazuje właściwe rozwiązanie → dopiero na końcu tekst ([AGENTS.md §6a pkt 6](../../AGENTS.md#6a-procedury-robocze-weryfikacja-kryteriów-i-przegląd-od-task-031-d-219d-221)); przy przeglądzie instrukcji klasyfikuj zdania: powtarza kod lub kontrolę (usuń) / da się wymusić kontrolą (zamień, z dowodem wykrywania) / wymaga oceny (zostaw, krótko). Inspiracja: pstack `correct`, `no-prose` ([EXTERNAL_INSPIRATIONS §10](../research/EXTERNAL_INSPIRATIONS.md)).

## Format w raporcie fazy

```text
Retrospektywa (RETRO.md):
- [kategoria] obserwacja → rekomendacja (kontrola / odsyłacz / usunięcie instrukcji / brak działania)
```

---

*Źródło:* procedura zaadaptowana (skrócona, przepisana i dostosowana do zasad MomentForge) z `skills/engineering/retro/SKILL.md` w repozytorium [mattpocock/skills](https://github.com/mattpocock/skills/), commit `de544d8daf3a6da0c6e55fee8b0c136bef0b1b8e` (odczyt 2026-12-11). Dwuosiowy przegląd niezależny (AGENTS.md §6a) jest inspirowany `skills/engineering/code-review/SKILL.md` z tego samego commita. Pluginu nie instalowano.

## Licencja źródła

Fragmenty procedur `DIAGNOSE.md`, `RETRO.md` i zasady przeglądu dwuosiowego są adaptacją materiałów objętych następującą licencją:

```text
MIT License

Copyright (c) 2026 Matt Pocock

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Licencja dotyczy zaadaptowanych fragmentów, nie całego projektu MomentForge (licencja projektu nierozstrzygnięta, D-011).
