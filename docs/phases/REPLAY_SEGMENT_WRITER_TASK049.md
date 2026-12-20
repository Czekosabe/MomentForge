# Task 049 — Instant Replay: zapis segmentów i backend (raport fazy)

Data: 2026-12-20. Polecenie koordynatora „Tasks 049–051”, D-302/D-303. Budżet `work` 10 000 s, `final` 6 000 s, księga `task049`. Decyzja: D-311. [ADR 0077](../adr/0077-instant-replay-segment-writer.md) (PROPONOWANY). Plan i kryteria zamrożone przed seriami pomiarowymi: `perf-results/task049/plan.md` (generacja `task049-g1`, skrót SHA-256 `49e8cfad1c87c5ad…`).

**Co to jest, a czego to nie jest.** Pierwszy **działający** backend Instant Replay: jeden nadzorowany proces FFmpeg LGPL na sesję, zamknięte fragmenty fMP4 na dysku, prawdziwy model `replay-buffer` jako jedyne źródło prawdy o rotacji i pinach, klip składany ze zweryfikowanych fragmentów i publikowany atomowo. **Nie jest** dostępny użytkownikowi: `INSTANT_REPLAY_RELEASED = false`, produkcyjny panel nadal dostaje `NotReleasedBackend`; adapter `EngineBackend` jest budowany wyłącznie przez wstrzyknięcie (test / nierozpowszechniany cel integracyjny Task 051). Zapis jest dokładny co do **całych fragmentów** (strategia diagnostyczna A1-podobna) — dokładność klatkowa to Task 050 (D-311 pkt 9).

## 1. Zakres wykonany

| Element | Gdzie | Stan |
|---|---|---|
| Crate `replay-engine` (`forbid(unsafe_code)`): sesja, wejście AVI przez stdin, wyjście HLS-fMP4, parser ISO BMFF, dowód kompletności fragmentu, eksport, ochrona katalogu | `crates/replay-engine/` | wykonane, testy jednostkowe (11) + 9 testów procesowych `#[ignore]` |
| Generator syntetyczny z numerem klatki i znacznikami + audio z odnośnikiem czasu | `replay-engine/src/synth.rs` | wykonane (nie jest źródłem produktu) |
| Weryfikator klipu (dekodowanie niezależne, ciągłość numerów) | `replay-engine/src/verify.rs` | wykonane |
| Rozróżnienie „historia logicznie dostępna” / „plik gotowy do eksportu” | `replay-buffer`: `Slice.sealed`, `SaveTicket::ready()` | wykonane + test (`a_ticket_is_ready_only_when_every_segment_of_it_is_sealed`) |
| Adapter `ReplayBackend` → silnik; `save_last(secs, accepted_at)`; `folder_conflict` | `library-app/src/replay_backend.rs`, `replay_model.rs` | wykonane; test procesowy kontroler→silnik→klip |
| Bufor poza biblioteką: znacznik `.mf-replay-buffer`; skaner i watcher pomijają; odmowa dodania folderu nakładającego się | `library`, `library-app/src/app.rs` | wykonane + testy (L-324 zamknięte w zakresie testu) |
| Skrypt testów procesowych | `scripts/test-replay-engine.ps1` | wykonane |

## 2. Wyniki (generator syntetyczny; 1080p60 NVENC, 3 ścieżki AAC; nie gra, nie WGC)

