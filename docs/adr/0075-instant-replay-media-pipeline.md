# ADR 0075 — Potok medialny Instant Replay: ciągły multiplekser fMP4 i zapis klipu przez sklejenie fragmentów (D-309)

Status: **PROPONOWANY** (agent, Task 047, 2026-12-20; do oceny koordynatora). Uzupełnia [ADR 0074](0074-instant-replay-buffer-storage.md) (model i nośnik) o format zapisu segmentów. Dotyczy REQ-REP-10…15. Dowody: [raport Task 047](../phases/MEDIA_PIPELINE_TASK047.md), [poc/instant-replay-media](../../poc/instant-replay-media/README.md).

> Decyzja koordynatora (polecenie „Tasks 049–051”, 2026-12-20): ciągły fMP4 na wspólnej osi z osobnym `init` na sesję **przyjęty**; **A1 (pkt 5) ODRZUCONY jako domyślny zapis dokładny** (pominięcie ostatniego ułamka sekundy może uciąć samą akcję; zaokrąglenie do GOP ≠ niepełna historia) — pozostaje wyłącznie kontrolą diagnostyczną; A3 z ukrytą treścią poza zakresem odrzucony. Wykonanie: [ADR 0077](0077-instant-replay-segment-writer.md), Task 050.

## Kontekst
Model bufora (Task 046) nie zna formatu segmentów. Pierwsza hipoteza (ADR 0072): niezależne pliki MP4 po ≈ 1 s, zapis klipu = sklejenie plików demuxerem `concat` z kopiowaniem strumienia. Pomiar na syntetycznych źródłach (obraz z identyfikatorem klatki, trzy ścieżki audio z markerami) tę hipotezę **obalił**: audio każdego pliku jest dłuższe niż obraz (1,013–1,016 s przy obrazie 1,000 s), `concat` wydłuża oś o czas dłuższego strumienia, więc dźwięk dryfuje względem obrazu o ok. 8,7 ms/s (klip 5 min: ±1,9 s), a na szwach powstają skoki znaczników czasu obrazu ok. 18 ms.

## Decyzja (proponowana)
1. **Jeden ciągły multiplekser fMP4** na całą sesję Instant Replay: `init.mp4` (jeden zestaw ścieżek: obraz + dowolna liczba ścieżek audio, każda z własnym identyfikatorem źródła) i fragmenty ≈ 1 s (`moof`+`mdat`), cięte na tym samym znaczniku czasu dla obrazu i wszystkich ścieżek audio. Kodowanie: H.264 (NVENC, jeśli dostępny i zweryfikowany), CBR, bez B-klatek, wymuszone IDR na granicy fragmentu (`independent_segments`), AAC 48 kHz.
2. **Segment modelu = fragment**: model `replay-buffer` bez zmian; jednostką przypięcia, rotacji i zapisu jest zamknięty fragment; `init.mp4` jest częścią sesji (nie podlega rotacji i nie jest „segmentem” modelu, ale jest wymagany do każdego zapisu — brak lub uszkodzenie `init.mp4` ⇒ sesja nie jest zapisywalna).
3. **Save Clip = sklejenie bajtów** `init.mp4` + zamknięte fragmenty zakresu (bez remuksowania i bez wywołania FFmpeg); kodowanie nie jest restartowane ani wstrzymywane. Pomiar: 15 s / 37,9 MB w 26–39 ms, klip z zapisu podczas kodowania — 900 klatek, identyfikatory ciągłe, A/V 0.
4. **Oś czasu klipu**: fragmenty zachowują bezwzględne znaczniki czasu; **przy eksporcie do biblioteki klip jest remuksowany (kopia strumieni) do osi zerowej** (pomiar: 900 klatek, offset A/V −1 ms). Klip przed remuksem nie jest publikowany w bibliotece.
5. **Domyślna granica klipu = granica fragmentu (A1)**: początek zaokrąglany do następnej granicy fragmentu, koniec do ostatniej zamkniętej przed T; klip jest o ≤ 1 s krótszy na każdym końcu i **jawnie raportuje** skrócenie (`head_shortfall`/`tail_shortfall`). Wariant **C (przekodowanie ≤ 1 s na każdym końcu, środek kopiowany)** daje dokładność co do klatki w pomiarze (900/900, id dokładne), ale z błędem A/V do 20 ms na szwach i ≈ 61 ms dodatkowego audio na końcu; **nie jest w domyślnej ścieżce** i pozostaje przypadkiem Instant Replay (D-120/D-125 dla zwykłego edytora i eksportu nie są zmieniane). Włączenie wymaga decyzji właściciela po teście w edytorach.
6. **Niezależne pliki + `concat` są wykluczone** jako sposób zapisu klipu (dryf A/V, skoki PTS). Pliki niezależne wolno stosować wyłącznie wtedy, gdy każdy ma audio przycięte dokładnie do granicy obrazu **i** sklejenie jest sprawdzone testem dryfu 5 min — dowód wymagany przed zmianą decyzji.
7. **Zapis dla polecenia w niezakończonym fragmencie**: albo czekanie do zamknięcia fragmentu (≤ 1 s, bilet `NotYet` w modelu), albo wymuszone zamknięcie fragmentu (wymaga multipleksera z taką możliwością). Do rozstrzygnięcia w implementacji; **nie zmierzone** (NOT RUN).
8. **Realizacja**: własny multiplekser w Rust (preferowane, bez procesu zewnętrznego) albo proces FFmpeg LGPL (`h264_nvenc`+`aac`, `-f hls -hls_segment_type fmp4`) pod nadzorem — oba wymagają osobnego ADR z zabezpieczeniami (proces zewnętrzny/FFI, [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md)). **Nie wybrano** — Task 047 dostarcza pomiary, nie kod produktu.

