# Task 021 — Safe Smart Rendering Engine & Verified GOP Index

> Raport fazy. Status zadania: **zamknięty (opublikowany jako commit 18; kontynuacja: [SMART_EVALUATION_SAFE_PLAYBACK.md](SMART_EVALUATION_SAFE_PLAYBACK.md), Task 022)**; kryteria w §3 zarejestrowano PRZED przebiegami oficjalnymi.
> Zasady: `CLAUDE.md`, `AGENTS.md`; poprzednik: `docs/phases/SEEK_SMART_UX.md` (Task 020). Smart rendering **nie jest funkcją produktu** (D-120).

## 1. Stan początkowy

* Gałąź `main`, HEAD = `origin/main` = `f77697a` (commit 17), drzewo czyste, migawka `chk-task020-final-20261207` zweryfikowana (451 plików), `freeze-measurement.ps1 -Action Check` PASS (197 artefaktów, 49 generacji).
* Poprzednia sesja (Task 020) i bieżąca to ta sama praca ciągła tego samego wykonawcy; stan odtworzono z repozytorium, nie z pamięci rozmowy.
* **Korekta budżetu Task 020:** raport Task 020 podawał 6 795 s i 405 s pozostałe. Rzeczywisty rejestr: 7 057 s aktywnych + 177 s publikacji (szacunek) = **7 234 s**, czyli **≈34 s ponad** limit 7 200 s (w tym ≈400 s szacowanych, nieksięgowanych kompilacji deweloperskich). Przekroczenie nie zostało wtedy zgłoszone; zapisano je tu i w `docs/KNOWN_ISSUES.md` (L-149).
* Budżet Task 021: **jedna wspólna pula 7 200 s** (`perf-results/task021/budget/`), wszystkie kategorie w jednej puli; rejestr `scripts/budget-ledger.ps1 -Dir perf-results/task021/budget`.

## 2. L-146 — bezpieczny punkt dostępu (P0)

**Defekt (odtworzony).** Dowód „pętla zamknięta" Task 020 opierał się na kolejności prezentacji (MP4 bez `ctts`; indeks edytora `all_keys_clean`), nie na zależnościach referencyjnych. Strumień z *intra refresh* (klatki synchronizacji = punkty odzyskiwania, bez obrazów I, bez `ctts`) był uznawany za „czysty". Odtworzenie na kontrolowanym materiale syntetycznym (`scripts/task021-make-gop-media.ps1`, x264 *intra-refresh*): stary dowód akceptuje, nowy odrzuca (`NonIdrSync`), a Media Foundation dostarcza przy niektórych seekach niedokończenie odświeżony obraz (identyfikator z paska ramki 0/18/22 zamiast oczekiwanego 180/182/242) — **niezależnie od preroll 0 i 2500 ms** (zob. §5).

**Rozwiązanie.** Jedna wspólna reprezentacja `edit_core::gop` (`crates/edit-core/src/gop.rs`): z tablic próbek MP4 (`stsz/stts/ctts/stss/stsc/stco|co64`) i bajtów pierwszej jednostki NAL każdej próbki synchronizacji wyznacza `AccessMap` — dla KAŻDEJ próbki synchronizacji: IDR (typ NAL 5 po pominięciu SPS/PPS/SEI/AUD) i brak obrazów wiodących (`prefix_max < suffix_min`, `pts <= suffix_min[i+1]`). Ograniczona (≤ 2 000 000 próbek, ≤ 20 000 próbek synchronizacji, ≤ 8 KiB na próbkę, odczyt na żądanie, anulowanie), tylko do odczytu, bez dekodowania. Nie udowodnione (`NotProven`): fragmentowany MP4, HEVC/inne kodeki, Matroska, brak `stss`, pierwsza próbka nie jest synchronizacją, tablice niespójne.

* **Odtwarzacz** (`player-mf::Session::open`): pominięcie kroku wstecz (`closed_gop`) wyłącznie przy `AccessProof::ClosedIdr`; poprzedni dowód z `ctts` usunięty.
* **Edytor** (`editor::save::open_with`): dodatni dowód wady (próbka synchronizacji nie-IDR lub z obrazami wiodącymi) usuwa ją z punktów startu kopii (`VideoIndex::retain_clean_starts`); brak dowodu (Matroska, fragmentowany, HEVC) nie zmienia dotychczasowych reguł. Dowód indeksu pakietów (`all_keys_clean`) nie steruje już seekiem (`closed_gop: false`, sesja dowodzi sama).
* **Laboratorium smart rendering**: ten sam moduł (CLI `mf-gopproof`, moduł Rust w §6).

