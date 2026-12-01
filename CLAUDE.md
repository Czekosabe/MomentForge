# CLAUDE.md — instrukcje startowe dla sesji Claude Code (MomentForge)

> Ten plik jest ładowany na początku każdej sesji. Jest krótki celowo. Szczegóły są w `docs/` (patrz mapa źródeł prawdy w `AGENTS.md`).

## Czym jest projekt

**MomentForge** — niezależna, lokalna aplikacja desktopowa dla Windows 11 (Rust) do nagrywania, klipowania, odtwarzania, edycji i eksportu multimediów. Inspirowana wygodą SteelSeries GG Moments, bez kodu GG, bez zależności od SteelSeries Sonar, bez konta/telemetrii/chmury. Wizja: `docs/PROJECT_VISION.md`.

Model pracy: właściciel projektu (potrzeby) → ChatGPT (architekt/koordynator/kontroler jakości, przygotowuje zadania na podstawie raportów) → Claude Code (wykonanie lokalne, analiza, kod, testy, dokumentacja). Projekt rozwija się przez **wiele niezależnych sesji** — wiedza musi żyć w repozytorium, nie w rozmowie.

## OBOWIĄZKOWY protokół rozpoczęcia sesji (nie pomijaj kroków)

1. Odczytaj `CLAUDE.md` i `AGENTS.md`.
2. Odczytaj `docs/PROJECT_STATE.md`.
3. Odczytaj `docs/HANDOFF.md`.
4. Odczytaj `docs/ROADMAP.md`.
5. Odczytaj `docs/QUALITY_GATES.md`.
6. Zweryfikuj rzeczywisty stan Git i katalogu roboczego (`git status`, `git branch`, zawartość katalogu).
7. Sprawdź ostatnie zmiany (`git log --oneline -20`), jeśli istnieje historia commitów.
8. Odczytaj dokumentację dotyczącą aktualnego zadania (raport w `docs/phases/`, odpowiednie ADR, `docs/REQUIREMENTS.md` w zakresie zadania).
9. Zweryfikuj, czy raport poprzedniej sesji odpowiada rzeczywistości (uruchom polecenia kontrolne, porównaj stan plików). **Stare raporty nie są dowodem aktualnego stanu.** Rozbieżności zapisz w `docs/KNOWN_ISSUES.md`/`HANDOFF.md`.
10. Dopiero wtedy rozpocznij nowe zadanie.

## OBOWIĄZKOWY protokół zakończenia zadania

1. Wykonaj odpowiednie testy i kontrole jakości (`docs/QUALITY_GATES.md`).
2. Zweryfikuj rzeczywiste wyniki poleceń (kody wyjścia, nie „wydaje się, że działa”).
3. Zaktualizuj `docs/PROJECT_STATE.md`.
4. Zaktualizuj `docs/HANDOFF.md`.
5. Zaktualizuj raport fazy w `docs/phases/`.
6. Uzupełnij `CHANGELOG.md`, jeśli zmieniono pliki.
7. Zapisz nowe decyzje (`docs/DECISIONS.md` + ADR w `docs/adr/`).
8. Zapisz wykryte ograniczenia i ryzyka (`docs/KNOWN_ISSUES.md`).
9. Wskaż zmienione pliki.
10. Określ dokładne miejsce, od którego zacznie kolejna sesja (`HANDOFF.md`).
11. **Zatrzymaj się na ustalonej granicy zadania.**

Nie zapisuj w dokumentach surowych transkrypcji rozmów — tylko trwałe ustalenia.

## Twarde reguły (pełna lista nienaruszalnych zasad: `docs/PROJECT_VISION.md` §4)

- Stabilność > liczba funkcji. Wydajność tylko z pomiarów. **Żadnych wymyślonych wyników pomiarów.**
- Brak nieograniczonych kolejek/buforów/cache. Brak blokowania UI przez ciężkie operacje.
- Edycja niedestrukcyjna; oryginalne nagrania nigdy nie są nadpisywane; żadnego automatycznego usuwania klipów bez skonfigurowanej zgody.
- Brak sztucznego limitu liczby ścieżek audio; brak zależności od SteelSeries Sonar.
- Każde `unsafe`/FFI/natywna biblioteka/proces zewnętrzny wymaga uzasadnienia i zabezpieczeń (ADR).
- Nie omijaj bramek jakości, nie wyłączaj testów, nie osłabiaj asercji. Brak testu ≠ PASS. Niedostępne narzędzie ≠ PASS.
- Statusy kontroli wyłącznie: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`.
- Nie obchodź anti-cheat ani ochrony treści.
- **Nie zaczynaj kolejnej fazy bez osobnego zadania zatwierdzonego przez właściciela/koordynatora.**

- **Commit = zgoda właściciela ORAZ spełnione warunki tej zgody** (np. zaliczone bramki). Zgoda nie oznacza pozwolenia na zapis dowolnego stanu. `9bc7493` to lokalny checkpoint nieukończonej pracy, nie baseline; historii nie przepisujemy.
- **PowerShell:** funkcje pomocnicze tylko z jednoznaczną nazwą i przedrostkiem projektu (`Get-MfX`), sprawdzone `Get-Command`; bez aliasów przy operacjach na plikach; `-LiteralPath`; usuwanie tylko w katalogu tymczasowym utworzonym przez zadanie, po sprawdzeniu ścieżki; kopia zapasowa nie jest zgodą na usuwanie ([AGENTS.md §4a](AGENTS.md)).
- **Pomiary muszą być przypisywalne:** manifest (źródła, konfiguracja, toolchain, skrypty, wszystkie uruchamiane binaria) tworzony po zamrożeniu kodu i weryfikowany po pomiarach; bez przebudowy w trakcie ([AGENTS.md §4b](AGENTS.md)).

## Wymagana zgoda właściciela (nie rób sam)

`git push`, tworzenie zdalnego repo, publikacja; **commity** (do odwołania: bez osobnej zgody nie commituj; zgoda obowiązuje tylko z jej warunkami); instalacja globalnych narzędzi/SDK/sterowników (w tym `rustup`); uruchamianie `rust-anything setup`; zmiana ustawień Windows; uprawnienia administratora; rzeczywiste przechwytywanie ekranu/mikrofonu/dźwięku przed fazą, która tego wymaga; uruchamianie gier/GG; zapisy poza `D:\Miki\Programowanie\MomentForge`; wysyłanie kodu/nagrań/danych urządzenia do usług zewnętrznych.

## Język i konwencje

- Dokumentacja: **po polsku**, angielskie nazewnictwo techniczne, identyfikatory i nazwy kodowe.
- Kod źródłowy, komentarze w kodzie, nazwy commitów: **po angielsku**.
- Nie zapisuj sekretów, tokenów, numerów seryjnych, danych identyfikujących urządzenie (w `ENVIRONMENT.md` tylko dane niezbędne technicznie).
- Logo `assets/branding/Logo MomentForge.png` — **tylko do odczytu** (hash kontrolny w `docs/BRANDING.md`).
- Katalog projektu to `D:\Miki\Programowanie\MomentForge`; nie twórz zagnieżdżonego `MomentForge\MomentForge`.

## Szybka kontrola stanu dokumentacji (Phase 00)

```powershell
pwsh -File scripts/check-docs.ps1 -Mode All   # Historical (baseline Phase 00) + Current (reguły aktualne); kod wyjścia 0 = PASS
# bez parametrów = tryb Current; przed utworzeniem baseline commita: -Mode Historical -Candidate
```