## Konsekwencje
- Test akceptacyjny potoku musi zawierać: dokładność liczby klatek i identyfikatorów klipu 15 s / 30 s / 60 s / 5 min, offset A/V na każdym impulsie (nie tylko na początku i końcu), skok PTS na szwach, licznik „pliki = fragmenty”.
- Ciągłość zapisu fragmentów: odstęp zamknięcia 0,96–1,01 s w pomiarze 60 s; do wprowadzenia jako metryka 8 h.
- Koszt zasobów (zmierzony, 2 powtórzenia, własne źródło): CPU procesu kodera ≈ 12–13 % jednego rdzenia (B/C/D bez wykazanej różnicy w szumie), VideoEncode ≈ 39 %, VRAM 146 MB, pamięć prywatna ≈ 208 MB, zapis na dysk ≈ 2,5–2,7 MB/s.
- Zgodność: VLC otwiera i odtwarza (bez oceny synchronizacji); WMP, mpv, Resolve, Premiere i własny edytor — **NOT RUN**.

## Rozważone i odrzucone
- **Niezależne pliki + `concat`**: dryf A/V, patrz Kontekst.
- **Przekodowanie całego klipu (D)**: poprawne (900/900, A/V 0), ale koszt czasu rośnie z długością klipu i wprost łamie ograniczenia D-120/D-125 dla klipów dłuższych; zachowane jako odniesienie.
- **Kopia z listą edycji (A3)**: dokładny początek widoczny, ale **30 dodatkowych obrazów fizycznie w pliku** (ukryte tylko listą edycji) — niebezpieczne dla edytorów ignorujących listę; nie w domyślnej ścieżce.
- **`-ss` na wejściu `concat` + kopia (A2)**: nie daje ani dokładnego początku, ani końca.

**Notatka statusu (Task 050, D-312):** dokładny zapis klipu zaimplementowany jako strategia `Exact` (kopia całych fragmentów, ≤ 2 granice kodowane od nowego IDR, audio kodowane raz z pre-rollem, składanie na osi zerowej); A1 (całe fragmenty) pozostaje wyłącznie diagnostyką (60 obrazów brakuje, audio −128 próbek). Test 345 s PASS na generatorze syntetycznym; czas do gotowości i koszt: L-332. Blokada wydania bez zmian.
