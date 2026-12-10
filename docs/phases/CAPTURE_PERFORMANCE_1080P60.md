# Task 028 — Wydajność przechwytywania i stabilizacja 1080p60 (Phase 06-B, ciąg dalszy)

Status: **WYKONANY LOKALNIE, NIEZACOMMITOWANY; AKCEPTACJA ZABLOKOWANA — WYMAGANE POPRAWKI** (2026-12-09). Przyczyna L-205 ustalona i usunięta dla źródła D3D przy 1080p60 w krótkich przebiegach (3 × 0 % utraty na drodze od źródła do pliku), ale **kryteria zarejestrowane przed przebiegiem oficjalnym NIE zostały spełnione w całości**: przebieg 300 s (1,078 % wobec limitu 0,5 %) i para regresyjna 720p60 (przebieg „po” z postojem zapisu do kodera 1,9 s). Kryteriów nie poluzowano, przebiegów nie powtarzano „do skutku”, budżetu nie rozszerzono. Zadanie nie zawiera commita ani pusha. Stabilizacji 1080p60 **nie** uznajemy za zakończoną.

> **Uzupełnienie (runda 2, 2026-12-09):** wyniki tej rundy (`cap-g3`, w tym FAIL) pozostają bez zmian; ukierunkowana stabilizacja, nowa generacja `cap-g4` (228 PASS / 3 FAIL) i status końcowy — [CAPTURE_STABILIZATION_R2](CAPTURE_STABILIZATION_R2.md).

## 1. Zakres i autoryzacja

Polecenie koordynatora z 2026-12-09 (po domknięciu Task 027, commit `1e09313`): zdiagnozować utratę obrazów przy 1080p60 z rozliczeniem pojedynczych obrazów, naprawić przyczynę najprostszym środkiem, rozliczyć L-205/L-206/L-209/L-212/L-213, wykonać pomiary oficjalne według kryteriów zarejestrowanych przed przebiegiem. Wyłącznie własne okna testowe uruchomione przez agenta (≤ 300 s w jednym przebiegu); nie wykonano przechwytywania pulpitu, cudzych okien, gier, mikrofonu ani dźwięku systemowego. Ustawień systemu i monitora nie zmieniano. Budżet 9000 s (z czego ≥ 3000 s zarezerwowane na końcowe pomiary, przegląd i bramki), rejestr `perf-results/task028/budget` (pule: eksploracja 6000 s, końcowa 3000 s); budżet Task 027 nie został przeniesiony.

## 2. Wejście i stan repozytorium

HEAD = `origin/main` = `1e0931317ff0f45470ba6466e28c10d25835a45c` (commit 25), drzewo czyste na starcie. Migawka startowa `chk-task028-start-20261209` (553 plików; wykonana zgodnie z AGENTS.md §4c i **nie** przedstawiana jako migawka sprzed Task 027, L-213). Manifest `cap-g1` (HEAD różny od bieżącego, bo manifest sporządzono na niezatwierdzonym kodzie): `measure-manifest.ps1 -Action Verify -AllowAncestorHead` akceptuje wyłącznie HEAD będący przodkiem bieżącego (testy N83–N87); manifest historyczny **nie został zmieniony**. Dodatkowo ustalono (DEFERRED–JUSTIFIED): manifest liczy skróty bajtów drzewa roboczego (część plików CRLF w drzewie, LF w blobach, `core.autocrlf=true`), więc świeże wyjście z gita nie odtworzy skrótów — dotyczy atrybucji, nie integralności, szczegóły w L-219.

## 3. Metodyka diagnozy (L-205)

Rozliczenie każdego obrazu z unikalnym numerem odczytywanym **z pikseli** (nie z liczby wywołań rysowania) na wspólnej osi czasu QPC: namalowanie → (dowód prezentacji DXGI, gdy dostępny) → dostawa WGC → kopia GPU→CPU → oferta do slotu → wybór/przerzedzenie → kolejka → zapis do kodera → numer odczytany ze zdekodowanego pliku. Ślad jest wyłączony domyślnie, ograniczony (stała pojemność, przepełnienie liczone) i kosztuje jeden odczyt flagi atomowej na zdarzenie (`recording_core::trace`, `capture_win::clock`, `capture_win::trace_report`). Dwa niezależne źródła: okno GDI oraz okno z łańcuchem wymiany DXGI flip model (`mf-capwin --render gdi|d3d`). Seria bazowa (przed jakąkolwiek optymalizacją; nic nie odrzucono): 10 przebiegów po 20 s przy 1080p60.

| Źródło | Utrata od źródła do pliku (% obrazów okna), pięć przebiegów |
|---|---|
| D3D (baza) | 3,00 / 3,67 / 3,59 / 4,09 / 6,76 |
| GDI (baza) | 0,58 / 30,9 / 17,2 / 7,9 / 7,1 |

