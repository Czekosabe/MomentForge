# Task 025 — Game Discovery (silnik wykrywania gier)

Data: 2026-12-08. Status: **wykonane; warunkowo zaakceptowane przez koordynatora z udokumentowanymi ograniczeniami L-184…L-188 i publikowane jako commit 23 `feat(discovery): add evidence-based game discovery engine` (D-109)**. Silnik wykrywania gier — **nie** silnik nagrywania i **nie** gotowa funkcja automatycznego nagrywania. ADR: [0057](../adr/0057-game-discovery-engine.md); decyzje D-144…D-148; znane problemy L-184…L-189 (+ rozstrzygnięcie L-183).

## 1. Nazwa i zakres zadania

Dokumentacja nie nadawała numeru „Task 025” żadnemu zakresowi; polecenie koordynatora brzmiało „jeżeli Task 025 dotyczy Game Discovery, realizuj ten zakres”, a Game Discovery (ADR 0039, REQ-GDI-*, REQ-SRC-02/03, REQ-PRF-01/02, REQ-SWT-01…03) jest jedynym nierozpoczętym zakresem wprost nazwanym w ROADMAP i w poleceniu. Zakres: **wykrywanie** — nowy crate `crates/game-discovery` (biblioteka + CLI `mf-gamedisc` + narzędzie testowe `mf-fakewin`). **Poza zakresem (nie zaczęte):** przechwytywanie obrazu/audio, silnik nagrywania, UI wyboru źródła w oknie biblioteki, zasobnik/skróty/autostart, Instant Replay, Task 026.

Kryteria akceptacji (zarejestrowane przed implementacją): (K1) poprawna klasyfikacja gra/launcher/proces pomocniczy/przeglądarka/odtwarzacz/nakładka/system, z jawnymi dowodami; (K2) brak automatycznego wyboru bez dowodu i bez okna; (K3) tożsamość procesu odporna na ponowne użycie PID i restart; (K4) kilka jednoczesnych gier bez zgadywania; (K5) blacklista absolutna; (K6) niski koszt tła, ograniczona pamięć, brak wycieków uchwytów; (K7) brak ingerencji w procesy gier i prywatność; (K8) jawne zgłaszanie nieobsługiwanych przypadków; (K9) testy deterministyczne + testy na prawdziwym systemie + pomiary; (K10) bramki jakości.

## 2. Stan repozytorium

Przed: `HEAD` = `origin/main` = `5ecae91` (commit 22), drzewo czyste. Po akceptacji koordynatora: jeden commit z kandydatem (nowy crate, ADR 0057, skrypt pomiarowy, instrukcja ręcznego testu, dokumentacja). Autor Git: Czekosabe, noreply, bez trailerów.

## 3. Bramka wejściowa i L-183

Pełny `scripts/test-publication.ps1` (82 przypadki): **82/82 PASS, 209 s**, brak regresji → L-183 rozstrzygnięte (KNOWN_ISSUES). W trakcie przebiegu edytowano `Cargo.toml` (dodanie członka workspace); wynik nie zależał od tego pliku. Dowód lokalny: `perf-results/task025/entry-test-publication.log`.

## 4. Architektura (skrót; pełny opis: ADR 0057, ARCHITECTURE)

`model` → `win` (jedyny moduł z `unsafe`, tylko odczyt) → `paths`/`json`/`rules` → `builtin` → `installed` → `classify` → `tracker`. Zależność zewnętrzna: wyłącznie `windows-sys 0.61.2` (już w `Cargo.lock`). Koszt: jedna migawka co `interval`; limity 8192 procesów / 4096 okien / 256 sesji / 4096 reguł; zdarzenia zwracane wywołującemu (brak kolejek).

## 5. Funkcje i decyzje

