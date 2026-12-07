# ADR 0052 — Delegowana autoryzacja publikacji (D-109, D-112, L-134)

Status: **Przyjęty** (Task 019). Zastępuje w zakresie rutynowych publikacji wymóg interaktywnej zgody właściciela z [ADR 0029](0029-local-publication-check.md); sam mechanizm kontroli zakresu pozostaje.

## Kontekst
2026-12-07 właściciel odwołał ręczne `check-publication.ps1 -Action Approve`, frazy `PUBLIKUJ …` i potwierdzanie każdego commita/pusha; zatwierdza ogólne plany zadań, a decyzje techniczne i zakres publikacji deleguje koordynatorowi (D-109). Skrypt `check-publication.ps1` (warunek P15) nadal wymagał ręcznej zgody (L-134). Zakaz fałszowania rekordów zgody obowiązuje: potrzebna była **prawdziwa zmiana polityki**, a nie obejście.

## Decyzja
1. Nowa akcja `Authorize -Scope <id> -DelegationDecision D-nnn -CoordinatorAcceptance "<gdzie zapisano>" -CommitMessageFile <plik>`:
   * jest nieinteraktywna;
   * wykonuje **wszystkie** kontrole PreCommit (P01–P14: zdalne repo i gałąź, aktualność zdalnego HEAD, wiadomość commita, tożsamość, zakres i skrót zakresu, zakaz zawartości zabronionej i prywatnych danych, zakaz Actions, bramka dokumentacji z poprawną semantyką DOC-07, dowód pełnego Strict dla dokładnie tego drzewa);
   * dopiero gdy **wszystkie** przechodzą, zapisuje rekord `kind: delegated` (inaczej nic nie zapisuje i kończy kodem 1);
   * rekord wiąże: skrót zakresu, skrót treści drzewa, commit bazowy, zdalny HEAD, SHA-256 dokładnej wiadomości commita, decyzję delegującą (musi istnieć w `docs/DECISIONS.md`) i wskazanie akceptacji koordynatora.
2. Warunek P15 przyjmuje rekord `delegated` (z walidacją pól) **albo** dotychczasowy `owner-manual` (ręczna zgoda nadal możliwa, ale niewymagana). Rekordy są **rozróżnialne**: rekord delegowany nie zawiera frazy właściciela i zawiera `authorized_by = executing agent under owner delegation (not a manual owner approval)`; raport kontroli podaje rodzaj autoryzacji.
3. Nowe kontrole: **P08** — lokalne `origin/main` równa się rzeczywistemu zdalnemu HEAD (`git ls-remote`; brak odpowiedzi = odmowa); **P09** — wiadomość commita (temat `type(scope): tekst` ≤ 100 znaków, brak trailerów atrybucji i tożsamości narzędzia).
4. PrePush dla rekordu delegowanego: dokładnie **jeden** commit, oparty na zapisanym commicie bazowym, z **rzeczywistą** wiadomością o tym samym skrócie co autoryzowana oraz z autorem i committerem `Czekosabe` (noreply).
5. Przełączniki testowe `-SkipGateRuns` i `-RemoteHead` są odrzucane przez `Authorize` bez `MF_PUB_TEST=1` (są tylko dla tymczasowych repozytoriów testowych).

## Zachowane (bez zmian)
Dokładny zakres i jego skrót; przypisanie dowodów do drzewa; PreCommit i PrePush; kontrole prywatności i zawartości zabronionej; autor i committer Czekosabe (`72551434+Czekosabe@users.noreply.github.com`); zakaz trailerów `Co-Authored-By`; zakaz GitHub Actions, force pusha i przepisywania historii; skrypt niczego nie wypycha.

## Testy
`scripts/test-publication.ps1`: 38 przypadków (17 dotychczasowych + 21 nowych: Authorize pozytywny, rekord rozróżnialny, PreCommit/PrePush z rekordem delegowanym; odmowy dla nieudanego Strict (bez zapisu rekordu), nieznanej decyzji, trailera, nieaktualnego zdalnego HEAD, zmiany drzewa po autoryzacji, innej rzeczywistej wiadomości, sfałszowanego rekordu bez akceptacji koordynatora, przełączników testowych bez `MF_PUB_TEST`, błędnej tożsamości, pliku spoza zakresu, dwóch commitów, błędnego autora).

## Uczciwe ograniczenie
Skrypt chroni przed pomyłką, nie przed procesem, który celowo fałszuje pliki, które sam może zapisać. Rekord delegowany jest zapisaną deklaracją delegowanych uprawnień, związaną skrótami z tym, co publikowane; o bezpieczeństwie decydują kontrole maszynowe, nie kliknięcie człowieka. Nie ma tu obejścia zabezpieczeń środowiska Claude Code: jeśli runtime wymaga interakcji właściciela, nie próbujemy jej obchodzić.

## Niezależny przegląd (Task 019, podagent, tylko odczyt) i jego skutki
Przegląd wskazał i **naprawiono**: (a) nadpisania testowe (`-Root`, `-AuthorizedRemote`, `-OwnerName`, `-EvidencePath`, `-SkipGateRuns`, `-RemoteHead`) działały w `Check` bez ograniczeń — teraz odmowa (exit 2) dla KAŻDEJ akcji bez `MF_PUB_TEST=1` (PUB-35; zabezpieczenie przed pomyłką, nie przed kimś, kto może ustawić zmienną); (b) PreCommit z rekordem delegowanym pomijał kontrolę wiadomości bez `-CommitMessageFile` — teraz FAIL (PUB-36); (c) rekord delegowany nie był porównywany z bieżącym skrótem treści — teraz `content_hash` musi się zgadzać; (d) `Authorize` nadpisywał zgodę ręczną — teraz odmowa (PUB-37); (e) normalizacja wiadomości nie odpowiadała normalizacji gita (CRLF, spacje końcowe, powtórzone puste linie) i kodowanie konsoli mogło zepsuć znaki spoza ASCII — poprawione (PUB-38); (f) `git ls-remote` bez `GIT_TERMINAL_PROMPT=0` — dodane; (g) nagłówek błędnie opisywał `Approve`. **Świadomie pozostaje:** rekord delegowany może zostać napisany ręcznie (pola `authorized_by`/`remote_head` nie są weryfikowane wstecz) — każda inna kontrola jest wykonywana ponownie przy `Check`, więc sfałszować można tylko samo twierdzenie o autoryzacji; mechanizm chroni przed pomyłką, nie przed celowym fałszerstwem (jak PUB-R01 od początku).

