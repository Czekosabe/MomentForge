# Task 034 — Phase 06-G: Window Picker i ręczne nagrywanie wybranego okna

Status: wykonane lokalnie (bez commita i push); po wznowieniu 2026-12-12 pełny `test-gates` FAIL (Q-11, L-256; §12); **kontynuacja 2026-12-12** — poprawka L-256 wprowadzona i zweryfikowana, ważność `pick-g1` przez udokumentowaną równoważność, bramki końcowe po zamknięciu dokumentacji (§13; D-245). Decyzje: D-243, D-244 (proponowane), [ADR 0066](../adr/0066-user-selected-window-picker.md). Ograniczenia: L-252…L-256 (nowe), L-234, L-249…L-251 (otwarte).

## 1. Zakres i autoryzacja

Polecenie koordynatora z 2026-12-11 (akceptacja Task 033 + Phase 06-G). Autoryzacja przechwytywania (§2 polecenia): **tryb testowy ograniczony do własnych kontrolowanych procesów** — źródła filtrowane po zweryfikowanej tożsamości własnych procesów (PID + czas utworzenia) **przed** odczytem tytułu, ścieżki, ikony lub innych metadanych okna; przechwytywane wyłącznie własne okna testowe (`mf-capwin`) i wcześniej autoryzowane własne generatory audio, w dotychczasowych limitach. Nie przechwytywano ani nie odczytywano: prywatnych okien i aplikacji właściciela, pulpitu, monitora, mikrofonu, dźwięku systemu, gier. Bez globalnych zdarzeń klawiatury i myszy (UI sterowane wzorcami UI Automation własnego okna). Tryb produktu listy (`session`) zaimplementowany, ale **nie uruchomiony** na rzeczywistych oknach (L-254).

Odroczone aktualizacje z początku zadania (wykonane): D-242, status ADR 0065, PROJECT_STATE, HANDOFF, README; L-249/250/251 otwarte; zapis, że dowód regresji audio Task 033 był częściowy (przebieg deweloperski, nie oficjalny `src-g2`) — w tym zadaniu dostarczono **oficjalny** pełny zestaw A/V (§7).

## 2. Architektura (ADR 0066 przed kodem)

- **Lista okien** `capture-win::window_list` (`#![forbid(unsafe_code)]`, logika na abstrakcji `WindowSys`, testowalna deterministycznie) + `capture-win::window_sys` (FFI tylko do odczytu: `EnumWindows`, właściciel, widoczność, maskowanie DWM, ochrona wyświetlania, klasa, tytuł, prostokąt, ikona przez `SendMessageTimeoutW(WM_GETICON)` ≤ 50 ms i `GetDIBits`). Kolejność: właściciel → **filtr zakresu** → dopiero potem pozostałe fakty. Limity: ≤ 256 wpisów, tytuł ≤ 256 znaków, ikona ≤ 32 × 32 (4 KiB). Dostępność `Available`/`Hidden`/`Unsupported` — „dostępne” nie jest deklaracją zgodności z WGC; o możliwości przechwytywania rozstrzyga start. Lista nie tworzy sesji przechwytywania ani miniatur (reguła statyczna).
- **Tożsamość** okna użytkownika: PID + czas utworzenia procesu + HWND + klasa + token obrazu procesu (`user:` + FNV-1a 64 ścieżki); tytuł nie jest tożsamością. Dowód `verify_user_window` (m.in. nie własny proces, okno należy do procesu, najwyższego poziomu, widoczne, niezminimalizowane, niezamaskowane, bez ochrony wyświetlania, klasa, token); `recheck_proof` tuż po `CreateForWindow`; próbnik 50 ms w trakcie.
- **`UserSelectedWindowPolicy`** (`capture-win::source_window`): grant wyłącznie dla tożsamości jawnie potwierdzonej (`UserChoice`), w zakresie, po dowodzie; tylko obraz (bez dźwięku procesu, mikrofonu, dźwięku systemu — L-234 bez zmian). Backend otwiera okno `user:` tylko z grantem tej polityki **potwierdzonym prywatną jednorazową zdolnością procesu** (`ISSUED_USER_GRANT`, ustawianą wyłącznie przez `authorize`) — grant zbudowany poza polityką z jej nazwą jest odrzucany. Monitor i gra: `DenyByDefault` (06-H, D-149). Okna testowe z nonce: dotychczasowa `OwnTestWindowsPolicy` bez zmian.
- **Ścieżka UI → polityka → model → silnik:** `mf-library` („Nagrywanie okna”, `library-app/src/recorder_ui.rs`) → proces potomny `mf-rec-worker` w obiekcie Job (`--candidate user-window:… --scope … --confirmed <tożsamość>`) → własne wykrycie okna w zakresie → `SourceSlot` (wybór → zgoda → start) → `WgcFeed` → Recording Core. Jeden backend nagrywania (bez drugiej ścieżki). Wiersze workera `CAPTURING` (pierwszy obraz przez model źródła) i `STATE lost/active/rejected-return`; UI pokazuje „Nagrywanie” dopiero po `CAPTURING`.
- **Prywatność skanu nonce:** kontrola jednoznaczności nonce czyta tytuły tylko procesu docelowego i zadeklarowanych własnych procesów (`--peer`); świadome osłabienie wykrywania duplikatu — L-255.
- `source_rule.rs` nie został osłabiony: kontrole klasy, tytułu i nonce okien testowych zachowane, rozszerzone o funkcje rozdzielające dowód, kontrole okna użytkownika, kolejność „właściciel przed tytułem”, zakaz przechwytywania w modułach listy, jedyne `SendMessageTimeoutW`, `Grant::issue` tylko w dwóch politykach i zakaz dostępu `library-app` do backendu.