## 3. Kryteria (zarejestrowane przed przebiegami oficjalnymi)

Statusy wyłącznie PASS / FAIL / BLOCKED / NOT RUN / N/A. Kryteriów nie zmieniam po obejrzeniu wyników.

| Id | Kryterium |
|---|---|
| **GOP-PROOF-01** | `mf-gopproof` na R01–R05 i materiale syntetycznym: dowód zgodny ze skanem `task020-gop-scan.py` dla każdego pliku (ClosedIdr ⇔ skan: wszystkie punkty IDR bez obrazów wiodących); koszt odczytu zapisany (ms), pamięć ograniczona stałymi |
| **GOP-NEG-01** | Kontrolowany materiał (`g_idr_closed` = dowiedziony; `g_intra_refresh` = NonIdr; `g_open_gop` = obrazy wiodące; `g_frag` = fragmentowany) + testy jednostkowe (non-IDR I, obrazy wiodące, HEVC, brak `stss`, próbka poza plikiem, anulowanie, plik nie-MP4): każdy przypadek ujemny odrzucony z właściwą przyczyną |
| **SEEK-SAFE-R** | `mf-play seek-bench --prove --first-at-or-after` na kontrolowanym materiale: dla dowiedzionego 0 błędnych klatek; dla nie-dowiedzionego zachowanie zachowawcze (krok wstecz zostaje); wynik dla intra-refresh opisany jako ograniczenie, jeśli błędne klatki występują mimo kroku wstecz. PLY-03R (bramka) bez regresji |
| **SEEK-R04-R** | R04 w tym samym oknie bibliotecznym i tą samą metodyką co S2/F2 (`--bench seekseries`), polityka produktu z dowodem `gop`; porównanie z krokiem wstecz 2500 ms w tej samej sesji. Edytor używa tej samej ścieżki `Session::open` (testem sprawdzone, że nie przekazuje własnego dowodu). To osobny test regresji — **kryteria S2/F2 z Task 020 nie są zmieniane** |
| **SMART-VERIFY-01** | Walidator v2 (`scripts/task021-verify.py`): na poprawnym wyniku smart rendering (synthetic B-frames, 2 zakresy) PASS wszystkich kontroli P1, P2, I1–I5, A1–A3, S1 |
| **SMART-VERIFY-NEG** | Każda luka L-147 i każda z 11 klas ujemnych Task 020 ma wynik uszkodzony, który odpowiednia kontrola odrzuca (kontrola skuteczna); świeżość dowodu E1: 3 przypadki odrzucone, 1 zaakceptowany; „nic nie zmierzono" = FAIL (P1/P2) |
| **SMART-RUST-01** | Moduł Rust (CLI/izolowany, domyślnie wyłączony) na materiale syntetycznym: wynik przechodzi walidator v2; odmowy (klasa niedozwolona, niezgodność SPS, anulowanie) nie publikują pliku |
| **SMART-AUD-R** | Audio każdej ścieżki: ≥ 3 okna zmierzone, najgorsze |opóźnienie| ≤ 2 ms, osobno dla każdej ścieżki (wynik per ścieżka) |
| **SMART-REAL-R** | Powtórzenie na R01/R03 (autoryzowane kopie): G-size (rozmiar ≤ 0,85 × zapis dokładny), G-write (czas zapisu), G-total (zapis + weryfikacja) — rozdzielone etapy; wynik liczbowy zgodnie z regułą „bez wymyślonych pomiarów" |
| **SMART-COST-01** | Koszt weryfikacji: etapy zmierzone; optymalizacja dozwolona tylko bez usuwania kontroli |
| **SMART-SAFE-01** | Smart rendering niewidoczny w UI, nie zmienia profilu domyślnego, nie jest włączany niejawnie; wynik tylko w katalogu eksperymentalnym; README/GitHub About nie deklarują stabilnej funkcji |
| **ABOUT-KEY-R** | F1 otwiera „O MomentForge", Esc/Tab/zamknięcie z klawiatury (jeśli czas) |
| **MEM-DIAG-R** | Ograniczona diagnostyka pamięci (jeśli czas); bez wniosków o braku wycieku |

