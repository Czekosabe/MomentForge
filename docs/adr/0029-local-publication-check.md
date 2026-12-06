# ADR 0029 — Lokalna kontrola warunków publikacji (D-073; PUB-R01)

Status: **REKOMENDOWANY — realizacja Task 014 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `scripts/check-publication.ps1`, `scripts/test-publication.ps1`, `scripts/quality.ps1` (dowód bramki).

## Kontekst

Task 012 został wypchnięty (`db26c22`) przed spełnieniem wszystkich warunków warunkowej zgody właściciela (utwardzenie FFI). Zgoda na push nie była zgodą bezwarunkową; deklaracja agenta „warunki spełnione” nie jest dowodem. Koordynator (Task 014) zażądał lokalnej kontroli, która nie polega wyłącznie na deklaracji i nie wykonuje pusha.

## Decyzja

1. **Zakres jest rekordem, nie opisem:** `Prepare -Scope <id> -Include <ścieżki>` zapisuje dokładną listę plików i **skrót zakresu** (SHA-256 z posortowanych par `ścieżka:id-blobu-git`); skrót jest taki sam przed i po commicie, jeśli treść jest ta sama. Zakres jest niezmienny (nowy zakres = nowy identyfikator).
2. **Zgoda właściciela wiąże się ze skrótem zakresu:** `Approve` działa wyłącznie w interaktywnej konsoli (wywołanie narzędzia przez agenta jej nie ma) i wymaga wpisania frazy `PUBLIKUJ <zakres> <12 znaków skrótu>`. Zmiana jakiegokolwiek pliku po zgodzie unieważnia zgodę.
3. **`Check -Phase PreCommit|PrePush`** sprawdza maszynowo: autoryzowany remote (jedyny adres), gałąź `main`, tożsamość (lokalna konfiguracja; autor i committer każdego commita = Czekosabe + GitHub noreply, bez tożsamości Claude/Anthropic/bota), brak trailerów atrybucji i wzmianek o narzędziu w wiadomościach, brak treści zabronionych w zakresie (`perf-results/`, `tools/`, binaria, nagrania, bazy, `library-data`, konfiguracje CI), brak danych prywatnych w plikach zakresu (ścieżki profilu użytkownika, nazwa użytkownika, adresy e-mail, tokeny, klucze), brak GitHub Actions (`check-no-workflows.ps1`), bramkę dokumentacji (`check-docs.ps1 -Mode All`), **pełną bramkę `quality.ps1 -Mode full -Strict` dla dokładnie tego drzewa** oraz zgodę dla tego skrótu. PrePush dodatkowo: `HEAD` potomkiem `origin/main` (brak force push i przepisywania historii), commity dotykają dokładnie plików zakresu, a zatwierdzona treść ma skrót zakresu.
4. **Dowód bramki:** `quality.ps1` zapisuje `perf-results/last-quality-<tryb>[-strict].json` z liczbami PASS/FAIL/BLOCKED/NOT RUN, kodem wyjścia i skrótem treści całego repozytorium (z początku i końca przebiegu). Kontrola akceptuje dowód tylko, gdy `full` + `strict`, kod 0, 0 FAIL/BLOCKED/NOT RUN, a skrót treści jest równy bieżącemu — każda późniejsza zmiana pliku (także dokumentacji) wymaga ponownego przebiegu Strict.
5. Skrypt **nigdy nie wykonuje `git commit` ani `git push`**; zwraca kod 0 tylko, gdy wszystkie warunki są spełnione. Push pozostaje czynnością wykonywaną ręcznie po jawnym potwierdzeniu właściciela.

## Ograniczenia (jawnie)

* To zabezpieczenie przed pomyłką i niezgodnością, **nie przed procesem, który celowo fałszuje pliki, do których ma zapis** (rekord zgody jest plikiem; wiąże go skrót zakresu i fraza z konsoli interaktywnej). Ostateczną kontrolą pozostaje właściciel i przegląd koordynatora.
* Skan prywatnych danych jest wzorcowy (nie dowodzi braku danych); pliki > 4 MiB nie są skanowane i dają FAIL.

## Testy

`scripts/test-publication.ps1` — 17 przypadków (PUB-01…17) na tymczasowych repozytoriach git bez sieci: brak zgody, zmiana po zgodzie, dowód z innego drzewa, FAIL bramki, treść zabroniona, ścieżka prywatna, obcy remote, plik poza zakresem w indeksie, trailer atrybucji, zły autor, commit poza zakresem, przepisana historia, zmiana po bramce; przypadki pozytywne PreCommit i PrePush.