## 3. Działające elementy UI

Przycisk „Nagrywanie okna” w pasku narzędzi; okno z listą (ikona, tytuł — aplikacja, rozróżnienie „okno n z m · W×H @ x,y · ID uchwytu”, dostępność z powodem), „Odśwież listę okien” (lista budowana w osobnym wątku, komunikat „Wyszukiwanie okien…”), zaznaczenie wpisu (**nie uruchamia przechwytywania**), „Wybrane: …”, „Rozpocznij nagrywanie” (wyłączony bez wyboru lub dla wpisu niedostępnego, z powodem), „Zatrzymaj nagrywanie”, „Stan nagrywania: Gotowe / Uruchamianie… / Nagrywanie — … / Źródło utracone — … / Zatrzymywanie… / Odmowa — … / Zakończono — …”, „Nagrywane okno: …” (kopia wpisu z chwili startu), komunikaty odmowy (etap i powód) i nieaktualnego wyboru. Dziennik zdarzeń testu bez tytułów, ikon i ścieżek.

## 4. Metoda weryfikacji (D-244)

Rzeczywiste okno `mf-library` sterowane wyłącznie wzorcami UI Automation (Invoke/SelectionItem/Toggle) własnego drzewa dostępności — bez zdarzeń myszy i klawiatury, bez kliknięć zastępczych; zastępowanie testu UI wywołaniami backendu nie występuje (testy negatywne workera są **dodatkowe**). Okna testowe mają rozłączne zakresy numerów obrazów (A 0x10000000, B 0x20000000, drugie okno procesu +0x02000000, odtworzone +0x01000000; pasma ±0x100000), więc każda klatka zdekodowanego pliku jest przypisana do instancji okna; okno niewybrane powstaje jako ostatnie i zasłania wybrane (sprawdzane porządkiem Z: porównanie wyłącznie wartości uchwytów nad oknem docelowym z własnymi uchwytami + równe prostokąty). Kryteria zapisane w nagłówku [`scripts/measure-task034-picker.ps1`](../../scripts/measure-task034-picker.ps1) przed pierwszym przebiegiem oficjalnym (zaostrzone po przeglądzie B, przed nim).

## 5. Droga do wyniku (przebiegi deweloperskie, `perf-results/task034/dev`, nieoficjalne)

- UIA: pierwsze drzewo puste — korzeniem było ukryte okno winit („Winit Thread Event Target”); wybór okna `MomentForge*` tego samego procesu.
- Kontrola `confirmed-ok` nagrywała 0 klatek: dziedziczone standardowe wejście na EOF oznacza STOP — wejście przekierowane i otwarte.
- Odmowy `out-of-scope`/`bad-created` podawały „identity is partial” zamiast faktycznego powodu — kandydat zastępczy ma teraz klasę i token, a odmowa podaje rzeczywistą przyczynę („not a listed window”).
- Po przeglądzie B (`dev-ui3`): błąd skryptu — wyrażenie `if` rozwijało tablicę serii numerów obrazów w kopię, przez co liczniki serii ginęły (18 FAIL fałszywych, połowa klatek) — naprawione; fakty odtworzone z zachowanych plików tego przebiegu (`dev-ui3-recollected.json`), samotest 57/57 zgodnych. Wynik `dev-ui3.json` zachowany.
- Rzeczywisty mutant przed zamrożeniem (pliki binarne `perf-results/task034/mutant/bin`, źródła przywrócone z identycznymi skrótami): M1 (UI pokazuje „Nagrywanie” po `STARTED`) → `PICK-34-A/ui-state` FAIL; M3 (start sąsiedniego wpisu) → `PICK-34-A/rec1/only-chosen` FAIL (231 klatek B); M2 (polityka bez wymogu wyboru) → `NEG-34-no-confirm` FAIL (nagrano plik). Kryteria wykrywają złe okno, nieautoryzowane źródło i zły stan UI.