- **Pierwszy zapis z żywego potoku (test `first_clip`) — PASS:** T = 24,006 s, X = 15 s; klip 10,0…24,0 s z 14 fragmentów, 840 próbek wideo, 35,4 MB; `complete = false`, przyczyna `FragmentRounding` (zaokrąglenie do całych fragmentów, nie brak historii); gotowość po 1 447 ms od polecenia; dekodowanie niezależne: klatki 600…1439 ciągłe, 0 nieczytelnych/luk/powtórzeń/przestawień; **jeden koder** (`encoder_starts = 1`, ten sam PID), fragmenty napływały w trakcie i po zapisie; zatrzymanie: kod wyjścia kodera 0, 0 plików pozostałych, w katalogu klipów wyłącznie gotowy klip.
- **Scenariusze (9, wszystkie PASS):** rotacja i zgodność indeksu z katalogiem (≈ 15–17 segmentów dla historii 15 s, playlista ≤ 5, 0 błędów usuwania); piny i nakładające się zapisy (dwa osobne klipy, piny zwolnione, rotacja wznowiona; T = chwila przyjęcia); Stop w trakcie oczekiwania na ogon (brak `.part`); utrata źródła (klip z `TailNotArrived`, bez materiału po utracie) i śmierć kodera (`Fault`, kod ≠ 0, wcześniejsza historia nadal zapisywalna); szczątki poprzedniego przebiegu rozpoznane i usunięte, obcy plik zachowany, nic nie opublikowane; limit eksportu (`export-quota`, piny zwolnione); ogon, który nie dotarł (150 ms) → klip zakończony ≤ T i oznaczony jako niepełny; plik, którego nie da się usunąć (blokada bez `FILE_SHARE_DELETE`) → liczony, ponawiany, usunięty po zwolnieniu, reszta rotuje dalej; polecenie przyjęte w przeszłości nie bierze materiału po T (klatki kończą się przed T, nie zaczynają przed T−X).
- **Kontroler → silnik → klip (test w `library-app`) — PASS:** odmowa przy wyłączonym, włączenie (Preparing → Buffering → HistoryAvailable), `folder_conflict` zwraca prawdę dla bufora, zapis 15 s przyciskiem, jeden gotowy `.mp4` w katalogu klipów (bez `.part`), przechwytywanie trwa po zapisie, wyłączenie usuwa prywatny bufor.
- **Mutanty reguł silnika:** E01 (przesunięcie T) KILLED; E02 (dodatkowy fragment po T) początkowo SURVIVED → dodany test „polecenie z przeszłości” → KILLED; E03 (otwarty/ucięty fragment uznany za kompletny) KILLED; E04 (mieszanie sesji: sweep usuwa żywą sesję) KILLED; E05 (obejście `ready()`) SURVIVED — **równoważny na poziomie silnika** (eksport czyta wyłącznie fragmenty zaakceptowane przez obserwatora, otwarty fragment nie jest w `segs`; obrona wielowarstwowa), a mutant modelu `ready()` jest pokryty testem modelu.
- **Kontrola jakości:** clippy `-D warnings` czysty (`replay-engine`, `replay-buffer`, `library`, `library-app`, wszystkie cele); `cargo fmt` czysty.
- **Licznik wywołań FFmpeg/ffprobe: 109 przy limicie 80 — LIMIT PRZEKROCZONY o 29** (3 próba wykonalności; ≈ 27 pierwsze przebiegi i scenariusze; ≈ 22 pięć przebiegów mutantów procesowych; reszta ponowne pełne przebiegi zestawu po przeglądzie §4 i po nowych testach). Liczono wszystkie procesy FFmpeg/ffprobe z dzienników `calls.log` (także nieudane próby i procesy potomne). Brak zgody na przekroczenie; nie przenoszę go na Task 050 (limit 180 liczony od zera), a ponowne pełne przebiegi zestawu w Task 050/051 ograniczam do testów dotkniętych zmianą (L-330).

## 3. Ograniczenia i NOT RUN

- Dokładność klatkowa polecenia w środku fragmentu, 335-sekundowy test decydujący, trzy ścieżki audio na całej długości, CF2 — **Task 050**.
- Aplikacja uruchomiona z panelem, PL/EN, WGC własnego okna, awarie na plikach (uszkodzony init/fragment, brak indeksu, zamknięcie w trakcie zapisu), koszt zasobów, test 8 h — **Task 051 / NOT RUN**.
- Test restartu aplikacji po awarii z prawdziwym indeksem: szczątki są rozpoznawane i usuwane (nigdy nie publikowane); odtwarzanie historii po restarcie **nie** jest zaimplementowane (decyzja: sesja po restarcie zaczyna pusty bufor — D-311).
- Wynik syntetyczny nie rozstrzyga wydajności w grze (limity 1080p60 pozostają otwarte: strata ≤ 0,5 %, cel 0,25 %).

## 4. Niezależny przegląd kodu przed publikacją

Przegląd (`/code-review medium`, osobny agent, tylko odczyt) po pierwszym przebiegu bramek (quick 14/0, test-publication 101/0, test-gates 167/0, Strict PASS na drzewie sprzed poprawek) wskazał 4 ustalenia istotne i 4 drobne; drzewo zmieniono, więc bramki zostały uruchomione od nowa (próba 2). Poprawione:

| Ustalenie | Poprawka |
|---|---|
| Nieudany `append`/`seal` zostawiał segment modelu otwartym; każdy następny fragment byłby odrzucany | segment jest oznaczany jako uszkodzony (`mark_damaged`), plik usuwany |
| Oś czasu kotwiczona do pierwszego *zaakceptowanego* fragmentu (przesunięcie o ≥ 1 s, gdy pierwszy fragment odpadł) | kotwica = `base_dts − numer·fragment_seconds·timescale` (początek strumienia) |
| Pętla czekania na ogon nie kończyła się przy `force`, gdy zakres nie był gotowy | przy `force` błąd jawny `tail-not-ready` |
| `sweep_stale` mógł usunąć żywą sesję innej instancji | folder zapisany w ciągu ostatnich 30 s jest pomijany (test jednostkowy + test procesowy) |
| (drobne) zamknięcie aplikacji w stanie `Starting`; flaga `accepted_any`; pusty plik rezerwujący nazwę widoczny dla biblioteki | dołączenie wątku startu i zatrzymanie silnika; flaga; publikacja przez twarde dowiązanie (z awaryjnym rezerwowaniem nazwy) |
| (drobne) klip krótszy niż zamówiony przy zapisie całych fragmentów | znane (L-326), Task 050 |

Przy okazji test procesowy porównujący bajty modelu z katalogiem był wyścigiem (dwa odczyty nie są jedną migawką działającej sesji) — poprawiony tolerancją jednego fragmentu (błąd testu, nie produktu; PASS po poprawce). Pełny zestaw procesowy po poprawkach: 8/9 PASS w pierwszym przebiegu (FAIL wyłącznie tego wyścigu), po poprawce testu 9/9.
