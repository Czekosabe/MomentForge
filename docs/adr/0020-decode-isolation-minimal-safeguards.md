# ADR 0020 — Izolacja dekodowania: minimalne zabezpieczenia w procesie, bez procesu pomocniczego (D-061)

Status: **Rekomendowana, do przeglądu koordynatora** (agent, Task 011). Data: 2026-12-02. Rozszerza decyzję D-054 (brak procesu pomocniczego dla pamięci miniatur).

## Kontekst

Task 011, część B pkt 8: nie wprowadzać procesu pomocniczego wyłącznie po to, by zmniejszyć pamięć okna; zapewnić minimalne zabezpieczenia przed zablokowanym dekoderem, niekończącym się odczytem, awarią natywną, nieprawidłowym plikiem i nieograniczonym oczekiwaniem przy zamykaniu. Limit czasu interfejsu nie jest dowodem, że natywny wątek się zatrzymał.

## Decyzja

1. **Proces pomocniczy NIE jest wprowadzany.** Pamięć okna nie jest powodem (pomiary Task 010: suma pamięci procesów w szczycie jest taka sama bez względu na miejsce dekodera).
2. **Zabezpieczenia w procesie (zaimplementowane i testowane, ISO-01):**
   - bramka kontenera przed Media Foundation (`media_core::probe`; pliki ucięte/uszkodzone/śmieci odrzucane przed natywnym kodem, PLY-11);
   - watchdog odczytu per ścieżka: dekoder, który nie zwraca w limicie, daje stan `Stalled`, ścieżka jest pomijana, reszta gra dalej;
   - wyjście audio z limitem 2 s na każde wywołanie sterownika (jeden własny wątek); po przekroczeniu — przejście na ciszę na tej samej pozycji;
   - zamknięcie ograniczone (silnik; wideo 3 s w adapterze); wątki, które nie wróciły, są **odłączane i liczone** (`detached`), raportowane w `CloseReport`, a testy żądają zera w przebiegach prawidłowych;
   - upływ limitu **nie** oznacza zatrzymania natywnego wątku: wątek odłączony może trzymać uchwyt pliku/dekodera do końca procesu — znane ograniczenie (KNOWN_ISSUES).
3. **Czego ochrona w procesie NIE daje:** awaria natywna (naruszenie pamięci w dekoderze/sterowniku) kończy cały proces okna; nieskończona pętla w natywnym kodzie zajmuje rdzeń do końca procesu.
4. **Projekt procesu pomocniczego (niezbudowany) — gdy będzie potrzebny** (np. formaty z drugiego backendu, ADR 0022, albo biblioteka natywna spoza systemu): osobny `mf-decoder.exe` na klip, rurka nazwana lub pamięć współdzielona z klatkami (bufor pierścieniowy o stałym rozmiarze), nadzorca z `Job Object` (zabicie przy zamknięciu okna), handshake wersji, restart jednej sesji bez restartu okna. Koszty: kopia lub współdzielenie klatek (1080p BGRA ≈ 8 MiB/klatkę), dodatkowa pamięć procesu (rząd kosztu D3D11 + dekoder, ≈ 200 MiB wg pomiarów miniatur), dodatkowe opóźnienie seeku przez IPC, złożoność zamknięcia i testów awarii, nowy artefakt w manifestach. Uzasadnienie dopiero z pomiarów lub z włączenia natywnej biblioteki spoza systemu.

## Konsekwencje

Prostota i niskie koszty teraz; zachowane ryzyko całego procesu przy awarii natywnej (KNOWN_ISSUES).

## Weryfikacja / warunki ponownej oceny

ISO-01 (testy wtrącania usterek `player`, `audio-win`), PLY-09/10/11. Ponowna ocena przy wprowadzeniu FFmpeg lub innej biblioteki natywnej.