## 6. Przeglądy niezależne (agenci tylko do odczytu) i ich obsługa

- **A (kod, bezpieczeństwo, prywatność):** bez blokera. Ważne: (1) grant z nazwą polityki zbudowany poza polityką omijał wybór i zakres → zdolność `ISSUED_USER_GRANT` + test + reguła statyczna; (2) lista budowana w wątku UI (najgorzej ~13 s) → osobny wątek, ograniczony kanał. Drobne: limit ikony 32 px jak w ADR; nonce (→ ADR pkt 6, L-255); wątek czytający wyjście workera nie blokuje (`try_send`, licznik odrzuconych wierszy); maskowanie i ochrona w dowodzie oraz okno najwyższego poziomu w ponownym dowodzie; reguła kolejności `describe_with` i skan `library-app`; walidacja szesnastkowa; bufor ścieżki 32 768; dokumentacja `wgc.rs`. Wszystkie wdrożone.
- **B (kryteria pomiaru):** wdrożone przed pierwszym przebiegiem oficjalnym — `NOT RUN` dla niewykonanych scenariuszy; stan UI w każdej sesji (w tym `STATE active` po utracie) i dokładne sekwencje; wznowienie (obrazy po przywróceniu), brak obrazów po utracie i czas utrata → koniec 4,5–9 s; integralność pliku (cofnięcia 0, najdłuższa luka ≤ 2, odchylenie PTS ≤ 1 ms, sonda metadanych `Complete`); dowód zasłonięcia; klasyfikacja surowych serii numerów pasmami; czyste zamknięcie (kod 0, bez zabicia); zasoby REPEAT (uchwyty ≤ +32, pamięć prywatna ≤ +32 MiB); pełny zestaw AUD-30-R; dokładny zbiór listy; prywatność we wszystkich plikach tekstowych; `not_measured`; błędy produktu = FAIL, środowiska = BLOCKED; samotest z oczekiwanym identyfikatorem kryterium.
- **Ocena dwuosiowa (wpływ × pewność):** największy wpływ — obejście polityki (A1) i zamrożenie UI (A2): naprawione i pokryte regułą/testem; pozostałe ryzyka jawne: L-252 (ponowne użycie HWND tej samej klasy w jednym procesie), L-253 (potwierdzenie CLI niekryptograficzne), L-254 (tryb produktu bez testu na rzeczywistych oknach), L-255 (nonce).
- **Ocena wpływu na istniejące funkcje:** ścieżka okna testowego (Task 027/028/033) zmieniona wyłącznie przez rozdzielenie dowodu (`verify_proof`) — regresja REG-34-I i A/V PASS; `library-app` zyskuje zależność od `capture-win`, `recording-core`, `proc-job` (bez nowych pakietów zewnętrznych); biblioteka bez zmian zachowania poza nowym oknem.

## 7. Wyniki oficjalne (generacja `pick-g1`)

Zamrożenie: `scripts/freeze-measurement.ps1` — 7 plików binarnych (`mf-library`, `mf-rec-worker`, `mf-capwin`, `mf-cap-run`, `mf-audio-drive`, `mf-audio-worker`, `mf-audiogen`), manifest `manifest-pick-g1.json` (285 źródeł), migawka `gen-pick-g1`. Po pomiarach: `measure-manifest -Action Verify` **PASS**, `freeze-measurement -Action Check` **PASS** (344 artefakty, 80 generacji). Każdy przebieg oficjalny zachowany; żaden nie był powtarzany.

**Przebieg 1** (`pick-g1-ui.json`, 424 s): **202 PASS / 0 FAIL / 0 BLOCKED / 0 NOT RUN** (+3 N/A raportowe, koszt porównań CAP-28).

