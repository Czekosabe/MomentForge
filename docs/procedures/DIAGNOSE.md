# DIAGNOSE — procedura diagnozy błędów i regresji (MomentForge)

**Kiedy:** błąd, niezaliczony test lub bramka, regresja wydajności, nieoczekiwany wynik pomiaru, zachowanie niezgodne z kontraktem (ADR, wymaganie, kryterium). **Nie** dla błędu o oczywistej, znanej przyczynie — wtedy wystarczą kroki 1, 7 i 8.

**Pierwszeństwo:** procedura nie zmienia żadnej zasady projektu. Obowiązują `CLAUDE.md`, `AGENTS.md` (§4 bezpieczeństwo pracy, §4a operacje na plikach), [EVIDENCE.md](EVIDENCE.md) (§4b–§4f: pomiary, generacje, zasoby), zakres autoryzacji zadania i budżet (`scripts/budget-ledger.ps1`). Diagnostyka nie poszerza dostępu do danych ani źródeł przechwytywania; kosztowne uruchomienia przez `resource-guard.ps1`/rejestr budżetu.

## Kroki

1. **Objaw i naruszony kontrakt.** Zapisz dokładnie, co się dzieje (komunikat, wartość, plik, kod wyjścia) i *który* kontrakt jest naruszony (identyfikator testu/kryterium/ADR/REQ). Odróżnij objaw od przypuszczalnej przyczyny. Wcześniejsze wyjaśnienia (także z raportów poprzednich sesji) są hipotezami, nie faktami ([PUBLICATION.md](PUBLICATION.md) §4c pkt 10).
2. **Szybka reprodukcja.** Zbuduj jedno polecenie, które odtwarza *ten* objaw i umie dać czerwony wynik: test jednostkowy na właściwym styku, test integracyjny, wywołanie CLI z kontrolowanym wejściem, odtworzenie zarejestrowanych zdarzeń (np. powtórka harmonogramu, migawki procesów, zapisane pakiety), porównanie dwóch konfiguracji/wersji (`mf-store.ps1 -Action Restore` + to samo wejście). Cel: < 60 s i deterministycznie — to cel, nie wymóg; dłuższa reprodukcja jest dopuszczalna, gdy krótsza nie zachowuje mechanizmu. Bez reprodukcji nie przechodź do poprawki — zapisz, co próbowano, i oznacz problem jako niezdiagnozowany.
3. **Minimalizacja.** Usuwaj po jednym elemencie (wejście, krok, konfigurację, długość osi czasu), uruchamiając reprodukcję po każdym cięciu; zostaw tylko to, bez czego objaw znika. Minimalny scenariusz staje się testem regresji.
4. **Hipotezy (gdy przyczyna nie jest oczywista).** Kilka uporządkowanych, falsyfikowalnych hipotez w formie: „jeśli przyczyną jest X, to zmiana Y usunie objaw / zmiana Z go nasili”. Bez przewidywania hipoteza jest odrzucana. Liczba wynika z problemu — nie wymyślaj hipotez na siłę dla prostego błędu.
5. **Eksperymenty rozróżniające.** Każdy eksperyment odpowiada konkretnemu przewidywaniu; zmieniaj jedną zmienną naraz. Preferuj test/asercję na granicy, która rozróżnia hipotezy, zamiast logowania wszystkiego.
6. **Pomiar przed optymalizacją.** Dla wydajności: najpierw pomiar bazowy (ten sam scenariusz, warunki zapisane), potem zmiana, potem ten sam pomiar. Przebieg deweloperski nie zastępuje oficjalnego ([EVIDENCE.md](EVIDENCE.md) §4b) i nie jest dowodem PASS; przed wnioskiem sprawdź listę kontrolną wiarygodności pomiaru (EVIDENCE.md).
7. **Minimalna poprawka i test regresji.** Najpierw test, który na nienaprawionym kodzie jest czerwony (jeśli czerwień wymuszono mutacją — potwierdź `diff`, że mutacja zadziałała), potem poprawka, potem zielony test. Jeśli brak właściwego styku dla testu, zapisz to jako ustalenie (KNOWN_ISSUES), zamiast pisać test pozorny. Asercji nie osłabia się (AGENTS.md §3 pkt 5).
8. **Weryfikacja pierwotnego scenariusza.** Uruchom reprodukcję z kroku 2 na niezminimalizowanym scenariuszu; potwierdź brak objawu i brak nowych regresji w sąsiednich testach oraz skutki poza diffem (formaty danych, skrypty bramek, dokumenty czytane przez kontrole; AGENTS.md §6a pkt 5). Zapisz trafną hipotezę w raporcie fazy.

## Problemy sporadyczne

Celem jest wyższa częstość reprodukcji, nie „czysty” przypadek: kontrolowana, z góry ograniczona liczba powtórzeń (zapisana przed serią), obciążenie, zawężenie okna czasowego, odtwarzanie zarejestrowanych zdarzeń, ograniczona instrumentacja. **Nie** powtarza się bramek ani pomiarów oficjalnych „do skutku” (QUALITY_GATES Q-22, [EVIDENCE.md](EVIDENCE.md) §4e) i nie „naprawia” zawodnego mechanizmu systemowego opóźnieniami ([PUBLICATION.md](PUBLICATION.md) §4c pkt 10).

## Instrumentacja tymczasowa

Każdy tymczasowy log/licznik oznacz unikalnym znacznikiem `MF-DIAG-<zadanie>-<krótki-id>` (np. `MF-DIAG-031-l240`). Przed zamrożeniem generacji i przed końcowym Strict: `git grep -n "MF-DIAG-"` musi być pusty — chyba że instrumentację świadomie przyjęto jako diagnostykę produktu (wtedy zmień nazwę na docelową i opisz ją w raporcie). Instrumentacja nie zapisuje danych osobistych ani pełnych prywatnych ścieżek.

## Dowody

Zachowuj polecenia, kody wyjścia, logi i dane reprodukcji w `perf-results/<zadanie>/diag/` (poza Git), z odwołaniem w raporcie fazy. Wyników diagnostycznych nie nadpisuje się i nie przedstawia jako pomiarów oficjalnych.

---

*Źródło i licencja:* procedura zaadaptowana (skrócona, przepisana i dostosowana do zasad MomentForge) z `skills/engineering/diagnosing-bugs/SKILL.md` w repozytorium [mattpocock/skills](https://github.com/mattpocock/skills/), commit `de544d8daf3a6da0c6e55fee8b0c136bef0b1b8e` (odczyt 2026-12-11). Oryginał: MIT License, Copyright (c) 2026 Matt Pocock — pełna nota licencyjna: [RETRO.md § Licencja źródła](RETRO.md#licencja-źródła).
