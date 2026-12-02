# ADR 0019 — Architektura odtwarzacza, wielościeżkowe audio i wyjście WASAPI w trybie współdzielonym (D-060)

Status: **Rekomendowana, do przeglądu koordynatora** (agent, Task 011). Data: 2026-12-02. Rozwija [ADR 0014](0014-process-split-library-player-editor.md) (podział modułów) i wyniki PoC z Phase 01 (P01-G).

## Kontekst

Biblioteka z Phase 02 miała podgląd jednej ścieżki wideo bez dźwięku. Task 011 wymaga pierwszego funkcjonalnego odtwarzacza: wiele niezależnych ścieżek audio (bez sztucznego limitu), osobna głośność i wyciszenie każdej ścieżki, jeden zegar prezentacji, dokładny seek, jasne błędy oraz model, który później da się użyć w edytorze. Ścieżki nigdy nie dostają ról (gra / czat / mikrofon / muzyka) na podstawie numeru.

## Decyzja

1. **Cztery warstwy, każda z jedną odpowiedzialnością.**
   - `crates/player` — model i silnik, **bez `unsafe`, bez zależności od systemu**: czas w jednostkach 100 ns, miks 48 kHz / stereo / `f32` w blokach 480 ramek, ograniczone kolejki (pierścienie), wzmocnienie i wyciszenie per ścieżka i główne (rampa na blok), jawna polityka obcinania (liczona, nie ukrywana), generacje seeku (po seeku nie dociera przeterminowana próbka), licznik niedomiarów, watchdog odczytu i **ograniczone** zamknięcie (`shutdown` raportuje wątki dołączone i odłączone). Podwójne testowe (`sim`): źródła tonów kodujące pozycję, wyjście symulowane i ciche.
   - `crates/audio-win` — jedyny kod `unsafe` ścieżki audio: **WASAPI, tryb współdzielony**, jeden własny wątek COM, każde wywołanie z limitem 2 s; wywołanie, które nie wraca, blokuje tylko ten wątek (odłączony i liczony), silnik przechodzi na wyjście ciche. Format strumienia stały (48 kHz, 2 kanały, `f32`, `AUTOCONVERTPCM`). Zamknięcie wyjścia zwalnia punkt końcowy.
   - `crates/player-mf` — `Session`: dekodowanie wideo Media Foundation (Source Reader + D3D11 z PoC) + po jednym wątku dekodującym MF na ścieżkę audio + wyjście. Sesja nie zna interfejsu.
   - `crates/library-app` (`video.rs`) — wąski adapter wątku odtwarzacza: komendy (`Open/Play/Pause/Stop/Seek/SetTrack/SetMaster/Close/Quit`), skrzynka ostatniej klatki, ograniczone zamknięcie (3 s). Interfejs (egui) nigdy nie czeka na dekoder ani urządzenie.
2. **Zegar prezentacji = zegar urządzenia audio.** Pozycja silnika to liczba ramek faktycznie **odtworzonych** (zapisane − zbuforowane), z ekstrapolacją ≤ 25 ms; wideo jest ponownie kotwiczone do tej pozycji po przekroczeniu dryfu. Przed startem urządzenia pozycja stoi, więc obraz nie wyprzedza dźwięku. Bez urządzenia (cisza, test) zegarem jest symulacja urządzenia.
3. **Synchronizację mierzymy w jednym, nazwanym etapie:** czas nośnika klatki przekazanej prezenterowi GPU minus pozycja audio w tej chwili. To **nie** jest pomiar tego, co wychodzi z głośnika ani z monitora; raporty tak to nazywają.
4. **Tożsamość ścieżek:** nazwa pochodzi z kontenera (`media_core`/`container`), pokazywana tylko gdy powiązanie ścieżki ze strumieniem backendu jest zweryfikowane (po identyfikatorze) albo wynika ze zmierzonej reguły kolejności (MP4: strumienie audio w Media Foundation są w odwrotnej kolejności); w przeciwnym razie etykieta neutralna („Ścieżka n”). Żadnej roli z numeru. Brak limitu liczby ścieżek: zasoby są ograniczone **na ścieżkę** (jeden wątek, jeden pierścień), a nie liczbą ścieżek; koszt rośnie liniowo i jest raportowany (PLY-04 mierzy do 8 ścieżek).
5. **Tylko WASAPI shared.** Bez trybu wyłącznego, bez pętli zwrotnej i mikrofonu, bez zmiany urządzenia domyślnego, głośności punktu końcowego ani sesji innych aplikacji, bez zależności od SteelSeries Sonar. Domyślny punkt końcowy na maszynie właściciela może być wirtualnym urządzeniem producenta peryferiów — to stan systemu, nie decyzja aplikacji (zob. KNOWN_ISSUES).
6. **Zakres formatów:** wideo przez Media Foundation (H.264 natywnie; VP9/AV1 przez dekodery rozszerzeń, jeśli zainstalowane). **HEVC nie jest dekodowalne** na tej maszynie (0xC00D5212); adapter okna biblioteki ma bramkę (`probe_file`), która dopuszcza **wyłącznie H.264** i pokazuje powód z odesłaniem do Phase 03-B. Drugi backend: [ADR 0022](0022-second-decoder-backend-hevc-plan.md) (Proponowany).
7. **Zależności:** żadnego nowego pakietu; `audio-win` używa wyłącznie dodatkowych funkcji istniejącego crate `windows` (`docs/DEPENDENCIES.md`), każdy blok `unsafe` ma komentarz SAFETY i wpis w `docs/UNSAFE_INVENTORY.md`.

## Konsekwencje

- Automaty są niesłyszalne: symulowane urządzenie (zegar i próbki policzalne) oraz cyfrowa cisza na rzeczywistym punkcie końcowym. Słyszalny test jest możliwy wyłącznie na syntetycznym sygnale i za osobną zgodą (w Task 011 nie użyty).
- Silnik jest gotowy dla edytora (pozycja, seek, niezależne ścieżki), ale **nie** zawiera przycinania, łączenia ani eksportu.
- Pomiar pozycji względem próbek faktycznie pobranych przez urządzenie jest dostępny tylko dla urządzenia symulowanego; na rzeczywistym punkcie końcowym pozycja wynika z `GetCurrentPadding` (PLY-06/07).
- Wątek dekodujący jest per ścieżka: twardy limit nie istnieje, ale pomiar obejmuje tylko do 8 ścieżek (nie wnioskujemy dalej).

## Weryfikacja / warunki ponownej oceny

Testy `cargo test -p player`, `-p audio-win`, `-p player-mf`; scenariusze PLY-01…PLY-14 z `mf-playtool`. Ponowna ocena: HEVC/drugi backend (ADR 0022), potrzeba mierzenia fizycznego opóźnienia (osobne zadanie, wymaga sprzętu), wzrost liczby ścieżek ponad zmierzone.