| Scenariusz | Sekwencja stanów UI (dziennik) | Plik(i) | Uwagi |
|---|---|---|---|
| PICK-34-A (A, B zasłania, odświeżenie w trakcie) | starting>recording>stopping>ended | 214 klatek, wszystkie A, 214 różnych | lista po odświeżeniu = własne okna |
| PICK-34-B | jw. | 232, wszystkie B | |
| PICK-34-SAME (2 okna 1 procesu, ten sam tytuł) | jw. | 233, wszystkie drugiego okna | tytuły równe (porównane, nie zapisane) |
| PICK-34-REPEAT (3 × start/stop) | 3 × jw. | 233 / 232 / 249, wszystkie A | uchwyty 1365→1375, pamięć prywatna 477,5→493,3 MiB |
| PICK-34-STALE-CLOSE / STALE-RECREATE | refused („nieaktualny”) | brak workera i folderu | |
| PICK-34-HIDDEN | — (start wyłączony) | brak | wpis „niedostępne” |
| PICK-34-MIN-SHORT / RESIZE | starting>recording>source-lost>recording>stopping>ended | 467 / 470, wszystkie A, obrazy przed utratą i po przywróceniu | plik 1280×720 |
| PICK-34-MIN-LONG / CLOSE / RECREATE | starting>recording>source-lost>ended (bez żądania stopu) | 266 / 266 / 181, wszystkie A; 0 obrazów po utracie i 0 okna odtworzonego | utrata → koniec 5295 / 5724 / 5284 ms (karencja 5000 ms) |
| NEG-34-* (worker bez UI) | — | brak pliku w odmowach | no-confirm/other-confirm/forged-token → `REFUSED authorize`; out-of-scope/bad-created → `REFUSED select`; monitor → `REFUSED authorize` (06-H); no-scope → kod 2; confirmed-ok → kod 0, wszystkie klatki A |
| REG-34-I (1080p60, 3 × 30 s) | — | 1800/1800 klatek ×3, 1799 różnych, uzbrojenie 887/864/1460 ms | ewaluator CAP-28-I bez zmian |

Wspólne dla każdego scenariusza PICK: lista = dokładnie własne uchwyty; przed wyborem start wyłączony, po wyborze brak workera (wybór nie uruchamia przechwytywania); brak tytułu ani nonce w żadnym pliku tekstowym przebiegu; zamknięcie `mf-library` przez WM_CLOSE z kodem 0; brak procesów potoku po zamknięciu.

**Przebieg 2** (`pick-g1-av.json`, 463 s): pełny zestaw AUD-30-R Task 031 z generatorami własnymi — **23 PASS / 0 FAIL / 0 BLOCKED / 0 NOT RUN** (abc ×3, a-alone, b-alone, ab, child, late, stop-one, patterns, 6 odmów, exit-early, fault-disk, repeat, video-lost, av 1080p60 ×3; każda kontrola sterownika PASS, kod 0; progi Task 029–031 bez zmian). Uzupełnia częściowy dowód regresji audio Task 033.

**Samotest kryteriów** na danych oficjalnych (`selftest-pick-g1-all.json`, wejście scalone `selftest-input-pick-g1-all.json`, nie pomiar): **60 przypadków, 0 niezgodnych** — oryginał PASS, każda mutacja (inne okno w pliku, numer spoza pasma, obraz nieczytelny, „recording” przed `CAPTURING` w dowolnej sesji i po utracie bez `STATE active`, worker przed żądaniem startu, obce okno na liście, tytuł w pliku, zabity proces, brak zasłonięcia, luka, sonda niekompletna, nagranie okna przywróconego/odtworzonego, odmowy z innym powodem, nieautoryzowane nagranie, regresja i A/V) wykryta przez kryterium, w które celuje. Samotest pliku A/V osobno (`selftest-pick-g1-av.json`): mutacje A/V wykryte, mutacje pikera `BLOCKED` z braku danych pikera (oczekiwane).

## 8. Testy automatyczne

`capture-win`: 26 testów biblioteki (w tym 8 `window_list`: zakres testowy nie czyta niczego poza własnymi procesami, identyczne tytuły, ukryte/chronione/narzędziowe/bez tytułu, zakres sesji, limity, `describe`, ponownie użyty uchwyt = inna tożsamość, tekst tożsamości), 8 reguł `source_rule.rs`, 6 integracyjnych; `library-app`: 55 (w tym 4 `recorder_ui`; 2 pominięte jak dotąd). Bramki końcowe: §10 i [PROJECT_STATE](../PROJECT_STATE.md).

## 9. Ograniczenia i NOT RUN

NOT RUN (zapisane w `not_measured`): zmiana DPI, przeniesienie na inny monitor, zmiana konfiguracji monitorów, pełny ekran wyłączny, okna chronione cudzych aplikacji, tryb `session` na rzeczywistych oknach — wymagają zmian środowiska właściciela lub cudzych aplikacji (L-254). Pokryte gdzie indziej: deterministyczne ponowne użycie uchwytu (test jednostkowy; L-252), klasyfikacja zamaskowanych/chronionych/nieznanych procesów (testy jednostkowe), „lista nie uruchamia WGC” (reguła statyczna). Zakres funkcjonalny: jedno nagranie naraz, ≤ 300 s, tylko obraz, plik nie trafia automatycznie do biblioteki, zmiana rozmiaru = utrata do powrotu rozmiaru.