* **Klasyfikacja z dowodów** (D-145): `Game` = reguła użytkownika / rekord zainstalowanej gry (Steam, Epic) / układ biblioteki sklepu z realnym oknem (bez poddrzew silnika i redystrybuowalnych) / dowód Minecrafta (Java: środowisko Java + klasa LWJGL/GLFW + tytuł „Minecraft…”; Bedrock: układ sklepu). Okno pełnoekranowe bez dowodu = `Possible` (wyłącznie ręcznie). Launchery, helpery (crash handlery, anti-cheat, web-helpery), przeglądarki, odtwarzacze, nakładki i składniki systemu — jawne rodzaje, nigdy źródło automatyczne. Reguła katalogu/nazwy nie awansuje helperów ani launcherów (tylko dokładna ścieżka pliku).
* **Tożsamość procesu** = (PID, czas utworzenia); częściowa nigdy automatyczna; rodzic uznawany, gdy nie powstał po dziecku; chwilowo nieczytelny czas utworzenia nie jest „ponownym użyciem PID”.
* **Reguły** (D-145): polityki auto / manual-only / ignore / block / video-only / audio-only; `block` absolutny i propagowany na proces potomny tej samej grupy; wynik niezależny od kolejności reguł; plik `format=mf-game-rules/1`, zapis atomowy, uszkodzony plik = błąd, BOM tolerowany.
* **Zainstalowane gry** (D-146): Steam (VDF: biblioteki, manifesty, przestarzałe, narzędzia, `installdir` poza `common` odrzucany) i Epic (`.item`); pozostałe launchery `Unsupported` z przyczyną.
* **Tracker** (D-147): start sesji po ≥ 2 migawkach i ≥ 1,5 s; koniec procesu = koniec sesji tylko na kompletnej migawce (niekompletna — także trwała — nie kończy niczego); histereza fokusu 1,5 s; przypięcie po aplikacji (przeżywa restart); `Held` zamiast pulpitu; `Ambiguous` zamiast zgadywania; zasłonięte okno (inny pulpit wirtualny) i zminimalizowana gra zachowują wybór; reprezentant grupy tylko spośród kwalifikowanych elementów.
* **Prywatność i brak ingerencji** (D-148): wyłącznie odczyt (uchwyt `PROCESS_QUERY_LIMITED_INFORMATION`, czas utworzenia i ścieżka obrazu, lista okien); tytuły okien tylko w pamięci (`Debug` ich nie drukuje) i w CLI tylko z `--titles`; brak odczytu pamięci/modułów/linii poleceń, wstrzykiwania, haków, uprawnień.

## 6. Adaptery na rzeczywistej instalacji (tylko liczby; bez nazw gier)

`mf-gamedisc installed --json` na komputerze dowodowym (artefakt lokalny `perf-results/task025/installed-real.json`): **Steam: Verified, 48 gier** (1 wpis przestarzały odrzucony, 1 narzędzie pominięte, 0 nieczytelnych); **Epic: Verified, 2 gry** (2 narzędzia/składniki pominięte); GOG Galaxy, EA app, Ubisoft Connect, Battle.net, Xbox/Microsoft Store i pozostałe launchery z REQ-GDI-04: `Unsupported`. Łącznie 50 znanych zainstalowanych gier. Prawdziwa migawka systemu (watch/snapshot): ≈ 300 procesów, 17 okien (3 przechwytywalne), 0 kandydatów-gier (żadna gra nie była uruchomiona), launchery Steam i Epic poprawnie sklasyfikowane jako `launcher` (bez polityki źródła).

## 7. Testy

| Zestaw | Liczba | Wynik |
|---|---|---|
| Testy jednostkowe biblioteki (`cargo test -p game-discovery --lib`) | 46 | PASS |
| Kontrakt klasyfikatora na migawkach syntetycznych (`tests/classify.rs`) | 18 | PASS |
| System rzeczywisty, okna testowe `mf-fakewin` (`tests/e2e_windows.rs`) | 5 | PASS |
| Test mutacyjny (20 uszkodzeń kodu produkcyjnego; lokalny, nie bramka) | 20 | 20/20 wykrytych |

Pokrycie wymagań z zadania: błędy systemowe (nieczytelny czas/ścieżka, niekompletna migawka, uszkodzony plik reguł, przerwany zapis), współbieżność (kilka gier jednocześnie, zmiana fokusu), restart i ponowne użycie PID, zamknięcie i ponowne uruchomienie, zwalnianie zasobów (300 migawek bez wzrostu uchwytów), stabilność długotrwała (pomiar 120 s + 60 s + 205 s), regresje. **Synteza ≠ dowód środowiska rzeczywistego:** e2e używają prawdziwego systemu okien i procesów, ale nie prawdziwej gry (L-185, L-186). Test mutacyjny: pierwsza wersja skryptu testowała katalog repozytorium zamiast kopii (fałszywe „SURVIVED”); poprawiona, wynik pochodzi z poprawnej wersji; jedna mutacja (reprezentant bez filtra kwalifikowalności) wymusiła dopisanie testu (`a_manual_only_member_of_a_group_never_becomes_the_automatic_identity`).

