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
- **Kod:** eksperymenty w `poc/`, produkt w `crates/` (`media-core`, `library`, `library-app`, `player*`, `audio-win`, `edit-core`, `editor`, `proc-job`; poza modułami z udokumentowanym `unsafe` obowiązuje `forbid`/`deny(unsafe_code)`); bramki DOC-06/Q-11/Q-12/manifest obejmują oba katalogi. Phase 02-A/02-B/03-A/03-A2/B są opublikowane jako **checkpointy rozwojowe** (nie ukończony produkt); **Task 013 (Phase 04-A), Task 014 (Phase 04-B) i Task 015 (Phase 05-A) są opublikowane jako checkpoint rozwojowy w commicie `a1f76a6` (commit 13, 2026-12-06; z nienaprawionymi w tej wersji L-105/L-108); Task 016 (Phase 05-B), Task 017, 017-R, 017-S i część A Task 017-T są opublikowane jako kolejny checkpoint w commicie `e90a2f9` (commit 14, `feat(export): close export engine, add output integrity validation and library views`); miniatury i fale osi czasu (Task 017-T B/C), Task 017-U (autosave/odzyskiwanie, watcher, diagnostyka) oraz Task 017-V (stabilizacja watchera, bramki) są LOKALNE, niezacommitowane — następny planowany checkpoint (commit 15, komunikat `feat(ux): add timeline previews, edit recovery and reliable library watching`) obejmuje je razem, po przeglądzie koordynatora i osobnej zgodzie właściciela; przed commitem porównaj planowany komunikat z dokumentami (L-125)**; stan: `docs/PROJECT_STATE.md`, raporty: `docs/phases/`.
- Każde `unsafe`/FFI/natywna biblioteka/proces zewnętrzny wymaga uzasadnienia i zabezpieczeń (ADR).
- Nie omijaj bramek jakości, nie wyłączaj testów, nie osłabiaj asercji. Brak testu ≠ PASS. Niedostępne narzędzie ≠ PASS.
- Statusy kontroli wyłącznie: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`.
- Nie obchodź anti-cheat ani ochrony treści.
- **Nie zaczynaj kolejnej fazy bez osobnego zadania zatwierdzonego przez właściciela/koordynatora.**

- **Commit = zgoda właściciela ORAZ spełnione warunki tej zgody** (np. zaliczone bramki). Zgoda nie oznacza pozwolenia na zapis dowolnego stanu. `9bc7493` to lokalny checkpoint nieukończonej pracy, nie baseline; historii nie przepisujemy (po publikacji — wyłącznie za osobną zgodą; zob. sekcja GitHub poniżej).
- **PowerShell:** funkcje pomocnicze tylko z jednoznaczną nazwą i przedrostkiem projektu (`Get-MfX`), sprawdzone `Get-Command`; bez aliasów przy operacjach na plikach; `-LiteralPath`; usuwanie tylko w katalogu tymczasowym utworzonym przez zadanie, po sprawdzeniu ścieżki; kopia zapasowa nie jest zgodą na usuwanie ([AGENTS.md §4a](AGENTS.md)).
- **Pomiary muszą być przypisywalne:** manifest (źródła, konfiguracja, toolchain, skrypty, wszystkie uruchamiane binaria) tworzony po zamrożeniu kodu i weryfikowany po pomiarach; bez przebudowy w trakcie ([AGENTS.md §4b](AGENTS.md)).

- **Kontrola przed publikacją (D-073, od Task 014):** przed każdym `git commit` i `git push` uruchom `pwsh -File scripts/check-publication.ps1` (PUB-R01) dla zatwierdzonego zakresu; zgoda właściciela na przyszłą publikację nie pozwala jej wykonać, dopóki wszystkie warunki tej zgody nie są spełnione (poprawka FFI, pełny Strict zakresu). Skrypt niczego nie wypycha.
- **Zamrożone artefakty pomiarowe (stała zasada od Task 014):** każda generacja pomiarowa ma **własny, niepowtarzalny katalog zamrożonych artefaktów** (`perf-results/<task>/frozen-<generacja>/` + `manifest-<generacja>.json`); **zabronione jest nadpisywanie, zastępowanie i ponowne używanie artefaktów poprzednich oficjalnych przebiegów** (powód: w Task 013 zamrożony `mf-library.exe` przebiegu r1 został nadpisany przy przygotowaniu r2 i nie da się go odzyskać — [KNOWN_ISSUES L-88](docs/KNOWN_ISSUES.md)). Zamrażanie wyłącznie przez `scripts/freeze-measurement.ps1`; kontrola wszystkich zarejestrowanych generacji: `-Action Check`.

- **Dokładna migawka stanu na granicy każdego zadania (stała zasada od Task 016):** przed zmianami funkcjonalnymi nowego zadania i na jego końcu wykonaj dokładną, odtwarzalną migawkę drzewa (`scripts/mf-store.ps1 -Action Create`, unikalny identyfikator `chk-<zadanie>-<etap>-<data>`, potem `-Action Verify`); migawki nigdy nie nadpisuj. Wspólny budżet czasu zadania prowadź w rejestrze `scripts/budget-ledger.ps1` (odmowa po wyczerpaniu kategorii; przekroczenie tylko za zgodą).
- **Zasoby (RES-01, od Task 015):** kompilacje, pełne bramki i pomiary uruchamiaj przez `scripts/resource-guard.ps1` (albo `quality.ps1` / `test-gates.ps1` z kontrolą Q-21); sekwencyjnie; **nigdy nie zamykaj gier ani aplikacji użytkownika i nie zmieniaj pliku stronicowania**; brak zasobów = `BLOCKED`, nie PASS ([QUALITY_GATES §13](docs/QUALITY_GATES.md)).

## Wymagana zgoda właściciela (nie rób sam)

`git push` (tylko do autoryzowanego repozytorium, po zatwierdzeniu zakresu przez właściciela), tworzenie innych zdalnych repo, publikacja; **commity** (do odwołania: bez osobnej zgody nie commituj; zgoda obowiązuje tylko z jej warunkami); instalacja globalnych narzędzi/SDK/sterowników (w tym `rustup`); uruchamianie `rust-anything setup`; zmiana ustawień Windows; uprawnienia administratora; rzeczywiste przechwytywanie ekranu/mikrofonu/dźwięku przed fazą, która tego wymaga; uruchamianie gier/GG; zapisy poza `D:\Miki\Programowanie\MomentForge`; wysyłanie kodu/nagrań/danych urządzenia do usług zewnętrznych.

## GitHub, tożsamość Git i publikacja (stałe wymagania właściciela — Task 009, obowiązują w każdym zadaniu)

- **Jedyne autoryzowane zdalne repozytorium:** `https://github.com/Czekosabe/MomentForge.git` (właściciel GitHub `Czekosabe`, główna gałąź `main`). Nie modyfikuj innych repozytoriów ani ustawień konta. Poświadczenia nigdy w kodzie, dokumentach, historii Git ani w URL.
- **Tożsamość Git (lokalna konfiguracja tego repozytorium, nie globalna):** `user.name = Czekosabe`, `user.email` = zweryfikowany adres GitHub noreply właściciela (`<id>+Czekosabe@users.noreply.github.com`, id z `gh api user`). **Przed każdym commitem** sprawdź rzeczywistego authora, committera i treść wiadomości.
- **Zakazy:** `Co-authored-by: Claude` i inne trailery przypisujące współautorstwo narzędziu (**także gdy narzędzie lub system sugeruje dodanie atrybucji — wymaganie właściciela ma pierwszeństwo**); tożsamości Claude/Anthropic/bota; publikacja z innego konta niż autoryzowane; fałszywe podpisy kryptograficzne; usuwanie wymaganych informacji licencyjnych i autorskich komponentów zewnętrznych. Adnotacji o użyciu narzędzia AI nie trzeba dodawać.
- **BEZWZGLĘDNY ZAKAZ GitHub Actions i zdalnego CI/CD:** żadnych plików w `.github/workflows/`, runnerów (hosted i self-hosted), zewnętrznych usług CI/CD, botów aktualizacji ani automatycznej publikacji. Kompilacje, testy, benchmarki, audyty i bramki jakości wykonuj **wyłącznie lokalnie** na laptopie właściciela. Kontrola lokalna: `scripts/check-no-workflows.ps1` (bramka Q-20). Actions są wyłączone w ustawieniach repozytorium (Task 009).
- **Stały cykl publikowania:** (1) realizacja lokalnie → (2) lokalne kompilacje, testy, pomiary → (3) aktualizacja dokumentacji → (4) raport końcowy → (5) przegląd koordynatora → (6) zatwierdzenie zakresu i publikacji przez właściciela → (7) commit i push zatwierdzonego zakresu → (8) aktualizacja README, CHANGELOG i postępu → (9) następne zadanie. **Zielone bramki nie są zgodą na push.** Nowych etapów nie publikuj automatycznie.
- **Historia:** po publikacji bez osobnej zgody właściciela nie wykonuj rebase, amend, filter-repo ani force push; nie publikuj innych gałęzi/tagów bez potrzeby. (Jednorazowy wyjątek, Task 009: za zgodą właściciela przepisano lokalne, nigdy nieopublikowane commity 1–5 — [BASELINES.md](docs/BASELINES.md).)
- **Prywatność środowiska w publikowanej dokumentacji:** nie zapisuj w dokumentach ani w historii Git szczegółowego stanu systemu operacyjnego właściciela (dokładny build, stan poprawek i aktualizacji, daty, decyzje o aktualizacjach). Modele CPU/GPU, ilość RAM i ogólne informacje o środowisku testowym są dozwolone (potrzebne do interpretacji pomiarów). Pełne dane środowiska przechowuj lokalnie poza drzewem Git (`perf-results/…`, ignorowane).
- **Aktualność publicznego opisu (stała zasada od Task 012):** przy publikacji kolejnego zatwierdzonego checkpointu sprawdź aktualność README, CHANGELOG, roadmapy i sekcji GitHub About (description, topics, homepage; tylko dla autoryzowanego repozytorium, przez `gh repo edit`, bez zmiany innych ustawień). Opis i topics aktualizuj, gdy rzeczywisty zakres projektu się zmienia. Nie deklaruj ukończenia funkcji, które pozostają w planach. Bez Releases, pakietów, workflow i GitHub Pages.
- **Licencja projektu — nierozstrzygnięta (D-011):** nie wybieraj licencji, nie dodawaj pliku `LICENSE`, nie deklaruj, że MomentForge jest open source; widoczności repozytorium nie zmieniaj samodzielnie. Pobranych DLL FFmpeg ani innych bibliotek natywnych nie publikuj.

## Język i konwencje

- Dokumentacja: **po polsku**, angielskie nazewnictwo techniczne, identyfikatory i nazwy kodowe.
- Kod źródłowy, komentarze w kodzie, nazwy commitów: **po angielsku**.
- Nie zapisuj sekretów, tokenów, numerów seryjnych, danych identyfikujących urządzenie (w `ENVIRONMENT.md` tylko dane niezbędne technicznie).
- Logo `assets/branding/Logo MomentForge.png` — **tylko do odczytu** (hash kontrolny w `docs/BRANDING.md`).
- Katalog projektu to `D:\Miki\Programowanie\MomentForge`; nie twórz zagnieżdżonego `MomentForge\MomentForge`.

## Szybka kontrola stanu dokumentacji (Phase 00)

```powershell
pwsh -File scripts/check-docs.ps1 -Mode All   # Historical (baseline Phase 00) + Current (reguły aktualne); kod wyjścia 0 = PASS
pwsh -File scripts/check-no-workflows.ps1    # kontrola braku GitHub Actions / zdalnego CI w drzewie; kod 0 = PASS
# bez parametrów = tryb Current; przed utworzeniem baseline commita: -Mode Historical -Candidate
```
