# Task 043 — Product Requirements and Timestamp Transport (raport fazy)

Data: 2026-12-16. Język: dokumentacja po polsku. Statusy: PASS / FAIL / BLOCKED / NOT RUN / N/A. Zlecenie: polecenie koordynatora (sekcja 7), budżet `work` 8 000 s, `final` 5 500 s (księga `perf-results/task043/budget`, identyfikator `task043`, rozliczanie narzędziem D-303). **Zakres: dokumentacja wymagań, badanie na danych syntetycznych poza kodem produktu, ADR z rekomendacją. Brak zmian w kodzie produktu.** Wynik: [ADR 0072](../adr/0072-instant-replay-architecture.md) (PROPONOWANY), decyzje D-304 i D-305, rejestr L-306…L-309.

## 1. Co dostarczono
* **Wymagania (D-304):** [REQUIREMENTS.md](../REQUIREMENTS.md) — hierarchia A Capture / B Manual Recording / C Instant Replay (główny scenariusz), REQ-REP-07…16 oraz sekcja Y (REQ-PRV-01…04, Task 044); [ROADMAP.md](../ROADMAP.md) pozycje 5f i 5g. Treść z `perf-results/task042/01-WYMAGANIA-WLASCICIELA-INSTANT-REPLAY.md`; domyślne wartości ustawień Instant Replay zatwierdza właściciel, nie agent.
* **Weryfikacja wniosków Task 042 wobec kodu po Task 041** — tabela w ADR 0072 (odczyt `encode.rs`: wnioski o rawvideo, `-framerate`, GOP=fragment i remuksie aktualne; opis rozruchu zmieniony przez ADR 0071; P1 sprzed Task 041: **NOT RUN, RE-VERIFY**).
* **Badanie transportu znaczników** wg planu zamrożonego przed pierwszym uruchomieniem (`perf-results/task043/PLAN.md`, SHA-256 `cb15617f…`): sześć kandydatów/eksperymentów, kryteria K1–K7, limit 120 wywołań FFmpeg (**użyto 93**), prototypy w `perf-results/task043/proto/`.
* **ADR 0072** z rekomendacją: Instant Replay v1 na obecnym CFR + Slots w segmentowanym buforze, oddzielony od transportu znaczników.

## 2. Wyniki (skrót; pełna tabela z kryteriami w ADR 0072)
| Eksperyment | Status |
|---|---|
| E-T1 własny muxer NUT (C3) | **BLOCKED** po 4 poprawkach; własny muxer FFmpeg czysty dla tych samych klatek |
| E-T2 znaczniki z zegara ściennego (C2) | K2 **PASS** (`framerate 90000`: p95 0,32/3,75 ms) i **FAIL** (`framerate 60`: 8,5/9,7 ms); rozmiar CBR niestabilny przy 90000 |
| E-T3 remisy i cofnięcia w C3 | **NOT RUN** (zależy od C3) |
| E-T4 cięcie kopiowaniem strumienia | wideo **PASS 11/11**; audio **FAIL 1/11** (22,98 ms > 21,4 ms); ukryty pre-roll 59 obrazów w 2 sprawdzonych plikach |
| E-T5 ponowne kodowanie fragmentów granicznych | tożsamość obrazów **2/2** (informacyjnie; nie funkcja produktu, D-120/D-125) |
| E-T6 dryf A/V 120 s | **PASS** 0,17 ms (jeden zegar narzędzia — ograniczenie) |
| E-T7 odzyskiwanie po awarii | obcięcia: dekodowane ≥ pełne fragmenty; zabicie kodera: utrata 73 klatek (1,22 s) — K7 **FAIL** |
| E-T8 eksport CFR z VFR | 3,38 s / 60 s (640×360); 1080p60 **NOT RUN** |
| C4 libavformat/libavcodec w procesie | **NOT RUN** (tylko analiza: `unsafe`/FFI, ADR, D-011) |
| Odtwarzacze i edytory, 1080p60, B-klatki, rzeczywiste przechwytywanie, wielogodzinny dryf | **NOT RUN** |

## 3. Uczciwy rejestr odstępstw i unieważnionych przebiegów (nic nie usunięto)
* **Zawieszony przebieg E-T1 (wywołanie 8):** potok stderr zapchał kodowanie, zatrzymałem go po 300 s; wywołanie dopisano ręcznie do licznika. Poprawka: stderr do pliku.
* **Pomocnik `probe_frames()`:** gdy `pts_time` było `N/A`, podstawiał pole `key_frame` (0/1) — fałszywe remisy i cofnięcia. Analiza E-T2 w trzech pierwszych przebiegach **unieważniona** (pliki `et2-*-v1/v2/v3-*INVALID*.json` zachowane); analiza powtórzona z pakietów (`et2b.py`, `et2c.py`).
* **E-T2 — 4 konfiguracje zamiast jednej:** dwie pierwsze (`framerate 60`, `+enc_time_base`) analizowano błędnym kodem; z pakietów zbadano `framerate 90000` i `framerate 60 + enc_time_base`. Wariant D (`-r 60` z `passthrough`) odrzucony przez FFmpeg bez wyniku. To przekracza założone „jedna poprawka i jeden ponowny przebieg”; powód: dwie moje pomyłki diagnostyczne, **kryterium K2 nie zmieniono**, wszystkie wyniki zapisane.
* **E-T5 v1 unieważniony:** `-ss` fragmentu środkowego o 0,5 ms przed klatką kluczową wybrał poprzednią klatkę kluczową (+60 obrazów); poprawiony cel `-ss`, jeden ponowny przebieg; porównanie wzorca czasów na szwach nie nadaje się do tożsamości, więc dodano `et5b.py` (kod numeru obrazu).
* **Zamiennik źródła VFR:** C3 BLOCKED, więc plik 60/120 s w formacie produktu powstał przez demuxer `concat` (obrazy PNG z jawnymi czasami), a nie przez potok; E-T4–E-T8 mierzą cięcie, dryf i odzyskiwanie pliku, **nie transport**.
* **Kryteria niezmienione po wynikach.** Strategia pomiaru bez zmian względem planu; liczba wywołań w limicie.

## 4. Ograniczenia i otwarte punkty
[L-306](../KNOWN_ISSUES.md) (transport), [L-307](../KNOWN_ISSUES.md) (K4 audio, K7), [L-308](../KNOWN_ISSUES.md) (ukryty pre-roll, odtwarzacze), [L-309](../KNOWN_ISSUES.md) (rozmiar CBR, NOT RUN). Decyzje wymagające właściciela lub koordynatora: ponowne kodowanie głowy klipu (konflikt z D-120/D-125), obsługiwane odtwarzacze i edytory dla klipu, domyślne wartości ustawień Instant Replay (REQ-REP-16).

## 5. Retrospektywa (≤ 10 linii)
* Dobrze: plan i kryteria zamrożone przed badaniem; limit wywołań egzekwowany przez opakowanie; negatywne wyniki zapisane bez poprawiania kryteriów.
* Źle: trzy własne błędy narzędziowe (potok stderr, zastępcza wartość w `probe_frames`, cel `-ss`) kosztowały ≈ 20 wywołań; błędna analiza dała pozornie zgodne p95 w trzech przebiegach, wykryte dopiero po sprawdzeniu surowych pakietów.
* Następnym razem: każdy nowy pomocnik pomiarowy sprawdzić najpierw na surowych wartościach jednego pliku, a dopiero potem uruchamiać serię; analizować pakiety, nie ramki, gdy chodzi o znaczniki.