## 8. Pomiary kosztu (`scripts/measure-task025-discovery.ps1`; mierzony wyłącznie własny proces `mf-gamedisc`; komputer dowodowy 12 rdzeni)

Kryteria zarejestrowane w nagłówku skryptu przed oficjalnym przebiegiem. Binaria zamrożone (`perf-results/task025/frozen-disc-r1|r2`, manifesty `manifest-disc-r1|r2.json`, migawki `gen-disc-r1|r2`; binaria identyczne w obu generacjach).

* **`disc-r1` (oficjalny, FAIL w 2 kryteriach — wada oceniacza, nie produktu):** wszystkie kryteria kosztu PASS, ale `DISC-CHURN-01/started` i `/ended` FAIL, bo oceniacz szukał nazwy pliku (`churngameN.exe`) w opisie zdarzenia, a ten zawiera etykietę reguły i PID. Dane r1 pokazują 26 zdarzeń `started` i 26 `ended` (wszystkie `ProcessExited`) dla 26 uruchomionych atrap — poprawne, ale kryterium w r1 pozostaje FAIL i nie jest przeklasyfikowane. Wynik zachowany: `perf-results/task025/disc-r1-result.json`.
* **`disc-r2` (oficjalny po poprawce oceniacza — dopasowanie zdarzeń po PID; binaria bez zmian): 15/15 PASS.**

| Scenariusz | CPU (% jednego rdzenia) | Uchwyty (start → koniec) | Prywatna pamięć po rozgrzewce | Szczyt WS | Migawka mean / p95 / max | Klasyfikacja mean / p95 |
|---|---|---|---|---|---|---|
| IDLE 120 s, interwał 1000 ms | 0,54 (próg ≤ 2) | 120 → 120 | +0,17 MiB (próg ≤ 2) | 6,94 MiB | 15,7 / 20,5 / 22,2 ms (p95 próg ≤ 50) | 0,65 / 1,01 ms |
| STRESS 60 s, interwał 250 ms | 2,35 (próg ≤ 8) | 114 → 114 | −0,05 MiB | 6,96 MiB | 16,0 / 21,7 / 23,0 ms | 0,62 / 1,05 ms |
| CHURN 205 s, 26 atrap (8 zabitych) | 0,77 | 114 → 114 | −0,02 MiB | 6,58 MiB | 16,5 / 22,3 / 26,7 ms | 0,64 / 1,04 ms |

CHURN: 26 uruchomionych atrap → 26 `Started` i 26 `Ended` (26 `ProcessExited`), 0 zdarzeń cudzych, 0 procesów pozostałych. Przy ≈ 300 procesach w systemie. **Niezmierzone (jawnie):** wpływ na liczbę klatek/1% low uruchomionej gry (nie uruchamiamy gier; L-185), GPU (brak API graficznego — N/A). Pojedynczy komputer, pojedynczy przebieg na scenariusz — to budżet dla pętli tła, nie ogólny dowód wydajności.

## 9. Testy w rzeczywistym systemie Windows

`PASS`: 5 testów e2e (okno `WS_EX_NOACTIVATE`, `SW_SHOWNOACTIVATE`; nie zabiera fokusu, nie wysyła zdarzeń do innych aplikacji, samo się kończy ≤ 120 s), ręczne `watch`/`snapshot`/`installed` na rzeczywistym systemie. `NOT RUN`: zmiana okna pierwszoplanowego na prawdziwym pulpicie użytkownika (zakaz przejmowania pierwszego planu), wiele monitorów/DPI, pełny ekran wyłączny, rzeczywista gra, Minecraft Bedrock, launchery inne niż Steam/Epic.

## 10. Przegląd niezależny (agent bez dostępu do kompilacji; zakres: ten crate, nie cały projekt)

Zgłoszono 4 wady istotne i ~11 drobnych. **Naprawione i pokryte testami regresji:** zminimalizowane okno traciło status kandydata (rzeczywisty prostokąt ≈ 160×28 poza ekranem), `representative()` pomijało kwalifikowalność, `block` nie propagował się na procesy potomne, trwała niekompletna migawka kończyła sesję po dwóch krokach, chwilowa tożsamość częściowa jako fałszywe „ponowne użycie PID”, niestabilne zdarzenia zmiany `via`, ciągłość przy wyjściu korzenia grupy, reguła katalogu awansowała helpery, układ biblioteki obejmował narzędzia silnika (edytor Unreal), `installdir`/`InstallLocation` z prefiksem dysku, BOM i plik tymczasowy w regułach, `Reclassified` przy zmianie `manual_eligible`, kolejność i jednokrotne raportowanie limitu sesji, `Debug` bez tytułów okien, słaba asercja w teście e2e. **Do backlogu (L-188):** białe znaki w wartościach reguł, stary format `libraryfolders.vdf`, ścieżki w `snapshot --json`, `%TEMP%` jako awaryjna lokalizacja reguł, przepełnienie `--seconds`, `explain` bez weryfikacji rodzica, okno wyścigu PID między wyliczeniem a `OpenProcess`.