## 10. Budżet, stan końcowy i retrospektywa

Budżet (`perf-results/task034/budget`): praca 1430 s z 4500 s, końcowy 913 s z 5500 s przed bramkami końcowymi (stan końcowy w PROJECT_STATE). Bramki końcowe: `check-docs -Mode All -CommitDelta 1` PASS; pełny `test-gates` **NOT RUN** — zatrzymany przez Claude Code (presja pamięci systemu, powłoka w tle; L-251), czas rozliczony górną granicą 310 s; pełny Strict **NOT RUN**; oba wymagają polecenia ponownego uruchomienia (wykonane przy wznowieniu — §12). Skrót drzewa i migawka: lokalne dowody `perf-results/task034/` (ten dokument nie zawiera skrótu drzewa, w którym się znajduje).

Retrospektywa ([RETRO](../procedures/RETRO.md)):
1. Dobrze: ADR przed kodem i abstrakcja `WindowSys` pozwoliły testować prywatność listy bez odczytu cudzych okien.
2. Dobrze: rzeczywisty mutant i samotest udowodniły, że kryteria wykrywają złe okno, nieautoryzowane źródło i zły stan UI.
3. Źle: pierwsza wersja polityki ufała wartości `Grant` — wykrył to dopiero przegląd A; na przyszłość: każda nowa polityka = test „grant spoza polityki”.
4. Źle: wyrażenie `if` w PowerShell rozwinęło tablicę i dało fałszywe FAIL — samotest na prawdziwych faktach przed zamrożeniem to wychwycił.
5. Źle: drzewo UIA ukrytego okna winit kosztowało przebieg diagnostyczny.
6. Zmiana procesu: kryteria czasowe (utrata → koniec) zamiast samych liczników.

## 11. Rekomendowany kolejny etap (wyłącznie na osobne polecenie; nie rozpoczęty)

**Konfigurowalne skróty klawiszowe** (REQ-HKY-01…08): rejestracja globalnego skrótu start/stop nagrywania wybranego okna (`RegisterHotKey`, konflikt = jawna odmowa, bez przechwytywania klawiatury), konfiguracja w UI, testy na własnym procesie bez wysyłania zdarzeń do aplikacji właściciela.

## 12. Wznowienie 2026-12-12 — obowiązkowa weryfikacja przed akceptacją

Polecenie koordynatora z 2026-12-12: bez nowej rundy implementacyjnej; jeden ponowny pełny `test-gates`, rozliczenie L-252/L-253/L-255, ADR 0066, bramki końcowe; bez commita i push.

**Wznowienie.** HEAD = `origin/main` = `115d042`; drzewo robocze **identyczne** z migawką `task034-end-gates-blocked` (`mf-store -Action Verify` PASS, `DiffLive` bez różnic); migawka wznowienia `chk-task034-resume-20261212` (Verify PASS). Skrót drzewa liczony metodą projektu (`check-publication.ps1 -Action ContentHash`) na starcie wznowienia ≠ wartość podana w poleceniu: podanej wartości nie znaleziono w żadnym lokalnym dowodzie (rejestr migawek, manifesty, dowody bramek) i nie da się jej odtworzyć; równość stanu z końcem sesji 2026-12-11 dowodzi porównanie z migawką, nie ta wartość (rozbieżność do wyjaśnienia przez koordynatora; skróty w raporcie końcowym).

**Budżet.** Operacje wykonane 2026-12-11 poza rejestrem dopisano jako jawne oszacowania górne (`estimated`, kategoria `final`): zamrożenie `pick-g1` 41 s (okno 22:38:36–22:39:17), weryfikacja manifestu, `freeze -Action Check` i `check-docs` 496 s (okno 22:54:54–23:03:10), migawka końcowa 129 s (23:08:32–23:10:41) — razem 666 s. Stan przed końcowym Strict: `work` 1479/4500 s, `final` 3166/5500 s (stan końcowy: raport dla koordynatora i `perf-results/task034/budget`).