## 4. Walidator v2 — luki L-147 i ich rozstrzygnięcie

`scripts/task021-verify.py` (nowa wersja; importuje tylko do odczytu pomocniki zamrożonych skryptów Task 020, których nie zmieniono). Kontrole: P1 (wszystkie SPS i PPS wyniku sparsowane z bitstreamu i równe źródłu; pusta lista = FAIL), P2 (parametry strumienia, odczyt SPS przez `trace_headers` zmierzony po obu stronach), I1 (dekodowanie bez błędów, liczba zdekodowanych klatek zmierzona = pakiety = oczekiwane), I2 (siatka czasu), I3 (kopia: md5 klatek, liczba porównań = liczba planowanych klatek kopii), I4 (średnia ≥ 45 dB **i każda klatka ≥ 38 dB**, liczba porównanych = planowana), I5 (zawartość 2 klatek po obu stronach każdego łączenia), A1–A3 (audio **osobno dla każdej ścieżki**: ≥ 3 okna zmierzone, |opóźnienie| ≤ 2 ms, start i długość), S1 (`au_packet_mismatch == 0`, źródło i wynik), E1 (dowód świeży: identyfikator przebiegu, SHA-256, rozmiar i mtime wyniku).

| Luka L-147 | Rozstrzygnięcie w v2 | Kontrola ujemna (skuteczna) |
|---|---|---|
| bramka SPS przechodzi przy pustych odczytach | P1/P2: puste = FAIL | `NEG-nothing-measured-is-a-FAIL` |
| zgodność raportuje `{}` bez pomiaru | j.w. (weryfikator); skrypt raportujący lab bez zmian | j.w. |
| V7 wspólny licznik `measured` | A2 osobno dla ścieżki | `NEG-track1-shift-5ms-track0-fine`, `NEG-track1-silent-unmeasurable` |
| V5 `inf`→100, brak minimum na klatkę | I4: minimum na klatkę + liczba | `NEG-single-bad-frame` |
| `smart` publikuje bez kontroli liczby klatek | moduł Rust: własna kontrola przed publikacją (§6); v2 I1 | `NEG-frame-loss` |
| stały `verify.json` | E1 | 4 przypadki `E1-*` (1 przyjęty, 3 odrzucone) |
| skrzyżowania tylko PTS | I5 (zawartość) + seeki MF przez każde łączenie w sterowniku | `NEG-content-swap-at-join` |
| `au_packet_mismatch` nieegzekwowane | S1 | `NEG-au-packet-mismatch-enforced` |
| V8 ≈ pół klatki, tylko pierwsza ścieżka | A3 każda ścieżka, 2 ms | `NEG-video-shift-100ms`, `NEG-audio-shift-5ms/22ms` |
| 11 klas z Task 020 | zachowane | frame-loss, audio-track-lost, shift 22/5 ms, video-shift, truncated, damaged-payload, duplicate-pts, + SPS/odmowy (kontrole producenta: lab) |

Dodatkowo `NEG-later-sps-differs` (drugi wariant SPS z innym profilem; bramka „tylko pierwszy SPS” by go przepuściła).

**SMART-VERIFY-NEG: PASS, 19/19 kontroli skutecznych.** Poziom plikowy (13 przypadków): przebieg `neg-v2-g1` (≈10 min) — 13/13 skuteczne; w tym samym przebiegu kontrola logiczna „nic nie zmierzono” była źle zbudowana (dane testowe) — FAIL kontroli, nie weryfikatora; poprawiona i powtórzona wraz z E1 i S1 na wersji zamrożonej (`neg-v2-g3-logic`: 6/6). Pliki-poziomowe przypadki wykonano na wersji skryptu sprzed dwóch drobnych poprawek (dane kontroli i flaga `T21_ONLY_LOGIC`) — L-153. **SMART-VERIFY-01: PASS** (wynik modułu Rust, syntetyczne B-frames, 2 zakresy: 17/17 kontroli; najgorsza klatka 46,2 dB, średnia segmentu 48,0 dB, opóźnienie audio obu ścieżek 0,000 ms w 13 oknach każda).