## 11. Kryteria akceptacji

| Kryterium | Status | Dowód |
|---|---|---|
| K1 klasyfikacja i dowody | PASS | `tests/classify.rs`, e2e Minecraft |
| K2 brak wyboru bez dowodu/okna | PASS | `unknown_fullscreen_program…`, `user_rule_without_a_window…` |
| K3 tożsamość, PID, restart | PASS | testy trackera, e2e restart |
| K4 kilka gier, bez zgadywania | PASS | `Ambiguous`, e2e dwie gry |
| K5 blacklista absolutna | PASS | reguły, propagacja w grupie, blokada przypięcia |
| K6 koszt i zasoby | PASS (nie mierzono wpływu na grę — L-185) | §8, `disc-r2` |
| K7 brak ingerencji, prywatność | PASS (przegląd kodu i testy; brak weryfikacji zewnętrznej) | ADR 0057 §9, `unsafe` tylko w `win.rs`/fikstury |
| K8 jawne nieobsługiwane przypadki | PASS | `Unsupported`, notatki, L-184 |
| K9 testy i pomiary | **PASS w zakresie zdefiniowanym w §1 (K9 = testy deterministyczne + testy na prawdziwym systemie + pomiary); NIE obejmuje rzeczywistej gry — jej brakujący dowód ma status NOT RUN (zob. rozbicie niżej)** | §7, §8, §9 |
| K10 bramki jakości | PASS | §12 |

**Rozbicie dowodów K9 (bez zmiany kryterium):**

| Rodzaj dowodu | Status |
|---|---|
| Testy jednostkowe i kontraktowe na migawkach syntetycznych | PASS (64) |
| Testy w prawdziwym Windows na kontrolowanych oknach testowych (`mf-fakewin`) | PASS (5) |
| Adaptery Steam i Epic na rzeczywistych instalacjach (odczyt manifestów) | PASS (48 + 2 wpisy; identyfikacja instalacji, **nie** dowód wykrycia uruchomionej gry) |
| Pomiary kosztu własnego procesu | PASS (`disc-r2`, 15/15) |
| Rzeczywista rozgrywka (gra uruchomiona przez użytkownika) | **NOT RUN** — instrukcja: [MANUAL_GAME_DETECTION_TEST.md](../MANUAL_GAME_DETECTION_TEST.md) |
| Rzeczywisty fokus i przełączanie okien na pulpicie użytkownika | **NOT RUN** (L-186) |
| Wiele monitorów i DPI | **NOT RUN** (L-186) |
| Pełny ekran wyłączny | **NOT RUN** (L-186) |
| Wpływ na wydajność gry (klatki, 1% low) | **NOT RUN** (L-185) |

Kontrakt zadania dopuszczał przyjęcie silnika bez dowodów NOT RUN; koordynator zaakceptował jawnie ograniczenia L-184, L-185, L-186, L-187 i odroczenia L-188. Rzeczywisty test gry jest warunkiem wejściowym przed integracją z automatycznym nagrywaniem (D-149).

## 12. Bramki jakości i dowód końcowy

Uruchamiane po zamrożeniu dokumentacji (zmiana drzewa po końcowym Strict wymaga ponownej weryfikacji). Wynik, skrót drzewa i migawka końcowa znajdują się w lokalnym dowodzie (`perf-results/last-quality-full-strict.json`, `perf-results/task025/…`) i w raporcie końcowym dla koordynatora; ten dokument nie zawiera wyniku Strict, aby nie zmieniać drzewa po jego wykonaniu.

## 13. Ograniczenia i ryzyka

L-184 (tabele i adaptery, Bedrock niezweryfikowany), L-185 (brak pomiaru wpływu na grę), L-186 (rzeczywisty pulpit, monitory, DPI, pulpity wirtualne), L-187 (procesy chronione = tożsamość częściowa), L-188 (backlog drobnych), L-189 (naprawy z przeglądu — zamknięte). Ryzyko pozostałe: fałszywe `Possible`/pominięcie nowej gry spoza tabel (łagodzone regułą ręczną), brak integracji z UI.