**Przerwanie i ponowny przebieg `test-gates`.** Przebieg z 2026-12-11 pozostaje `NOT RUN` (logi zachowane w `perf-results/task034/gates/interrupted-2026-12-11/`); rzeczywisty komunikat hosta — L-251. `test-gates.ps1` nie ma obsługiwanego podziału na odcinki, więc wykonano jeden standardowy przebieg (limit 1800 s) po kontroli zasobów (19 865 MB dostępne, commit 15,9/55,4 GiB, CPU 4 %, 153 GiB wolne, brak własnych kompilacji): w tle narzędzia przy aktywnej sesji, bez zmian drzewa w trakcie. Wynik: **ukończony bez przerwania, 142 przypadki, 141 zgodnych, 1 niezgodny — FAIL (kod 1), 1253 s**. Niezgodny jest P0 (kontrola pozytywna na nienaruszonej kopii): Q-11 FAIL — literał `unsafe {` w teście reguły statycznej `source_rule.rs:224` dodanym w Task 034 (L-256); pozostałe szybkie kontrole P0 PASS (rustfmt, clippy, 1052 testy, kompilacja debug, Q-19, Q-22). Diagnoza (DIAGNOSE): odtworzenie na żywym drzewie (`-Only Q-11`, 7 s), poprawka sprawdzona tylko w kopii tymczasowej (Q-11 PASS, 8/8 testów reguły, mutant wykryty); **poprawki nie wprowadzono** — kolejny pełny `test-gates` nie jest autoryzowany, a zmiana źródła po zamrożeniu `pick-g1` wymaga decyzji koordynatora. Bramek nie powtarzano.

**Rozliczenie bezpieczeństwa (szczegóły w rejestrze):**
- **L-252** — wykrywane: ponowne użycie PID, zamknięcie okna (także `Closed` elementu WGC w trakcie nagrania), uchwyt w innym procesie, inna klasa/obraz, ukrycie/maskowanie/ochrona przy starcie, okno odtworzone pod nowym uchwytem (poziom 4); w testach deterministycznych: inna klasa/obraz pod tym samym uchwytem; nierozpoznawalne: ta sama wartość HWND nadana nowemu oknu tego samego procesu, klasy i obrazu w odcinku od wyboru do `CreateForWindow` — bez sygnału niepewności (brak odmowy), skutek ograniczony do tego samego wybranego procesu i klasy. Sprostowano ADR 0066 pkt 3 (ponowne weryfikacje nie zawężają tego odcinka). Brak bezwarunkowej gwarancji tożsamości.
- **L-253** — grant związany z wyborem, źródłem, zakresem i dowodem; podmiana tożsamości odrzucona i unieważnia zdolność, ponowne użycie odrzucone, sama nazwa polityki lub argument CLI nie wystarcza (test ukierunkowany w kopii tymczasowej `perf-results/task034/l253/`, PASS; NEG-34-* w `pick-g1`). Mechanizm nie jest granicą kryptograficzną ani granicą bezpieczeństwa wobec procesów tego samego użytkownika. Argumenty workera bez tytułu; nie trafiają do trwałych artefaktów MomentForge (ryzyko resztkowe: widoczność wiersza poleceń w czasie działania, systemowy audyt procesów).
- **L-255** — dawna kontrola wykrywała anomalię (nonce na całej maszynie), a nie wiązała źródła; po zawężeniu duplikat w procesie niezadeklarowanym nie jest wykrywany, ale nie zmienia wiązania. Test ukierunkowany na binariach `pick-g1`, własne okna testowe: 3/3 PASS (`perf-results/task034/l255/`). Odczytu tytułów prywatnych okien nie przywrócono.
- Żaden z testów nie ujawnił defektu pozwalającego przechwycić nieautoryzowane źródło.

**ADR 0066, D-243, D-244** — zgodne z zaimplementowanym zakresem; ADR uzupełniony o zakres zweryfikowany (tylko własne procesy testowe; bez deklaracji obsługi wszystkich aplikacji Windows; NOT RUN: okna właściciela w trybie `session`, aplikacje chronione, UWP, procesy podwyższone, DPI, monitory, pełny ekran wyłączny) i zapis, że wybór źródła obrazu nie jest zgodą na dźwięk (L-234). Status bez zmian: proponowane, do oceny koordynatora.

**`pick-g1`** — artefakty i wyniki zachowane; nowej generacji nie utworzono; testy ukierunkowane L-255 używały zamrożonych binariów bez ich zmiany. Weryfikacja manifestu i `freeze-measurement -Action Check`, `check-docs`, końcowy Strict, migawka końcowa i skrót drzewa — wyniki w raporcie dla koordynatora i `perf-results/task034/` (ten dokument nie zawiera skrótu drzewa, w którym się znajduje). `test-publication` — N/A: Task 034 nie zmienił żadnej jego zależności (`check-publication.ps1`, `mf-evidence.ps1`, `quality.ps1`, `check-no-workflows.ps1`).