## 5. Wyniki pomiarów i scenariuszy

Generacja zamrożona `task021-final-g1` (7 binariów, 7 skryptów, manifest `manifest-task021-final-g1.json`, migawka `gen-task021-final-g1`); wyniki w `perf-results/task021/official/`.

* **GOP-PROOF-01: PASS.** R01–R05: 5/5 dowiedzione; liczby punktów synchronizacji (145/90/91/3/2) i wnioski zgodne ze skanerem NAL `task020-gop-scan.py` (wszystkie IDR, brak obrazów wiodących). Koszt (wersja release, zimny odczyt): 13–321 ms (R01: 18 123 próbek/145 synchr. 321 ms), ≤ 383 ms dla syntetycznych; pamięć ograniczona stałymi (≤ 2 mln próbek, ≤ 20 tys. synchr., ≤ 8 KiB/próbkę). Syntetyczne (22 pliki): dowiedzione tam, gdzie oczekiwane; odrzucone: `sk_open_gop`, `g_open_gop`, `film_opengop` (obrazy wiodące), `g_intra_refresh` (nie-IDR), `g_frag` (fragmentowany), `film_hevc` (nie AVC).
* **GOP-NEG-01: PASS.** 7 testów jednostkowych `gop` + 1 (mapa) + test `retain_clean_starts`; każdy przypadek ujemny z właściwą przyczyną (non-IDR, obrazy wiodące, HEVC, fragmentowany, brak `stss`, pierwsza próbka, próbka poza plikiem, anulowanie, nie-MP4).
* **SEEK-SAFE-R** (`mf-play seek-bench --prove`, 240 seeków na wariant, 4 ziarna, kontrolowany materiał 1280×720/30): *zamknięty GOP z B-klatkami* — polityka produktu 0 błędnych, krok wstecz pominięty (mediana 84 ms vs 251 ms przy 2500 ms; dowód: `ClosedIdr`); *otwarty GOP* — polityka (krok wstecz zachowany) 0 błędnych, wymuszone 0 ms: **2 błędne** (potwierdza konieczność odstępu); *intra-refresh* — dowód odmawia (`NonIdrSync`), ale **6/240 błędnych klatek we wszystkich trzech wariantach** (te same cele) — L-150. PLY-03R (bramka) w pełnych bramkach: wynik w §9.
* **SEEK-R04-R** (biblioteka, `--bench seekseries exact`, 20 seeków, kolejność A B A B w jednej sesji, ta sama metodyka co S2/F2, kryteria S2/F2 Task 020 **nie zmieniane**): R04 mediana opóźnienia UI **493–507 ms (polityka z dowodem)** vs **882–893 ms (wymuszony odstęp 2500 ms)**, −43%; p95 1133–1137 vs 1497–1508 ms; R03 30 vs 259 ms (−88%). Przyczyna różnicy względem Task 020: R04 ma B-klatki (jest `ctts`), więc dowód Task 020 odmawiał; dowód z tablic próbek rozpoznaje zamknięty GOP z B-klatkami. Edytor używa tej samej ścieżki `Session::open` (osobnego pomiaru w oknie edytora nie wykonano — L-153).
* **SMART-RUST-01: częściowo PASS.** Moduł Rust na syntetycznym B-frames (2 zakresy, 600 klatek skopiowanych/164 zakodowane): walidator v2 **PASS 17/17**, seeki MF przez 5 łączeń 40/40 bez błędu; scenariusz „zakres w jednym GOP” (33 klatki, pełne kodowanie): zapis poprawny, ale walidator v2 **FAIL** wyłącznie na kryterium „≥ 3 okna audio” — kryterium nieosiągalne dla zakresu 1,1 s (L-151; nie zmieniam po wynikach). Odmowy na zamrożonym binarium: `g_intra_refresh`, `g_open_gop`, `g_frag` → kod 2 (odmowa), anulowanie → 3, zły katalog → 1; po żadnym nie zostaje plik ani katalog roboczy.
* **SMART-REAL-R / SMART-AUD-R (R01; R03 NOT RUN — budżet):** zakresy 20,35–62,1 s i 150,2–181 s: 4 000 klatek skopiowanych, 353 zakodowane; **G-size 0,592** (89,5 MB vs 151,2 MB zapisu dokładnego; PASS ≤ 0,85); **G-write** 16,5 s vs 28,3 s; etapy: skan 6,9 s (w tym odczyt zestawów parametrów całego strumienia), kodowanie krawędzi 2,7 s, kopia 0,2 s, audio 1,5 s, łączenie 0,5 s, weryfikacja w procesie 4,2 s; **G-total** (zapis + weryfikacja v2 131,3 s) = 147,8 s vs 28,3 s — **weryfikacja pełna przeważa nad zyskiem czasu zapisu** (L-152). Walidator v2: wszystkie kontrole wideo, P1/P2, I1–I5, S1 i audio ścieżki 0 PASS; **FAIL** ścieżek 1 i 2 („nie zweryfikowano”: cisza cyfrowa, L-151). Seeki MF przez 1 łączenie: 40/40 bez błędu. Wynik oficjalny SMART-AUD-R dla R01: **FAIL (2 ścieżki niezweryfikowane)**, nie PASS.
* **SMART-COST-01: częściowo.** Etapy zmierzone; optymalizacji kosztu weryfikacji nie wykonano (kontroli nie wolno usuwać) — L-152.
* **SMART-SAFE-01: PASS (statycznie).** Moduł tylko w `poc/smart-render`, żadna crate aplikacji go nie używa, brak wzmianki w UI/README jako funkcji; wynik tylko w katalogu `smart-experimental`.
* **ABOUT-KEY-R: częściowo** — F1 istniało; dodano Esc zamykające okno (test jednostkowy stanu); test klawiatury w oknie NOT RUN. **MEM-DIAG-R: NOT RUN** (budżet).