Wszystkie straty bazowe powstawały **po** dostarczeniu obrazu (`after_delivery` ≈ `e2e`), w etapie wyboru slotu (`superseded_in_slot` 36–371), nie w WGC, kopii, kolejce ani koderze.

## 4. Przyczyna (L-205) i dowód

Polityka slotu z Task 027 „w slocie wygrywa najnowszy obraz” nie ma marginesu fazy, gdy częstotliwość źródła równa się częstotliwości wyjścia. Rozstęp czasu dostawy ≈ 11 ms wobec slotu 16,67 ms powodował, że dwa różne obrazy trafiały do jednego slotu (jeden ginął), a sąsiedni slot był pusty (powtórzenie CFR). Dowody: (1) rozliczenie etapów; (2) powtórzenie offline zapisanych strumieni dostaw (`scripts/replay-task028-slots.ps1`) starą polityką odtwarza zmierzoną utratę w przybliżeniu, nową zostawia tylko efekty brzegowe (3–8 obrazów na starcie/końcu); (3) eksperyment A/B/A/B na źródle D3D: utrata bazowa 0,08–0,25 % → 0 % po poprawce; (4) źródło szybsze od wyjścia (120 Hz → 60 fps): powtórzenia spadły z 4,5–5,9 % do 0,75–0,83 %.

## 5. Poprawka (ADR 0060, D-163…D-168)

Mała ograniczona kolejka wygładzająca (`Slots`, `MAX_PENDING = 3`): slot bierze **najstarszy** obraz wyprodukowany przed jego końcem (stempel, nie chwila odczytu); identyczne dostawy kompozytora są scalane (rzadki skrót FNV; zostaje najnowsza kopia danych i pierwszy znacznik; liczone w `frames_identical_merged`); obrazy odrzucane wyłącznie, gdy gotowe są więcej niż dwa różne obrazy (liczone w `frames_superseded`); wyrównanie fazy startowej z obrazów różnych, nie z dostaw; pełne rozliczenie dostaw: `delivered = offered + superseded + identical_merged + warmup_discarded + pending_at_end + refused` po stronie nagrywarki oraz `feed_dropped_at_source + wrong_size + discarded_while_lost` po stronie źródła (+0…3 w locie). Bez kopiowania „na zapas”, bez obniżania jakości, bez cichego 30 FPS, bez zero-copy (kopia GPU→CPU ≈ 2,4–3,3 ms mediany przy budżecie 16,67 ms — dane nie uzasadniają). `SyntheticReport::complete()` wymaga ≥ 1 klatki; `is_degenerate()` (< 2 klatek) oznacza sesję zakończoną przed uruchomieniem zegara.

## 6. Kryteria zarejestrowane przed przebiegiem oficjalnym

W nagłówku `scripts/measure-task028-capture.ps1` (zamrożone w generacji `cap-g3`): ≥ 3 niezależne krótsze przebiegi 1080p60 oraz 1 przebieg 300 s, nowe procesy, ≥ 2 źródła kontrolowane; regresja 720p30/1080p30/720p60 w parach „przed/po” (różnica ≤ +1,0 pkt); serie start/stop, bezpieczeństwo źródła i wycieki; **≤ 0,5 % niezamierzonej utraty/powtórzeń na przebieg** (metryki odróżniają utratę od zamierzonego wyboru), najdłuższa seria brakujących/powtórzonych ≤ 2, brak obcych obrazów, przestawień, nierozliczonej utraty, nieograniczonego wzrostu, procesów pozostałych po teście. Źródło GDI oceniane tylko kryteriami nagrywarki (utrata po dostarczeniu), bo w badanym stanie wyświetlania gubi obrazy przed wywołaniem zwrotnym (L-216).

## 7. Wynik oficjalny (generacja `cap-g3`, manifest `manifest-cap-g3.json`, zamrożone binaria; nic nie powtarzano)

Część 1 (`result-cap-g3-part1.json`): **136 PASS, 3 FAIL, 0 BLOCKED, 108 N/A (raportowane)**. Część 2 (`result-cap-g3-part2.json`): **29 PASS, 4 FAIL, 0 BLOCKED, 4 N/A**.