Retrospektywa wznowienia ([RETRO](../procedures/RETRO.md)):
1. Źle: Task 034 zamroził `pick-g1` bez `quality.ps1` na drzewie końcowym — Q-11 wyszedł dopiero w `test-gates`; na przyszłość szybka bramka (`quality -Mode quick`) przed każdym zamrożeniem generacji (rekomendacja, nie zmiana procedury).
2. Źle: literał z kodem `unsafe` w teście reguły statycznej — teksty kotwic w testach reguł nie powinny zawierać wzorców skanowanych przez inne kontrole.
3. Dobrze: przebieg w tle przy aktywnej sesji ukończył się bez przerwania przez host.
4. Dobrze: poprawkę sprawdzono w kopii tymczasowej, bez naruszania dowodów `pick-g1`.

## 13. Kontynuacja 2026-12-12 — poprawka L-256 i weryfikacja końcowa

Polecenie koordynatora z 2026-12-12 (D-245): ograniczona poprawka L-256, ważność `pick-g1`, rozliczenie bezpieczeństwa, jeden pełny `test-gates -CommitDelta 1` i jeden pełny Strict; bez nowej rundy implementacyjnej, bez commita i push.

**Wznowienie.** HEAD = `origin/main` = `115d042`; skrót drzewa metodą projektu (`check-publication.ps1 -Action ContentHash`) = wartość z polecenia; migawka `chk-task034-end-20261212` Verify PASS, `DiffLive` identyczne; wcześniejsze migawki zadania (`chk-task034-start-20261211`, `task034-end-gates-blocked`, `chk-task034-resume-20261212`) i `gen-pick-g1` Verify PASS; migawka wznowienia `chk-task034-resume2-20261212` (Verify PASS). Skrót z raportu sesji 2026-12-11 (pkt 8) nie występuje w żadnym dowodzie i nie daje się odtworzyć — przyczyna nieustalona, zgodności nie wymuszano (L-257).

**Budżet.** Rozszerzenie koordynatora +2500 s puli `final` zapisane w `perf-results/task034/budget/limits.json` (`extensions`; oryginał `limits.before-extension-20261212.json`). Przed bramkami końcowymi: `work` 1506/4500 s, `final` 4237/8000 s (dostępne 3763 s z przyznanych 3840 s). Stan końcowy: raport dla koordynatora.

**L-256 — poprawka.** Zmieniona wyłącznie reprezentacja tekstu wyszukiwanego w `crates/capture-win/tests/source_rule.rs:224`: kotwica `"&mut *(lparam as *mut EnumState)"` zamiast pełnego wiersza z tekstem `unsafe {`; asercja (kontrola właściciela przed odczytem tytułu w skanie nonce), Q-11 i zakres wykrywanych naruszeń bez zmian. Weryfikacja na rzeczywistym zmodyfikowanym drzewie (`perf-results/task034/diag/verify-l256-fix-live.ps1`, kryteria w nagłówku przed przebiegiem; wynik `verify-l256-fix-live.json`, 15 s): L256-1 Q-11 PASS (264 pliki, 41 z `unsafe`/FFI, 618 miejsc); L256-2 `source_rule` 8 passed / 0 failed / 0 ignored; L256-3 `cargo fmt --check` PASS; L256-4 `DiffLive` względem migawki sprzed poprawki — wyłącznie `source_rule.rs` (brak zmian kodu produkcyjnego, konfiguracji i skryptów); L256-5 nowa kotwica występuje w `identity.rs` dokładnie raz, w tym samym wierszu 169 co dawna; L256-6 mutant „tytuł przed kontrolą właściciela” w kopii zsynchronizowanej z drzewem (207 plików zgodnych SHA-256; drzewo żywe nie było mutowane) — test FAIL z oczekiwanym komunikatem. 6/6 PASS. Rzeczywisty blok `unsafe` w `identity.rs:169` nadal skanowany przez Q-11 (z `SAFETY:`). Wcześniejsze FAIL (`test-gates` i Strict z 2026-12-12) zachowane w rejestrze i logach.

