# ADR 0024 — Dokładny wymierny model czasu i indeks pakietów (D-067; rozstrzyga L-71)

Status: **REKOMENDOWANY — realizacja Task 013 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy crate `edit-core` (`time`, `index`).

## Kontekst

Dotychczas czas w odtwarzaczu to liczba całkowita w jednostkach 100 ns (`i64`). Każda taka wartość jest już **obcięciem** czasu strumienia (np. `1/15360 s`, `1/90000 s`, `1/48000 s`): granica wycięcia policzona z takich wartości może wskazać sąsiednią klatkę (L-71). Edytor zapisujący plik musi wiedzieć, **która klatka** jest pierwsza, a nie „mniej więcej gdzie”.

## Decyzja

1. `Time` to ułamek `i128/i128` w postaci znormalizowanej (porównania i działania dokładne, `checked_*`; przepełnienie jest błędem, nie zawinięciem). `TimeBase` to `num/den` strumienia; próbki audio mają `1/sample_rate`.
2. **Autorytatywną granicą jest liczba tików w time base strumienia.** Konwersja do 100 ns istnieje wyłącznie na brzegu (UI, odtwarzacz) i ma jawne zaokrąglenie `Floor/Ceil/Nearest`. Wartości, które same są obcięte (czasy MF w 100 ns), zamienia się z `Nearest` — nigdy `Floor`. Test: konwersja tam i z powrotem jest bezstratna dla każdej time base, dla której `1 tik >= 1 hns` (`hns_round_trip_is_lossless`).
3. `VideoIndex` zna pakiety w **kolejności dekodowania** i wyprowadza kolejność prezentacji. Trzy różne pytania mają trzy różne funkcje (nigdy jedna „pozycja klatki”): *klatka obowiązująca w chwili t* (`frame_in_effect`), *pierwsza klatka o PTS >= t* (`first_at_or_after`), *od którego pakietu zacząć dekodowanie* (`decode_start_for`). Brak PTS albo dwa pakiety o tym samym PTS = błąd indeksu (plik jest odrzucany, nie „naprawiany”).
4. **Punkt podziału** (`is_split_point`) to miejsce, w którym żaden pakiet po nim nie jest prezentowany przed żadnym pakietem przed nim. **Czysty start** to klatka kluczowa w punkcie podziału **bez obrazów wiodących** (`pts(i) <= suffix_min[i+1]`). Klatka kluczowa „open GOP” nie jest czystym startem.
5. Przesunięcie startu ścieżki audio względem obrazu jest stanem jawnym: `StartOffset::Known(Time)` albo `Unknown(powód)`. **Nigdy domyślne 0**; zapis zachowujący ścieżkę o nieznanym położeniu jest odrzucany (bloker).

## Odrzucone

* `f64` sekund — niedokładne i niepowtarzalne; * `i64` w 100 ns jako model — to właśnie źródło L-71; * `rational` z zewnętrznego pakietu — niepotrzebna zależność dla ~300 linii.

## Konsekwencje

* Brak nowej zależności; `edit-core` ma `#![forbid(unsafe_code)]` i 73 testy (TIME-01…03 w ich jednostkowej postaci, patrz raport fazy).
* `AudioProbe.start` w `player-ffmpeg` jest `Option<i64>` (hns): `None` = nie wiadomo, nie „0”. Ścieżka Media Foundation nadal nie raportuje przesunięć; edytor dostarcza je ze skanu kontenera (L-76).
