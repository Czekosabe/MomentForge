# ADR 0076 — Instant Replay: kontrakt sterowania (przycisk i skrót), model stanów i bramka wydania (D-310)

Status: **PROPONOWANY** (agent, Task 048, 2026-12-20; do oceny koordynatora). Uzupełnia [ADR 0074](0074-instant-replay-buffer-storage.md) (model bufora) i [ADR 0075](0075-instant-replay-media-pipeline.md) (potok medialny) o warstwę sterowania. Dotyczy REQ-REP-01, REQ-REP-14, REQ-HKY-01…06. Dowody: [raport Task 048](../phases/UI_HOTKEYS_TASK048.md).

> Decyzja koordynatora (polecenie „Tasks 049–051”, 2026-12-20): wspólny kontroler **przyjęty**; domyślne Ctrl+Shift+F8 (bufor), F9 (nagrywanie ręczne), F10 (zapis klipu); Ctrl+Shift+F11 to tylko propozycja przyszłego mikrofonu — **nie rejestrować**; wybory użytkownika zachowane; skróty globalne, autostart i przechwytywanie domyślnie WYŁĄCZONE; `INSTANT_REPLAY_RELEASED = false` w całym zakresie, bez flagi/zmiennej/ustawienia obejścia.

## Kontekst
Model bufora (Task 046) i pomiary potoku (Task 047) istnieją, ale **nie ma produkcyjnego backendu** zapisującego segmenty. Polecenie koordynatora wymaga sekcji interfejsu, stanów, skrótów i jednolitego kontraktu przycisk/skrót, a zarazem zakazuje udawania działającej funkcji i publikowania aktywnego backendu bez warunków bezpieczeństwa.

## Decyzja (proponowana)
1. **Jeden kontroler, jedna ścieżka poleceń.** `ReplayController::command(polecenie, pochodzenie, czas)` obsługuje przycisk i skrót; odpowiedź zależy od stanu i polecenia, nie od pochodzenia. Pochodzenie różni się tylko ochroną przed powtórzeniami (skrót, okno 500 ms osobno dla przełączania i zapisu) i widocznością odmowy (odmowa po skrócie otwiera okno).
2. **Backend za cechą (`trait ReplayBackend`).** Produkcyjnie `NotReleasedBackend` (odmawia wszystkiego z przyczyną „niedostępne w tej wersji”). Backend testowy napędza prawdziwy `replay_buffer::Buffer` i istnieje **wyłącznie w `#[cfg(test)]`**.
3. **Bramka wydania = stała `INSTANT_REPLAY_RELEASED` (domyślnie `false`).** Dopóki `false`: skróty Instant Replay nie istnieją w konfiguracji ani w rejestracji systemowej, przyciski są wyłączone z podpowiedzią przyczyny. Przestawienie stałej jest **osobną decyzją** po spełnieniu warunków z raportu §7 (produkcyjny backend z własnym ADR, test 8 h, źródła audio po autoryzacji, zgodność odtwarzaczy, decyzja o domyślnych kombinacjach).
4. **Przechwytywanie nigdy nie jest zapisywane jako włączone.** Po uruchomieniu aplikacji Instant Replay jest wyłączony; ustawienia (`replay.txt`: długość historii, długość zapisu) są ścisłe, atomowo zapisywane, nowszy format zachowany, uszkodzony zastąpiony z komunikatem.
5. **Brak materiału = brak klipu.** Kontroler odmawia zapisu przy `available_ms == 0` **przed** zapytaniem backendu; nie wybiera źródła automatycznie; klip krótszy niż zamówiony jest jawnie oznaczony.
6. **Skróty:** akcje `ToggleReplay` i `SaveReplay` dołączają do konfiguracji tylko przy `INSTANT_REPLAY_RELEASED`. Istniejące powiązania użytkownika nie są nadpisywane: domyślna kombinacja migrowanej akcji, która koliduje z użytkownika, staje się „brak”. Domyślne: przełączanie IR Ctrl+Shift+F8 (poprzednio F11), nagrywanie Ctrl+Shift+F9, zapis ostatnich X Ctrl+Shift+F10, mikrofon Ctrl+Shift+F11 (poprzednio F8); zamieniane są tylko akcje niezaimplementowane lub nowe.
7. **Tylko ukończone klipy trafiają do biblioteki.** Plik zapisu w toku nosi nazwę nieindeksowaną (`*.part`, `.mf-tmp-`); katalog bufora produkcyjnego **musi leżeć poza korzeniami biblioteki** (`init.mp4` jest rozpoznawalnym nośnikiem — L-324).
8. **Dziennik** zawiera przejścia stanów i polecenia z kodami; **nigdy** nazw źródeł, tytułów okien ani ścieżek (test prywatności).

## Konsekwencje
- Interfejs, stany i kontrakt są gotowe i sprawdzone na modelu; **żadna funkcja przechwytywania nie jest dostępna użytkownikowi**.
- Backend produkcyjny musi implementować `ReplayBackend` i przejść te same scenariusze (testy w `replay_synth` można uruchomić na nim po dodaniu adaptera).
- Wartości bajtowe limitów (2,5 MB/s obrazu, 24 kB/s na ścieżkę audio, +120 s) są założeniami z ADR 0074/0075 do weryfikacji na rzeczywistym potoku.

## Odrzucone alternatywy
- **Rejestracja skrótów Instant Replay z odmową „niedostępne”**: zajmowałaby kombinacje systemowe bez funkcji i naruszałaby „bez udawania”.
- **Automatyczny wybór źródła przy zapisie bez materiału** (polecenie §6: niedozwolone).
- **Stan „włączone” zapamiętywany między uruchomieniami**: sprzeczny z „capture OFF at first launch / auto-start OFF”.
- **Osobna ścieżka obsługi skrótu**: ryzyko rozjazdu reguł (mutant M04 wykrywa takie rozjazdy).
