# ADR 0015 — Sonda metadanych: utwardzony parser kontenerów jako bramka przed Media Foundation (D-050)

Status: **Accepted jako zasada dla `crates/media-core`** (agent, Task 009; do przeglądu koordynatora). Data: 2026-12-02. Powiązane: L-41 (wyciek uchwytów MF przy nierozpoznanych plikach), [ADR 0010](0010-playback-backend-poc.md).

## Kontekst

Biblioteka skanuje foldery wskazane przez użytkownika, czyli **dane niezaufane**: obcięte, puste, zapętlone lub celowo złośliwe pliki. Wnioski z PoC: (1) parser kontenerów z P01-G miał wady (m.in. panika przy rozszerzonym rozmiarze pudełka, nieograniczone mnożenia `i64`, pełne przejście po wszystkich blokach Matroska, wczytywanie `moov` do 256 MiB); (2) `MFCreateSourceReaderFromURL` wycieka 4 uchwyty na każde nieudane otwarcie pliku nierozpoznanego przez MF (L-41), więc nie może być narzędziem do „sprawdzenia, czy plik jest klipem”.

## Decyzja

1. Metadane (kontener, kodek, rozdzielczość, fps, czas, ścieżki audio) wyznacza **własny parser kontenerów** (`media-core`, tylko `std`, `#![forbid(unsafe_code)]`), **bez dekodowania** klatek, odczytujący wyłącznie nagłówki/indeksy.
2. Parser ma jawne budżety (`ContainerLimits`): `moov` ≤ 64 MiB, ≤ 64 ścieżki, ≤ 20 000 bloków Matroska skanowanych, ≤ 4096 pudełek najwyższego poziomu, ≤ 100 000 elementów poziomu 1; arytmetyka sprawdzana (`checked_*`/saturating); przekroczenie limitu daje jawny stan, nie panikę i nie wymyślone wartości.
3. Wynik ma jawny stan z zamkniętego zbioru (`MetaState`: `Pending` / `Complete` / `Partial` / `Unsupported` / `Damaged` …) i tekst powodu; pola niewyznaczone pozostają puste (nie zgadujemy). Tożsamość ścieżek audio ma jawny status (`TrackIdentity::Ambiguous` oznacza zakaz użycia niszczącego/eksportu — na potrzeby przyszłego edytora).
4. **Bramka przed MF:** `quick_check_file` odrzuca plik, zanim trafi do Media Foundation (odtwarzacz i miniatury). Plik uszkodzony wewnątrz, ale parsowalny, nadal może trafić do MF — pozostałość L-41 (+2 uchwyty/100 cykli w PoC) jest mierzona w LIB-12 i raportowana, nie ukrywana.
5. 16 testów „wrogich wejść” (`crates/media-core/tests/hostile.rs`) są częścią bramki jakości (Q-07); nowe klasy wejść dopisujemy testem przy każdej wykrytej wadzie.

## Konsekwencje

- Własny parser to kod do utrzymania; ograniczony do MP4/ISO-BMFF i Matroska/WebM (kontenery z korpusu i typowe dla nagrań). Inne kontenery → stan „nieobsługiwany” z powodem, nie próba zgadywania.
- Parser nie dowodzi, że plik da się zdekodować; dekodowalność ustala dopiero odtwarzacz/miniatura (jawny placeholder przy błędzie).
- Przy dodaniu FFmpeg (ADR 0011) sonda pozostaje bramką, a FFmpeg dostaje wyłącznie pliki, które ją przeszły.

## Weryfikacja / warunki ponownej oceny

LIB-07 (poprawność metadanych względem tabeli oczekiwań), LIB-03/06 (uszkodzone pliki, `probe_errors = 0`), testy wrogich wejść. Ponowna ocena po pierwszym znalezionym zawieszeniu/panice na wejściu z rzeczywistej biblioteki (wtedy: wydzielenie sondy do procesu pomocniczego).