**Ważność `pick-g1` (udokumentowana równoważność, EVIDENCE §4b.3).** Dowód: `perf-results/task034/pick-g1-equivalence-l256.json`.
- Integralność generacji: `freeze-measurement -Action Check` PASS (344 artefakty, 80 generacji); `gen-pick-g1` Verify PASS; binaria zamrożone = manifest = migawka generacji (7/7); źródła manifestu = migawka generacji (285/285).
- `measure-manifest -Action Verify` dla bieżącego drzewa: **FAIL — 1 różnica: `crates/capture-win/tests/source_rule.rs`** (rzeczywisty wynik zachowany; przed poprawką PASS). Binaria, `Cargo.lock`, konfiguracja, toolchain i skrypt pomiarowy zgodne.
- Zakres różnic drzewa względem `gen-pick-g1`: ten plik testu oraz wyłącznie Markdown (CHANGELOG, README, dokumenty `docs/`).
- Plik testu nie jest składnikiem żadnego zamrożonego binarium: cel testu integracyjnego `source_rule` (katalog `tests/` nie wchodzi do celów lib/bin); w `src/` wyłącznie wzmianki w komentarzach dokumentacyjnych; dep-info buildu release z 2026-12-12 01:18 (drzewo o źródłach zgodnych z manifestem) dla 7 binariów: 0 plików z `tests/`, 0 wzmianek `source_rule` (poziom 4 — wynik rzeczywistego buildu; bez przebudowy zamrożonych binariów).
- Historyczny manifest, zamrożone artefakty i wyniki `pick-g1` niezmienione; nowej generacji nie utworzono. Akceptacja dotyczy wyłącznie tej zmiany testowej.

**Rozliczenie bezpieczeństwa (rejestr: L-252, L-253, L-255; ADR 0066 pkt 3).**
- **L-252** — korekta: zdania „nigdy innego procesu” i „element WGC związany z obiektem okna (poziom: kod `wgc.rs`)” przedstawiały wniosek jako gwarancję. Przejęcie wartości HWND przez okno innego procesu między ostatnią walidacją (`verify_proof`) a `CreateForWindow` wykrywa `recheck_proof` tuż po `CreateForWindow` (właściciel = PID + czas utworzenia; odmowa przed `StartCapture`, bez obrazu) — poziom 2–3 (kod, przejście scenariusza); kod wykrycia obcego właściciela sprawdzony testami poziomu 4. Niewykluczone założenia: podwójne ponowne użycie tej samej wartości uchwytu między `CreateForWindow` a `recheck_proof` oraz zachowanie elementu WGC po zniszczeniu okna ([NIEZWERYFIKOWANE]) — wykluczenie innego procesu jest wnioskiem warunkowym. Wobec REQ-SRC-07/11 przypadek nierozpoznawalny jest luką produktu docelowego; w zakresie akceptacji etapu (własne procesy testowe, `own:`) naruszenia kontraktu bezpieczeństwa nie stwierdzono — brak blokera. L-252 otwarte do rozliczenia przed ogólnym użyciem.
- **L-253** — ograniczony model zagrożeń przyjęty; wyniki testów jednorazowości i odrzucenia grantu innego źródła zachowane; ryzyko widoczności argumentów procesu pozostaje.
- **L-255** — zawężenie przyjęte; odczytu tytułów prywatnych okien nie przywrócono.
- **ADR 0066** — kierunek przyjęty w zakresie zweryfikowanym; status, pkt 2 i pkt 3 skorygowane (bez deklaracji pełnej obsługi okien Windows i bez bezwarunkowej gwarancji tożsamości); L-234 i L-254 otwarte.

**Bramki końcowe.** Po zamknięciu tej dokumentacji: jeden pełny `test-gates -CommitDelta 1` (limit 1800 s, nowa etykieta rejestru, w tle przy aktywnej sesji, bez zmian drzewa w trakcie), jeden pełny `quality.ps1 -Mode full -Strict -CommitDelta 1`, `check-docs -Mode All -CommitDelta 1`, migawka końcowa. Wyniki, skrót drzewa i migawka: raport dla koordynatora i `perf-results/task034/gates/` (ten dokument nie zawiera skrótu drzewa, w którym się znajduje). `test-publication` — N/A (bez zmian jego zależności).

Retrospektywa kontynuacji ([RETRO](../procedures/RETRO.md)):
1. Dobrze: poprawka sprawdzona wcześniej w kopii przeniesiona 1:1; weryfikacja na żywym drzewie z kryteriami zapisanymi przed przebiegiem zajęła 15 s.
2. Dobrze: równoważność `pick-g1` oparta na dep-info rzeczywistego buildu zamiast samego argumentu o strukturze Cargo.
3. Źle: raport z 2026-12-11 podał skrót drzewa spoza metody projektu i bez zapisu w dowodach (L-257) — w raportach tylko skróty z `ContentHash`.
4. Źle: rejestr bezpieczeństwa zawierał wniosek warunkowy sformułowany jako gwarancja (L-252) — przy twierdzeniach „nigdy” podawać poziom dowodu i założenia.