## 14. Budżet

Zarejestrowane operacje kosztowne (rejestr `perf-results/task025/budget`): bramka wejściowa 209 s, kompilacje 68 s, testy mutacyjne i pozostałe prace dev 85 s, pomiary oficjalne `disc-r1`+`disc-r2` 780 s — razem ≈ 1142 s do tego punktu; bramki końcowe i ich czas — w raporcie końcowym. Budżet zadania: 7200 s (≥ 1800 s rezerwy na weryfikację końcową). Czas pracy niezależnego recenzenta liczony osobno (agent w tle).

## 15. Od czego zacząć następną sesję

(1) Zweryfikować `git status`/`git log` i zgodność z `origin/main`. (2) Zaplanować rzeczywisty test gry wg [MANUAL_GAME_DETECTION_TEST.md](../MANUAL_GAME_DETECTION_TEST.md) (wykonuje właściciel). (3) Kolejne kroki wyłącznie na osobne zadanie: integracja Game Discovery z oknem biblioteki/zasobnikiem/autostartem, silnik nagrywania (Phase 06, konsument `Selection`), pomiar z prawdziwą grą (L-185), adaptery pozostałych launchery po weryfikacji na rzeczywistych instalacjach.

## 16. Rozliczenie końcowe (publikacja)

* **Cztery istotne ustalenia recenzenta — potwierdzone testami regresji w drzewie publikowanym:** (1) zminimalizowane okno jako kandydat — `tracker::tests::a_minimized_game_keeps_its_session_and_the_selection` oraz `capturable_window_rules_cloaked_tool_owned_tiny_minimized` (prawdziwy prostokąt ≈ 160×28 poza ekranem); (2) kwalifikowalność reprezentanta grupy — `a_blocked_member_of_a_group_is_never_the_selected_identity` i `a_manual_only_member_of_a_group_never_becomes_the_automatic_identity`; (3) propagacja `block` — `block_on_a_group_root_blocks_its_child_processes_too`; (4) trwale niekompletna migawka — `persistent_incomplete_snapshots_never_end_a_session` (i `incomplete_snapshot_never_ends_sessions`). Każdy z nich zabija odpowiednią mutację w teście mutacyjnym (M13, M14, M15, M16).
* **Powiązanie `disc-r2` z kodem końcowym:** `scripts/measure-manifest.ps1 -Action Verify` dla `manifest-disc-r2.json` = PASS (236 źródeł, 5 plików konfiguracji, 2 binaria, 1 skrypt identyczne z obecnym drzewem); zamrożenie nastąpiło po wszystkich poprawkach kodu z przeglądu, a po nim zmieniała się wyłącznie dokumentacja. Binarium w `target/release` zostało później przebudowane przez bramkę Q-09 z tych samych źródeł i różni się bajtowo od zamrożonego (budowa nie jest odtwarzalna bajt w bajt); dowód wydajności dotyczy zamrożonych binariów, a wynik ręcznego testu należy podać razem ze skrótem używanego pliku.
* **Odroczenia nie otwierają obejść:** automatyczny wybór procesu z niepełną tożsamością jest niemożliwy (`auto_eligible` wymaga pełnej tożsamości; testy `partial_identity_is_never_automatic…`, mutacja M3), `block` nie da się obejść ani regułą, ani przypięciem, ani grupą (M2, M10, M15), a niekompletna migawka nie może zgłosić zakończenia sesji (M7, M14). Pozycje L-188 dotyczą ergonomii i prywatności drugiego rzędu (białe znaki w regułach, pełne ścieżki w `snapshot --json`, przepełnienie `--seconds`), nie poprawności ani wiarygodności dowodów.
* **L-189 (zamknięte):** podstawa zamknięcia = naprawa + test regresji + zabita mutacja dla każdej pozycji istotnej (lista w KNOWN_ISSUES L-189) oraz pełny Strict na drzewie publikowanym.
* **Prywatność publikowanych materiałów:** skan plików zakresu pod kątem nazw i ścieżek rzeczywistych instalacji (lista z `installed-real.json`), ścieżek profilu użytkownika i adresów e-mail: brak trafień; artefakty z prawdziwymi nazwami gier zostają w lokalnym, ignorowanym `perf-results/`.
