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
- **Kod:** eksperymenty w `poc/`, produkt w `crates/` (`media-core`, `library`, `library-app`, `player*`, `audio-win`, `edit-core`, `editor`, `proc-job`, `game-discovery`; poza modułami z udokumentowanym `unsafe` obowiązuje `forbid`/`deny(unsafe_code)`); bramki DOC-06/Q-11/Q-12/manifest obejmują oba katalogi. Phase 02-A/02-B/03-A/03-A2/B są opublikowane jako **checkpointy rozwojowe** (nie ukończony produkt); **Task 013 (Phase 04-A), Task 014 (Phase 04-B) i Task 015 (Phase 05-A) są opublikowane jako checkpoint rozwojowy w commicie `a1f76a6` (commit 13, 2026-12-06; z nienaprawionymi w tej wersji L-105/L-108); Task 016 (Phase 05-B), Task 017, 017-R, 017-S i część A Task 017-T są opublikowane jako kolejny checkpoint w commicie `e90a2f9` (commit 14, `feat(export): close export engine, add output integrity validation and library views`); miniatury i fale osi czasu (Task 017-T B/C), Task 017-U (autosave/odzyskiwanie, watcher, diagnostyka) oraz Task 017-V (stabilizacja watchera, bramki) są opublikowane jako checkpoint rozwojowy w commicie `0b20bed` (commit 15, 2026-12-06, `feat(ux): add timeline previews, edit recovery and reliable library watching`; potwierdzone niezależnie na GitHub: autor i committer Czekosabe, 59 plików, brak trailerów; zaakceptowany przez koordynatora jako etap rozwojowy biblioteki i edytora, nie gotowość produkcyjna); Task 018 (`docs/phases/PRACTICAL_MEDIA_VALIDATION.md`) i Task 019 (`docs/phases/PRACTICAL_REFINEMENT.md`) są publikowane razem jako commit 16 (`feat: refine media editing, application styling and development workflow`) po zaliczeniu wszystkich bramek (D-113); przed każdym commitem porównaj komunikat z dokumentami (L-125)**; stan: `docs/PROJECT_STATE.md`, raporty: `docs/phases/`.
- Każde `unsafe`/FFI/natywna biblioteka/proces zewnętrzny wymaga uzasadnienia i zabezpieczeń (ADR).
- Nie omijaj bramek jakości, nie wyłączaj testów, nie osłabiaj asercji. Brak testu ≠ PASS. Niedostępne narzędzie ≠ PASS.
- Statusy kontroli wyłącznie: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`.
- Nie obchodź anti-cheat ani ochrony treści.
- **Nie zaczynaj kolejnej fazy bez osobnego zadania zatwierdzonego przez właściciela/koordynatora.**

- **Commit = akceptacja zakresu przez koordynatora (od D-109; wcześniej: zgoda właściciela) ORAZ spełnione wszystkie kontrole i warunki** (np. zaliczone bramki). Zgoda nie oznacza pozwolenia na zapis dowolnego stanu. `9bc7493` to lokalny checkpoint nieukończonej pracy, nie baseline; historii nie przepisujemy (po publikacji — wyłącznie za osobną zgodą; zob. sekcja GitHub poniżej).
- **PowerShell:** funkcje pomocnicze tylko z jednoznaczną nazwą i przedrostkiem projektu (`Get-MfX`), sprawdzone `Get-Command`; bez aliasów przy operacjach na plikach; `-LiteralPath`; usuwanie tylko w katalogu tymczasowym utworzonym przez zadanie, po sprawdzeniu ścieżki; kopia zapasowa nie jest zgodą na usuwanie ([AGENTS.md §4a](AGENTS.md)).
- **Pomiary muszą być przypisywalne:** manifest (źródła, konfiguracja, toolchain, skrypty, wszystkie uruchamiane binaria) tworzony po zamrożeniu kodu i weryfikowany po pomiarach; bez przebudowy w trakcie ([AGENTS.md §4b](AGENTS.md)).

- **Kontrola przed publikacją (D-073, od Task 014):** przed każdym `git commit` i `git push` uruchom `pwsh -File scripts/check-publication.ps1` (PUB-R01) dla zatwierdzonego zakresu; zgoda właściciela na przyszłą publikację nie pozwala jej wykonać, dopóki wszystkie warunki tej zgody nie są spełnione (poprawka FFI, pełny Strict zakresu). Skrypt niczego nie wypycha.
- **Zamrożone artefakty pomiarowe (stała zasada od Task 014):** każda generacja pomiarowa ma **własny, niepowtarzalny katalog zamrożonych artefaktów** (`perf-results/<task>/frozen-<generacja>/` + `manifest-<generacja>.json`); **zabronione jest nadpisywanie, zastępowanie i ponowne używanie artefaktów poprzednich oficjalnych przebiegów** (powód: w Task 013 zamrożony `mf-library.exe` przebiegu r1 został nadpisany przy przygotowaniu r2 i nie da się go odzyskać — [KNOWN_ISSUES L-88](docs/KNOWN_ISSUES.md)). Zamrażanie wyłącznie przez `scripts/freeze-measurement.ps1`; kontrola wszystkich zarejestrowanych generacji: `-Action Check`.

- **Dokładna migawka stanu na granicy każdego zadania (stała zasada od Task 016):** przed zmianami funkcjonalnymi nowego zadania i na jego końcu wykonaj dokładną, odtwarzalną migawkę drzewa (`scripts/mf-store.ps1 -Action Create`, unikalny identyfikator `chk-<zadanie>-<etap>-<data>`, potem `-Action Verify`); migawki nigdy nie nadpisuj. Wspólny budżet czasu zadania prowadź w rejestrze `scripts/budget-ledger.ps1` (odmowa po wyczerpaniu kategorii; przekroczenie tylko za zgodą).
- **Zasoby (RES-01, od Task 015):** kompilacje, pełne bramki i pomiary uruchamiaj przez `scripts/resource-guard.ps1` (albo `quality.ps1` / `test-gates.ps1` z kontrolą Q-21); sekwencyjnie; **nigdy nie zamykaj gier ani aplikacji użytkownika i nie zmieniaj pliku stronicowania**; brak zasobów = `BLOCKED`, nie PASS ([QUALITY_GATES §13](docs/QUALITY_GATES.md)).

## Polityka właściciela od 2026-12-07 (D-109; nadrzędna wobec starszych zapisów o zgodach na commit i push)

Właściciel zatwierdza ogólne plany zadań, **nie** rutynowe operacje; decyzje techniczne należą do koordynatora i agenta wykonawczego. Odwołany jest wymóg ręcznego `check-publication.ps1 -Action Approve`, fraz `PUBLIKUJ …` i dodatkowego potwierdzania commitów i pushów: zakresy zaakceptowane przez koordynatora i zgodne z zatwierdzonym planem publikuje się samodzielnie **po zaliczeniu wszystkich wymaganych kontroli** (integralność zakresu, pełne bramki jakości, kontrola prywatności, autor Czekosabe, brak trailerów, zakaz GitHub Actions, brak przepisywania publicznej historii). Pytaj właściciela tylko o istotne rozszerzenia zakresu, działania nieodwracalne, dodatkowy dostęp do prywatnych danych i rzeczywiste ograniczenia wymagające jego udziału. **Mechanizm dostosowany (Task 019, D-112, [ADR 0052](docs/adr/0052-delegated-publication-authorization.md)):** nieinteraktywna `pwsh -File scripts/check-publication.ps1 -Action Authorize -Scope <id> -DelegationDecision D-109 -CoordinatorAcceptance "<gdzie zapisano>" -CommitMessageFile <plik>` wydaje rekord `delegated` dopiero po zaliczeniu wszystkich kontroli (zakres i skrót, aktualny zdalny HEAD, wiadomość, tożsamość, prywatność, Actions, docs, pełny Strict dla tego drzewa); PrePush wymaga jednego commita o identycznej wiadomości. Nie fałszuj rekordów i nie obchodź zabezpieczeń; jeśli runtime Claude Code wymaga interakcji właściciela — nie obchodź jej. **Publikacja Task 018+019 tylko po zaliczeniu wszystkich bramek (D-113; opublikowane jako `9be9442`). Task 020 (`docs/phases/SEEK_SMART_UX.md`) jest opublikowany jako commit 17 `f77697a` `feat: improve playback responsiveness and desktop workflow`; Task 021 (`docs/phases/SAFE_SMART_RENDERING.md`: wspólny dowód punktów dostępu `edit_core::gop`, walidator smart rendering v2, eksperymentalny moduł CLI `poc/smart-render`) jest publikowany jako commit 18 `feat(media): add verified experimental smart rendering and safe GOP access` po zaliczeniu bramek; smart rendering NIE jest funkcją produktu (D-120, D-125). Task 022 jest opublikowany jako commit 19 `a3d701c`; Task 023 (`docs/phases/ADVANCED_LIBRARY_ORGANIZATION.md`: tagi, notatki, kolekcje ręczne i inteligentne, grupowanie, operacje zbiorcze) jest opublikowany jako commit 20 `4fcca4e` `feat(library): add smart collections, tags and advanced clip organization`; Task 024 (`docs/phases/EXTENDED_MEDIA_COMPATIBILITY.md`: HEVC jako źródło zapisu szybkiego i eksportu, integralność dowodu publikacji L-168, bramka czasowa Q-22) jest publikowany jako commit 21 `feat(media): extend HEVC source compatibility and harden publication evidence` po zaliczeniu bramek (dowód Strict jest związany z drzewem i z HEAD; nie obchodź go); domknięcie Task 024 (weryfikacja końcowa, L-178 otwarte jako udokumentowane ograniczenie eksperymentalnego odtwarzania HEVC, `docs/phases/EXTENDED_MEDIA_COMPATIBILITY.md` §18) jest publikowane jako commit 22 `fix(gates): finalize Task 024 verification and harden publication evidence`. Task 025 (`docs/phases/GAME_DISCOVERY.md`: silnik wykrywania gier `crates/game-discovery`, CLI `mf-gamedisc`, bez nagrywania i bez integracji z UI; ADR 0057) jest publikowany jako commit 23 `feat(discovery): add evidence-based game discovery engine` po warunkowej akceptacji koordynatora (ograniczenia L-184…L-188; rzeczywisty test gry NOT RUN — warunek wejściowy przed integracją z nagrywaniem, D-149). Task 026 (Phase 06-A: fundament silnika nagrywania `crates/recording-core`, wyłącznie źródła syntetyczne, D-152/D-153, ADR 0058, `docs/phases/RECORDING_CORE_FOUNDATION.md`) wykonano na polecenie właściciela z 2026-12-08, a po przeglądzie i weryfikacji końcowej koordynatora (2026-12-09, D-154: ograniczony kierunek, backend testowy FFmpeg/NVENC, bez ostatecznego formatu, licencji FFmpeg i IPC) jest publikowany jako commit 24 `feat(recording): add synthetic recording core foundation` po zaliczeniu bramek; Task 027 (Phase 06-B: przechwytywanie jednego okna utworzonego przez własny proces testowy przez Windows Graphics Capture, `crates/capture-win`, ADR 0059, `docs/phases/WINDOW_CAPTURE_INTEGRATION.md`) wykonano na polecenie koordynatora z 2026-12-09 i po jego warunkowej akceptacji (D-162; L-205 otwarte, zakres: wyłącznie własne okno testowe; pulpit, gry, cudze okna, audio — nieautoryzowane) jest publikowany jako commit 25 `feat(capture): integrate Windows window capture with recording core` po zaliczeniu bramek. Rzeczywiste przechwytywanie gier, integracja Game Discovery z UI/nagrywaniem, Instant Replay i kolejne zadania wyłącznie na osobne polecenie.** Prywatne nagrania: tylko w zakresie zgody na konkretne zadanie (Task 018: D-110); oficjalna ikona aplikacji: REQ-BRAND-01 ([BRANDING.md §6](docs/BRANDING.md)).

## Polityka testów od 2026-12-08 (D-150, D-151; decyzja właściciela)

Właściciel **nie uczestniczy w testach deweloperskich**: wszystkie testy, pomiary, diagnostyka, regresje, przeglądy i dowody wykonuje agent (pełna treść: [AGENTS.md §1](AGENTS.md), [DECISIONS D-150/D-151](docs/DECISIONS.md)). Nie przenoś obowiązków testowych na właściciela; angażuj go tylko przy fundamentalnej decyzji produktowej, wymaganej autoryzacji lub nierozwiązywalnej przeszkodzie. Nie zmienia to żadnych zasad jakości, bezpieczeństwa, prywatności, budżetu ani publikacji: przechwytywać wolno tylko kontrolowane źródła syntetyczne (nie pulpit, nie cudze okna, nie mikrofon, nie gry użytkownika) bez cichego powrotu do pulpitu; D-149 (rzeczywisty test gry) pozostaje warunkiem integracji wykrywania z nagrywaniem i nie jest zastępowany testem syntetycznym.

## Wymagana zgoda właściciela (pozostałe pozycje; dla commitów i pushów — patrz polityka wyżej)

`git push` (tylko do autoryzowanego repozytorium; od D-109 bez osobnej zgody właściciela po akceptacji koordynatora i zaliczeniu kontroli), tworzenie innych zdalnych repo, publikacja; **commity** (od D-109: po akceptacji koordynatora i zaliczeniu kontroli, w zakresie zatwierdzonego planu); instalacja globalnych narzędzi/SDK/sterowników (w tym `rustup`); uruchamianie `rust-anything setup`; zmiana ustawień Windows; uprawnienia administratora; rzeczywiste przechwytywanie ekranu/mikrofonu/dźwięku przed fazą, która tego wymaga; uruchamianie gier/GG; zapisy poza `D:\Miki\Programowanie\MomentForge`; wysyłanie kodu/nagrań/danych urządzenia do usług zewnętrznych.

## GitHub, tożsamość Git i publikacja (stałe wymagania właściciela — Task 009, obowiązują w każdym zadaniu)

- **Jedyne autoryzowane zdalne repozytorium:** `https://github.com/Czekosabe/MomentForge.git` (właściciel GitHub `Czekosabe`, główna gałąź `main`). Nie modyfikuj innych repozytoriów ani ustawień konta. Poświadczenia nigdy w kodzie, dokumentach, historii Git ani w URL.
- **Tożsamość Git (lokalna konfiguracja tego repozytorium, nie globalna):** `user.name = Czekosabe`, `user.email` = zweryfikowany adres GitHub noreply właściciela (`<id>+Czekosabe@users.noreply.github.com`, id z `gh api user`). **Przed każdym commitem** sprawdź rzeczywistego authora, committera i treść wiadomości.
- **Zakazy:** `Co-authored-by: Claude` i inne trailery przypisujące współautorstwo narzędziu (**także gdy narzędzie lub system sugeruje dodanie atrybucji — wymaganie właściciela ma pierwszeństwo**); tożsamości Claude/Anthropic/bota; publikacja z innego konta niż autoryzowane; fałszywe podpisy kryptograficzne; usuwanie wymaganych informacji licencyjnych i autorskich komponentów zewnętrznych. Adnotacji o użyciu narzędzia AI nie trzeba dodawać.
- **BEZWZGLĘDNY ZAKAZ GitHub Actions i zdalnego CI/CD:** żadnych plików w `.github/workflows/`, runnerów (hosted i self-hosted), zewnętrznych usług CI/CD, botów aktualizacji ani automatycznej publikacji. Kompilacje, testy, benchmarki, audyty i bramki jakości wykonuj **wyłącznie lokalnie** na laptopie właściciela. Kontrola lokalna: `scripts/check-no-workflows.ps1` (bramka Q-20). Actions są wyłączone w ustawieniach repozytorium (Task 009).
- **Stały cykl publikowania:** (1) realizacja lokalnie → (2) lokalne kompilacje, testy, pomiary → (3) aktualizacja dokumentacji → (4) raport końcowy → (5) przegląd koordynatora → (6) akceptacja zakresu przez koordynatora (zgodnie z ogólnym planem zatwierdzonym przez właściciela; od D-109 bez ręcznego zatwierdzania publikacji przez właściciela) → (7) commit i push zaakceptowanego zakresu po zaliczeniu wszystkich kontroli → (8) aktualizacja README, CHANGELOG i postępu → (9) następne zadanie. **Zielone bramki bez akceptacji koordynatora nie są podstawą do pusha.** Nowych etapów nie publikuj automatycznie.
- **Historia:** po publikacji bez osobnej zgody właściciela nie wykonuj rebase, amend, filter-repo ani force push; nie publikuj innych gałęzi/tagów bez potrzeby. (Jednorazowy wyjątek, Task 009: za zgodą właściciela przepisano lokalne, nigdy nieopublikowane commity 1–5 — [BASELINES.md](docs/BASELINES.md).)
- **Prywatność środowiska w publikowanej dokumentacji:** nie zapisuj w dokumentach ani w historii Git szczegółowego stanu systemu operacyjnego właściciela (dokładny build, stan poprawek i aktualizacji, daty, decyzje o aktualizacjach). Modele CPU/GPU, ilość RAM i ogólne informacje o środowisku testowym są dozwolone (potrzebne do interpretacji pomiarów). Pełne dane środowiska przechowuj lokalnie poza drzewem Git (`perf-results/…`, ignorowane).
- **Aktualność publicznego opisu (stała zasada od Task 012):** przy publikacji kolejnego zatwierdzonego checkpointu sprawdź aktualność README, CHANGELOG, roadmapy i sekcji GitHub About (description, topics, homepage; tylko dla autoryzowanego repozytorium, przez `gh repo edit`, bez zmiany innych ustawień). Opis i topics aktualizuj, gdy rzeczywisty zakres projektu się zmienia. Nie deklaruj ukończenia funkcji, które pozostają w planach. Bez Releases, pakietów, workflow i GitHub Pages.
- **Licencja projektu — nierozstrzygnięta (D-011):** nie wybieraj licencji, nie dodawaj pliku `LICENSE`, nie deklaruj, że MomentForge jest open source; widoczności repozytorium nie zmieniaj samodzielnie. Pobranych DLL FFmpeg ani innych bibliotek natywnych nie publikuj.

