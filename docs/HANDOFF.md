# HANDOFF — wznowienie pracy w nowej sesji

Krótki punkt wznowienia (≈ 6 KB; wzór: decyzje aktywne, odrzucone podejścia, otwarte kroki z oznaczeniem pochodzenia). **Stan projektu** jest wyłącznie w [PROJECT_STATE.md](PROJECT_STATE.md); tutaj tylko to, czego potrzeba do następnego kroku. Pełna dawna treść HANDOFF (zgody historyczne, rekomendacje po każdym zadaniu, pułapki P01): [archiwum](archive/2026-12-11/HANDOFF-to-2026-12-11.md).

**Ostatnia aktualizacja:** 2026-12-11, checkpoint Documentation Consolidation ([raport](phases/DOCS_CONSOLIDATION.md)).

## Gdzie jesteśmy

- Ostatni opublikowany commit przed checkpointem: `17e7e35` (Task 031, commit 29). Checkpoint dokumentacyjny publikowany jako commit 30 `docs: consolidate project knowledge and extend capture requirements` wyłącznie po zaliczeniu wszystkich kontroli (wynik: raport §9).
- Aktualne zadanie: checkpoint Documentation Consolidation — zakończony lokalnie, do oceny koordynatora; Task 032 nierozpoczęty, czeka na autoryzację mikrofonu przez właściciela.

## Aktywne decyzje (obowiązujące teraz)

- Dokumenty startowe skrócone; historia wyłącznie w `docs/archive/` (dosłownie, SHA-256 w `manifest.json`, kontrola DOC-10) — D-232, ADR 0064.
- Procedury przed ryzykownymi operacjami: [AGENTS.md §2a](../AGENTS.md#2a-obowiązkowy-odczyt-przed-operacją) (EVIDENCE, PUBLICATION, DIAGNOSE, RETRO).
- Wymagania źródeł przechwytywania i skrótów: [REQUIREMENTS §W](REQUIREMENTS.md#w-źródła-przechwytywania-i-skróty-klawiszowe-wymagania-właściciela-2026-12-11) — specyfikacja i plan, **nie** autoryzacja przechwytywania (D-233, D-234).
- Odczyt listy urządzeń wejściowych audio bez otwierania strumieni — wykonany w tym checkpoincie; identyfikatory urządzeń tylko lokalnie (`perf-results/docs-consolidation/`, poza Git) i w raporcie dla koordynatora.

## Odrzucone podejścia (nie powtarzać)

- ~~Automatyczna klasyfikacja ograniczeń jako „zamknięte” po każdym słowie statusu~~ → archiwizowane są tylko wiersze z jednoznacznym statusem zamknięcia; wątpliwe zostają w pełnej treści (ryzyko ukrycia otwartego warunku).
- ~~Wyłączenie `docs/archive/` z kontroli DOC-03 po katalogu~~ → wyłączone są wyłącznie pliki wymienione w manifeście i chronione skrótem (DOC-10); każdy inny plik archiwum jest sprawdzany.
- ~~Plik `CLAUDE.md` w archiwum pod oryginalną nazwą~~ → nazwa `CLAUDE-to-2026-12-11.md` (narzędzie ładowałoby zagnieżdżony `CLAUDE.md` jako instrukcje).
- ~~Instalacja skillsów/pluginów pstack, gstack, wiki/MCP~~ → wyłącznie koncepcje opisane własnymi słowami ([EXTERNAL_INSPIRATIONS](research/EXTERNAL_INSPIRATIONS.md)).

## Blokery

- Mikrofon (Task 032): wymagana osobna, wyraźna autoryzacja właściciela — tekst propozycji poniżej.
- D-149 (rzeczywisty test gry) przed integracją wykrywania gier z nagrywaniem; L-234 przed rzeczywistymi aplikacjami.

## Następne kroki

1. Open. Ocena checkpointu przez koordynatora (raport [DOCS_CONSOLIDATION](phases/DOCS_CONSOLIDATION.md)).
2. Open. Po autoryzacji właściciela: Task 032 wg propozycji niżej; najpierw migawka i budżet ([EVIDENCE](procedures/EVIDENCE.md)).
3. Open. Bez autoryzacji mikrofonu: Task 032 ograniczony do kodu i testów na źródłach symulowanych.
4. Open. Kolejność kolejnych etapów (źródła obrazu, Instant Replay, skróty): [ROADMAP](ROADMAP.md#proponowana-kolejność-realizacji-do-decyzji-koordynatora) — do decyzji koordynatora.

## Task 032 — propozycja (rekomendacja agenta, do decyzji koordynatora i właściciela)

Pierwsze rzeczywiste niezależne źródło audio: **jedno wskazane przez właściciela urządzenie wejściowe (mikrofon)** przez WASAPI capture w trybie współdzielonym, bez zmiany urządzenia domyślnego, głośności, formatu ani routingu; przechwytywanie wyłącznie urządzenia o zapisanym identyfikatorze punktu końcowego (bez powrotu do innego urządzenia ani dźwięku systemu); osobna ścieżka na wspólnej osi czasu; obserwacja zegara urządzenia (`IAudioClock` vs QPC, ppm); korekcja dryfu z Task 030 na rzeczywistym zegarze; utrata urządzenia jako trwała utrata z liczoną ciszą; nagrania wyłącznie lokalnie w `perf-results/`, nigdy w Git, usuwane po zadaniu, analiza tylko miarami obiektywnymi (poziom, ppm, znaczniki), bez odsłuchu i bez przetwarzania mowy. Pełny dawny opis: [archiwum HANDOFF](archive/2026-12-11/HANDOFF-to-2026-12-11.md#następne-rekomendowane-zadanie).

**Tekst wymaganej autoryzacji właściciela (propozycja):** „Autoryzuję w Task 032 przechwytywanie dźwięku wyłącznie z urządzenia wejściowego <nazwa urządzenia, identyfikator punktu końcowego> w trybie współdzielonym, w łącznym czasie nie dłuższym niż <N> s, przez pojedyncze przebiegi nie dłuższe niż 300 s, wyłącznie na potrzeby pomiaru zegara, synchronizacji, korekcji dryfu i obsługi utraty urządzenia. Nagrania pozostają lokalnie poza Git w perf-results i zostaną usunięte po zakończeniu zadania; nie wolno ich odsłuchiwać, transkrybować ani wysyłać. [Zezwalam / Nie zezwalam] na odtwarzanie sygnału testowego z własnego generatora przez głośniki w trakcie pomiaru. Nie autoryzuję zmiany urządzenia domyślnego, głośności, formatu ani routingu, przechwytywania innych urządzeń, dźwięku systemu, gier ani prywatnych aplikacji.” Rekomendowany łączny limit i urządzenie: raport checkpointu §10.

## Pułapki (aktualne)

- Rust wyłącznie po `. .\scripts\env.ps1`; narzędzia cargo w `tools/` (ignorowane).
- Pełne `test-gates` ≈ 1100–1200 s (L-241): uruchamiać z limitem przyznanym przez koordynatora.
- `docs/archive/` nie edytuje się; zmiana treści archiwum lub usunięcie wiersza indeksu daje DOC-10 FAIL.
