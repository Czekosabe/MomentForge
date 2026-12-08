# ADR 0056 — HEVC jako źródło edycji, integralność dowodu publikacji i rozdzielenie poprawności od czasu (D-139…D-143)

Status: **Przyjęty** (Task 024). Uzupełnia ADR 0052 (delegowana autoryzacja publikacji), ADR 0053/0054 (dowód punktów dostępu), ADR 0055 (organizacja klipów).

## Kontekst
(1) Wiązanie dowodu pełnego Strict z drzewem było w praktyce zerowe od commitu 16 (L-168): skrót drzewa był pobierany przez wywołanie, które własna kontrola przeciw nadpisaniom testowym odrzucała, a zapisany tekst odmowy porównywano sam ze sobą. (2) Testy czasowe w trybie debug w równoległym przebiegu mierzyły obciążenie maszyny, nie zapytania (L-169). (3) Edytor i eksport przyjmowały tylko H.264; dowód bezpiecznego startu kopiowania (`edit_core::gop`) rozumiał tylko AVC, więc dla HEVC zapis szybki polegał wyłącznie na znacznikach klatek kluczowych.

## Decyzja
1. **Jeden zwalidowany mechanizm skrótu drzewa (D-139).** Skrót liczy wyłącznie `check-publication.ps1` (`ContentHash`/`CommitHash`), wynik przechodzi przez wspólny walidator `scripts/mf-evidence.ps1` (dokładnie jedna linia 64 znaków hex, kod wyjścia sprawdzany natychmiast), a `quality.ps1` zapisuje dowód schema 2 z typowanymi polami obowiązkowymi. Zmiana drzewa w trakcie Strict unieważnia dowód. `Authorize`/`PreCommit` wiążą dowód z drzewem roboczym, `PrePush` z zatwierdzoną treścią (HEAD). Brak globalnego `MF_PUB_TEST=1` i brak `-Root` w ścieżce produkcyjnej.
2. **Poprawność i czas rozdzielone (D-140).** Testy poprawności bez limitu czasu w każdym `cargo test`; testy czasowe (limity bez zmian) są `#[ignore]` i uruchamiane przez wymaganą bramkę Q-22 sekwencyjnie z mierzonym obciążeniem (cicha maszyna: FAIL, zajęta: BLOCKED, bez powtarzania do skutku).
3. **HEVC jako źródło (D-141).** Dowód punktów dostępu rozumie `hvc1`/`hev1` (IDR_W_RADL/IDR_N_LP = bezpieczny start; CRA/BLA nie; warstwa ≠ 0 odrzucona; `recovery_poc_cnt` jako `se(v)`). Eksport akceptuje źródło `hevc` przy niezmienionych warunkach 8 bitów/SDR/4:2:0 i kodery NVENC; zapis dokładny z HEVC pozostaje odrzucany (NotVerified), bez cichej zmiany kodeku.
4. **Cięcie audio w sekundach dla podstaw czasu, które nie są częstotliwością próbkowania (D-142).** Dla MP4 tekst filtra jest niezmieniony.
5. **Dokładna wartość liczbowa i scalanie tożsamości (D-143).** Edytor reguł zachowuje oryginalną wartość nietkniętej reguły; przy awansie tożsamości duplikaty tagów i członkostw są scalane w transakcji skanu (wcześniejszy czas wygrywa), dane `user_data` nie są scalane.

## Konsekwencje
Dowód publikacji jest rzeczywiście związany z drzewem i commitem; bramki mają jedną, przetestowaną ścieżkę. Testy czasowe są powtarzalne i uczciwe wobec obciążenia. HEVC działa w zapisie szybkim i eksporcie na materiale syntetycznym; odtwarzanie i seek HEVC w oknie pozostają eksperymentalne i niezmierzone w tym zadaniu. Konserwatywny dowód CRA może zawęzić zapis szybki do pierwszego punktu startu (bezpieczne, nie szybkie).

## Uzupełnienie po przeglądzie (remediacja Task 024, lokalna)
Zakres skrótu drzewa: pliki **nieignorowane** przez Git (ignorowane są wyłączone); końce linii (CRLF/LF) wg filtra Git przy `hash-object`, więc skrót zależy od normalizacji Git; nazwy różniące się tylko wielkością liter oraz nazwy z łamaniem linii są **odrzucane**, nie zgadywane; sortowanie porządkowe (bez kultury). Walidator odrzuca dowód pusty/null/tablicę/niepełny; `head` dowodu musi równać się commitowi nadrzędnemu publikowanego zakresu. Odczyt wyjścia `git hash-object --stdin-paths` jest asynchroniczny (inaczej zawiesza się przy ≥ 650 długich ścieżkach).


## Rozważone alternatywy
Dodać `hevc` do listy dozwolonych kodeków zapisu dokładnego bez weryfikacji (odrzucone: brak dowodu, ryzyko cichej zmiany); uznawać CRA po czasach prezentacji (odrzucone: zależy od danych pomocniczych, nie od strumienia); naprawić L-168 przez wyłączenie kontroli nadpisań testowych (odrzucone: słabi zabezpieczenie).