| Scenariusz | Wynik |
|---|---|
| CAP-28-A, 1080p60 D3D, 3 × 30 s (nowe procesy) | **PASS**: utrata 0 / 0 / 0 %; jedno powtórzenie (0,056 %) na krawędzi startu w każdym; najdłuższa seria powtórzeń 1; kolejka ≤ 1 |
| CAP-28-B, 1080p60 GDI, 3 × 30 s | kryteria nagrywarki **PASS** (utrata po dostarczeniu 0 %); od źródła do pliku 28,2 / 28,3 / 24,9 % — obrazy niedostarczone przez źródło przed wywołaniem zwrotnym; **nie** dowodzi stabilności drugiego źródła (L-216) |
| CAP-28-D, 720p30 przed → po | 0 % → 0 % (PASS) |
| CAP-28-D, 1080p30 przed → po | 0,111 % → 0 % (PASS) |
| CAP-28-D, 720p60 przed → po | **FAIL**: 8,004 % → 15,342 %; po: 167 obrazów usuniętych z kolejki zapisu (liczone), najdłuższa seria 83; w tym przebiegu zapis do wejścia kodera zatrzymał się na 1,94 s (mediana 0,5 ms); w przebiegu „przed” postój 306 ms, 11 usunięć |
| CAP-28-E/F, 10 cykli start/stop, 9 odmów, okluzja, zamknięcie, stop, stop wczesny | PASS (okluzja: 2,7 % obrazów braku źródła — zamierzone, ocenione osobnymi kryteriami) |
| CAP-28-C, 1080p60 D3D, 300 s | **FAIL** (4 kryteria): utrata po dostarczeniu 1,045 % (188 obrazów przerzedzonych), od źródła 1,078 %, powtórzenia 194 (1,078 %), najdłuższa seria 7 (limit 2). Zero usunięć w kolejce, zero postojów zapisu > 50 ms, tożsamość rozliczenia spełniona, brak wzrostu uchwytów/pamięci |

**Rozrzut i najdłuższe serie (nie średnia):** krótkie przebiegi D3D 0 / 0 / 0 %; przebieg 300 s 1,078 %; dwa przebiegi referencyjne 720p60 8,0 % i 15,3 %. Jedyna regresja „po” nad „przed” pochodzi z postoju zapisu do kodera, nie z etapu wyboru slotu (przerzedzenie = 0 w obu przebiegach 720p60).

## 8. Analiza porażek (bez poprawiania po fakcie)

**Przebieg 300 s.** Przerzedzenia (188) nie są rozłożone równomiernie: 47 w sekundach 47–49 i 8 w 180, reszta pojedyncze (po 1–3 na sekundę). Z śladu: indeks slotu producenta zaczyna odstawać od czasu obrazów o 3–6 slotów (do ≈ 100 ms) w sekundach 47–50 oraz o 3–5 w 179–180, 203, 214, 218, 235, 293; w tym czasie liczba ofert na sekundę spada (138–155 wobec ≈ 180). Wniosek: **wątek producenta był opóźniany względem zegara (≈ 100 ms), a ograniczona kolejka wygładzająca (3 obrazy) nie mieści zaległości**; nadmiar jest przerzedzany i liczony (żadnej ukrytej straty). Przyczyna opóźnienia wątku **nie ustalona** (hipotezy: planowanie wątków przy równoległej próbkowanej diagnostyce, obciążenie systemu; niezweryfikowane). Powtórzenie zapisanych ofert z większymi progami (`MaxPending 5`, limit gotowych 4: 2 utracone zamiast 31 w modelu) **nie odtwarza** zmierzonych 188 przerzedzeń (model nie zna opóźnień wątku), więc nie jest dowodem skuteczności poprawki. Nie wprowadzono jej: wymagałaby nowej generacji i nowych przebiegów oficjalnych, a pozostały budżet puli końcowej (960 s) tego nie pokrywa; nie przyznaję sobie budżetu.

**Przebieg 720p60 „po”.** Zapis ramki do wejścia kodera (`ffmpeg` stdin, NVENC) zatrzymał się na 1,94 s; kolejka `DropOldest` (pojemność 8) usunęła 167 obrazów i policzyła je (`frames_dropped_in_queue`), plik ma poprawną oś CFR (powtórzenia, nie dziury). Podobne postoje wystąpiły też w przebiegach pomocniczych: 2 z 45 przebiegów diagnostycznych (433 ms, 1,46 s) i w 3 z 13 oficjalnych (408 ms, 306 ms, 1,94 s). Przyczyna (przeciwciśnienie rury/kodera czy system) **nie ustalona** (L-215).

## 9. Opóźnienia (L-206) — CZĘŚCIOWE

Przebieg 300 s (ścieżka D3D; mediana / p95 / p99 / maks, n = 17993 lub 17805): malowanie → wywołanie zwrotne 10,0 / 14,1 / 17,7 / 49,5 ms; wywołanie → koniec kopii 3,5 / 8,3 / 12,0 / 29,9 ms; oczekiwanie w slocie (oferta → zamknięcie slotu) 23,5 / 35,7 / 41,4 / 52,4 ms; oczekiwanie w kolejce 2,1 / 6,1 / 13,3 / 76,1 ms; przekazanie do wejścia kodera 2,0 / 5,1 / 7,4 / 34,8 ms; **malowanie → wejście kodera 40,2 / 52,4 / 59,1 / 123,6 ms**. Przekazanie ramki do `stdin` kodera **nie jest** kodowaniem. Kodowanie, trwałość i opóźnienie „szkło → plik” **NOT MEASURED** (L-217).