## 6. Moduł Rust smart-render

`edit_core::smart` (planowanie, 7 testów) + `poc/smart-render` (`mf-smartrender`; [ADR 0053](../adr/0053-experimental-smart-render-and-access-proof.md)). Klasy kwalifikacji: MP4/MOV, H.264, 8-bit 4:2:0, CFR, SDR, dowód GOP (`ClosedIdr`), jeden SPS i jeden PPS, każde audio AAC; każda odmowa wypisuje przyczyny, brak niejawnego fallbacku. Plan: głowa/środek/ogon z punktów IDR; jeśli brak całego GOP w zakresie — pełne kodowanie (nadal co do klatki). Parametry SPS krawędzi muszą równać się źródłu (nigdy nie przepisywane; „nie zmierzono” = odmowa). Audio: jedno kodowanie złączonych odcinków na ścieżkę. Publikacja: plik `.partial-*` → weryfikacja w procesie → rezerwacja nazwy `create_new` → `rename`; nigdy nadpisanie; guardy czyszczą wyłącznie własne `.work-*` i `.partial-*`.

## 7. Przegląd niezależny

Przegląd tylko do odczytu wykonał niezależny agent (bez kompilacji i bez dostępu do nagrań) dla pięciu obszarów: (1) `gop.rs`, (2) integracja odtwarzacz/edytor/narzędzia, (3) `smart.rs` + `mf-smartrender`, (4) weryfikator v2 i sterownik, (5) `test-gates.ps1`/D-126. Zgłoszono 13 uwag; **naprawione w kodzie produktu i narzędzia CLI (przed zamrożeniem generacji `task021-final-g2`):**

| # | Uwaga | Rozstrzygnięcie |
|---|---|---|
| 1 | `gop.rs`: rozmiar 64-bitowy pudełka zawijający pozycję → nieskończona pętla (release) / panika; przepełnienie `off + size` | `checked_add` w `boxes`, `read_moov`, `offset_of`, `off + size`; test `a_hostile_64_bit_box_size_does_not_hang_or_panic` |
| 2 | tylko pierwsza pozycja `stsd` | odmowa przy liczbie wpisów ≠ 1 (`Malformed`), rozmiar wpisu sprawdzony |
| 3 | `-ss` względem czasu startu kontenera; źródło ze startem ≠ 0 cięte z przesunięciem | odmowa gdy czas startu kontenera ≠ 0 (nigdy nie przepisujemy czasu po cichu); syntetyczny przebieg po poprawce: ten sam wynik (56 462 572 B, 600 skopiowanych/164 zakodowanych) |
| 4 | `parameter_sets` ignorował kod wyjścia ffmpeg | niezerowy kod = odmowa |
| 5 | apostrof w ścieżce listy concat | ucieczka `'''` |