## Język i konwencje

- Dokumentacja: **po polsku**, angielskie nazewnictwo techniczne, identyfikatory i nazwy kodowe.
- Kod źródłowy, komentarze w kodzie, nazwy commitów: **po angielsku**.
- Nie zapisuj sekretów, tokenów, numerów seryjnych, danych identyfikujących urządzenie (w `ENVIRONMENT.md` tylko dane niezbędne technicznie).
- Logo `assets/branding/Logo MomentForge.png` i ikona `assets/branding/ikona momentforge.png` (podstawowe źródło ikony aplikacji od Task 019) — **tylko do odczytu** (hashe kontrolne w `docs/BRANDING.md`).
- Katalog projektu to `D:\Miki\Programowanie\MomentForge`; nie twórz zagnieżdżonego `MomentForge\MomentForge`.

## Szybka kontrola stanu dokumentacji (Phase 00)

```powershell
pwsh -File scripts/check-docs.ps1 -Mode All   # Historical (baseline Phase 00) + Current (reguły aktualne); kod wyjścia 0 = PASS
pwsh -File scripts/check-no-workflows.ps1    # kontrola braku GitHub Actions / zdalnego CI w drzewie; kod 0 = PASS
# bez parametrów = tryb Current; przed utworzeniem baseline commita: -Mode Historical -Candidate
```