## 10. Zasoby (L-209), przebieg 300 s

CPU skumulowane: proces roboczy 11,45 s (3,8 % jednego rdzenia), koder 29,47 s (9,7 %), potok 13,4 %; okno testowe 5,41 s (poza potokiem). Pamięć prywatna roboczego: szczyt = mediana 113,3 MiB (bez wzrostu), uchwyty 307, wątki 16; koder szczyt 350,3 MiB. GPU (średnia z całego okresu, według typów silników, bez sumowania): proces roboczy 3D 18,7 % (maks. 20,7 %); koder: VideoEncode 40,3 %, Copy 12,3 %, CUDA 11,9 %. Pamięć dedykowana GPU: roboczy 51 MiB, koder 146 MiB. Dysk 1729 MiB (3,92 MiB/s). Porównanie przed/po (CAP-28-G, 1080p60 GDI 30 s): CPU potoku 10,8 % → 6,9–8,7 % (D3D) i 10,7–11,8 % (GDI), w granicy +5 pkt. Zastrzeżenia metody i szumu próbnika: L-217, L-218.

## 11. Zmiana stanu środowiska w trakcie zadania

W pierwszej serii (≈ 13:03–13:11) WGC dostarczał obrazy z częstotliwością ≈ 144 Hz z duplikatami, GDI dostarczał ≈ 100 % obrazów, a statystyki ramek DXGI istniały. Od ≈ 13:21 WGC dostarcza ≈ jedną dostawę na obraz niepowtarzalny, statystyk DXGI brak, a źródło GDI traci 25–30 % **przed** wywołaniem zwrotnym (po dostarczeniu 0 %; stare i nowe binaria tak samo). Ustawień systemu i monitora nie zmieniano, przyczyny (źródło czy kompozytor) **nie ustalono**; wyniki obu stanów zachowano (`perf-results/task028/diag`).

## 12. Rozliczenie L-205, L-206, L-209, L-212, L-213

* **L-205:** przyczyna ustalona i usunięta dla źródła D3D 1080p60 w krótkich przebiegach; **nie rozstrzygnięty** w całości — bieg 300 s i postoje kodera (L-214, L-215).
* **L-206:** PARTIAL (§9).
* **L-209:** metodyka zastosowana (CPU skumulowane na proces, GPU z całego okresu per silnik, pamięć prywatna szczyt/mediana, uchwyty, wątki, kolejka, dysk) — ograniczenia w L-217/L-218.
* **L-212:** FIXED — test faza→t0 (`grid_offset_ns`, 6 mutantów zabitych), `run_live` z obrazami ze stemplami (3 nowe testy integracyjne), przyczyna zakończenia pomocnika (komunikat błędu nazywa pomocnika/koder/rurę), rozliczenie oczekujących obrazów (`frames_pending_at_end`), zatrzymanie podczas uzbrajania/wyrównania i kontrakt bardzo krótkiej sesji (`is_degenerate`); VERIFIED–NO DEFECT — pełna kontrola tożsamości poprzedza każdą drogę do obrazu (test statyczny kolejności); DEFERRED–JUSTIFIED — atrybucja manifestu przy CRLF (L-219).
* **L-213:** migawka startowa zadania wykonana; historyczny brak migawki Task 027 pozostaje faktem.

## 13. Przegląd niezależny

Jeden przegląd (≈ 500 s, wpisany do rejestru). Potwierdzone blokery naprawione i zweryfikowane: tożsamość dostaw ignorowała straty po stronie źródła (dodano człony źródła i tolerancję 0…3 w locie), przeniesienie jednego slotu przy wyrównaniu startowym (do slotu 1 trafiają tylko obrazy ze stemplem ≥ `t0`). Uwagi opcjonalne zapisano (L-218). Mutacje lokalne: 6 mutantów logiki fazy/wyboru (M1–M6) — wszystkie zabite.

## 14. Dokładne miejsce wznowienia

Zob. [HANDOFF](../HANDOFF.md): (1) decyzja koordynatora o budżecie następczym; (2) zbadać opóźnienia wątku producenta (rozważyć większą kolejkę wygładzającą z nieprzerzedzającym dobieraniem zaległości, osobny wątek czytający źródło) i postoje zapisu do kodera; (3) nowa generacja `cap-g4` i pełny przebieg oficjalny według tych samych kryteriów.