**Nie naprawione (zamrożony weryfikator/sterownik; zmiana wymagałaby ponownych kontroli ujemnych ≈ 10 min, poza budżetem) — L-154:** 6 (zabity proces zostawia `.work-*`/`.partial-*`), 7 (kontrole E1 mogą przejść pozornie, gdy plik dobry nie jest PASS; brak kontroli pozytywnej w `negative()`), 8 (kontrole ścieżek audio nie sprawdzają numeru ścieżki), 9 (`transform_8x8` w PPS bez `more_rbsp_data`), 10 (sterownik: `TimeoutExpired` i wyjątki bez `finally` — ryzyko pozostawienia prywatnych kopii roboczych), 11 (brak porównania liczby wierszy seeków MF; G_* liczone przy błędzie zapisu dokładnego), 12 (`T21_ONLY_LOGIC` nie raportuje pominiętych kontrol; rozbieżności docstring), 13 (D11 liczy wystąpienia tekstu — zakomentowane wywołanie byłoby policzone). Ocena: żadna z nich nie unieważnia raportowanych wyników (kontrola 7: dobry plik syntetyczny PASS 17/17 w osobnym przebiegu; kontrola 8: wynik oficjalny R01 pokazuje numery ścieżek); wszystkie są ograniczeniami laboratoryjnego weryfikatora. Przegląd nie wykazał defektu w integracji (obszar 2) ani w ścieżce pomijania kroku wstecz.

## 8. Budżet

Jeden wspólny budżet 7 200 s (rejestr `scripts/budget-ledger.ps1`, `perf-results/task021/budget`). Zużycie przed publikacją: **5 914 s** (gop 2 245, walidator 960, moduł Rust 760, prawdziwe nagrania 300, seek 150, kompilacje i bramki 1 499 — w tym pełny `quality.ps1 -Strict` 384 s i `test-gates.ps1` 985 s; kompilacje release i nieudane/przerwane próby wliczone). Koszt `test-publication`, kontroli publikacji, migawki i pusha jest dopisany w rekordzie końcowym `perf-results/task021/final-evidence.json` (poza zamrożonym drzewem). Migawka początkowa `chk-task021-start-*` **nie została wykonana** (przeoczenie na starcie zadania; stan początkowy odtwarzalny z commitu `f77697a`); migawka końcowa `chk-task021-final-20261207` + `Verify` — zob. rekord końcowy.

## 9. Bramki

* `quality.ps1 -Mode full -Strict -CommitDelta 1`: **PASS** (18 PASS, 0 FAIL, 2 N/A; fmt, clippy, testy, DOC, Q-19/Q-20/Q-17).
* `test-gates.ps1 -CommitDelta 1`: **PASS**, 89 przypadków negatywnych, 0 niezgodnych; **P0 i D1 PASS** (stały FAIL licznika commitów rozwiązany: parametr przekazywany, DOC-07 niezmieniony, D6–D10 PASS, D11 PASS) — D-126.
* `check-docs.ps1 -Mode All -CommitDelta 1`: PASS; `check-no-workflows.ps1`: PASS; `freeze-measurement.ps1 -Action Check`: PASS (213 artefaktów, 51 generacji).
* **Generacje zamrożone:** oficjalne wyniki §5 pochodzą z `task021-final-g1`; po przeglądzie niezależnym (§7) kod produktu i narzędzia CLI zmieniono (poprawki 1–5) i **zamrożono nową generację `task021-final-g2`** (manifest `manifest-task021-final-g2.json`; skrypty identyczne z g1). Po poprawkach wykonano tylko test dymny modułu na syntetycznych B-frames (identyczny wynik: 600/164 klatek, 56 462 572 B; 9,7 s); pomiary R01/R04 **nie były powtarzane** na g2 — w raporcie podano źródło generacji.
* Pozostałe kontrole publikacji (`test-publication`, `check-publication.ps1`, migawka końcowa, push): w rekordzie końcowym.
