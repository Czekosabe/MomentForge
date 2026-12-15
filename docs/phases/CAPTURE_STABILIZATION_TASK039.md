# Task 039 — stabilizacja przechwytywania obrazu (ROADMAP 5a)

**Status: diagnostyka ZAKOŃCZONA (2026-12-15, D-275): mechanizm dominujących strat zidentyfikowany (93 % = przerzedzenie w etapie slotu przy szerokim paśmie przybycia, 7 % = odrzucenia w kanale przekazania); wynik C (diagnostyka bez zmiany silnika) — „CAPTURE STABILITY BLOCKER REMAINS”: stabilizacja 1080p60 NIE jest ukończona.** Zakres i budżet: [D-272](../DECISIONS.md) (10 000 s: work 4500, final 5500). Ustalenia: [D-273](../DECISIONS.md). Plan i jego dodatki z hashami, dziennik, wszystkie nagrania i skrypty: `perf-results/task039/` (poza Git; `PLAN.md`, `PLAN-ADD1.md`, `PLAN-ADD2.md`, `STAGE-LOG.md`, `RESULTS.md`). Kod produktu bez zmian względem commitu 36 (`23902fa`); dokumentacja Task 039 i 040 opublikowana wspólnym commitem dokumentacyjnym 37 ([D-275](../DECISIONS.md)). Zalecana tu opcja 1 (§8) została zbadana w [Task 040](ADAPTIVE_FRAME_SCHEDULING_TASK040.md) i **niezaakceptowana** jako zmiana produkcyjna.

## 1. Metoda
DIAGNOSE + lista kontrolna pomiarów + ograniczona metoda eksperymentalna: plan (hash `7607c13a…`) i jego dodatki (`f62af18c…`, `afa0ff9d…`) zapisane w dzienniku **przed** odpowiednimi nagraniami; kryteria reżimu zamrożone z 220 historycznych śladów (P0) przed pierwszym nowym nagraniem; stały porządek przebiegów (ABBA T U U T, potem B1…B10, potem H9); każdy przebieg raportowany (także FAIL), bez powtarzania do skutku. Nagrania: wyłącznie własne okno testowe (D3D 1920×1080, 60 Hz, wzorzec globalny) → WGC → `mf-rec-worker` → NVENC 16 Mb/s, 30 s; ocena: definicja oficjalna (braki = obrazy zakresu nieobecne w zdekodowanym pliku, powtórzenia = powtórzone obrazy pliku). Kryteria reżimu (zamrożone): D/U ≥ 1,5 = dostarczanie ciężkie; podatność na stratę = ciężkie + pasmo faz przybycia ≥ 12 ms; źródło ważne gdy opóźnienie malowania p99 ≤ 2,0 ms i rozrzut odstępów ≤ 1,5 ms. Instrumentacja diagnostyczna (adapter DXGI okna i workera, `--adapter`) została użyta tylko w binariach testowych `bin-d39/`, a po eksperymentach **usunięta z drzewa** (łatka i plik w `perf-results/task039/diag/`) — kod produktu i `UNSAFE_INVENTORY` bez zmian.

## 2. Wyniki rzeczywiste (16 nagrań; szczegóły: `perf-results/task039/RESULTS.md`)
Wszystkie 16 nagrań wykonano w **naturalnie występującym reżimie ciężkim** (D/U 2,7–3,0, kompozytor 144 Hz; ta sama maszyna, te same binaria, bez żadnego obciążenia sztucznego). Reżim ciężki odtwarza się więc **na żądanie** (L-250/L-263: nie jest stanem rzadkim ani zależnym od obciążenia).

| zestaw | n | absent % (limit 0,5) | repeats % | wynik wobec limitu 0,5 % | wobec celu 0,25 % |
|---|---|---|---|---|---|
| P1 ABBA (2 ze śladem, 2 bez) | 4 | 0,000–0,167 | 0,056–0,222 | 4 PASS | 4 PASS |
| seria B (ślad, 1080p60, 30 s) | 10 | 0,000–1,335 (suma 113/17 980 = 0,63 %) | 0,056–1,390 | **4 PASS / 6 FAIL** | 2 PASS / 8 FAIL |
| H9 E0 (adapter 0 jawnie) | 1 | 0,890 | 1,002 | FAIL | FAIL |
| H9 E1 (źródło na adapterze 1) | 1 | 1,445 | 1,445 | FAIL, **źródło nieważne** (opóźnienie malowania p99 2,39 ms) — bez wniosków o stracie | — |

Przebiegi P1 (4/4 bez przekroczenia) i seria B (6/10 FAIL) pochodzą z tej samej maszyny w odstępie ~20 min i z tymi samymi binariami: **brak różnicy wykazanego zachowania silnika, a zmienność między nagraniami jest cechą reżimu** (nie wolno uogólniać przebiegów dobrych ani złych).

## 3. Gdzie powstają straty obrazów (L-205, L-263, L-274)
* Rozliczenie ślad ↔ niezależne dekodowanie zgodne w 16/16 nagrań śledzonych (absent_trace = absent_dekodowanie ±1). Instrumentacja nie zmieniła wyniku w sposób wykazany (n = 2 + 2; mediana kopiowania 3,26–3,35 vs 3,09–3,22 ms; równoważności nie dowiedziono).
* Przyczyny strat serii B (113 obrazów): **105 (93 %) = „thinning” w etapie slotu** (więcej niż `keep_ready` obrazów gotowych przy zamknięciu slotu), **8 (7 %) = obrazy, których wszystkie dostarczenia (2–3) odrzucił kanał przekazania** (`never_arrived`); żaden obraz nie zginął w kolejce kodera, w koderze ani w pliku; brak innych losów.
* Źródło rysuje równomiernie (opóźnienie malowania p99 ≈ 1 ms w obu reżimach); rozrzut faz przybycia (pasmo 13–16 ms przy slocie 16,7 ms) powstaje **po źródle** (kompozytor/WGC); dostarczanie ciężkie ≠ strata (pasmo 7–9 ms bez strat w danych historycznych).
* **Odtworzenie rzeczywistym kodem `Slots` (offline, nie przechwytywanie):** zarejestrowane liczniki odtworzone dokładnie w 10/10 śladów (100 % slotów bierze zarejestrowany obraz). Wnioski: (a) głębszy bufor (D-265) usuwa straty, ale przesuwa wyświetlanie z 1 na 2 sloty (+1 slot treści) — wymiana znana, nieprzywrócona; (b) **strata zależy silnie od fazy siatki slotów**: najlepsza faza daje 0–2 pominięte obrazy w 10/10 śladów (suma 8 zamiast 105) za +0,15 slotu (+2,5 ms) średniego opóźnienia, tylko 0–36 % faz daje ≤ 1; (c) fazy nie da się wybrać z pierwszych N obrazów w sposób niezawodny (N = 30–120: suma 53–69, pojedyncze przebiegi gorsze niż zapis; N = 300: 32; N = 600 ≈ 10 s: 13; wyrocznia: 8), a dla długich (300 s) śladów historycznych jedna stała faza nie wystarcza (cap-g3: 188 → 109; cap-g5: 77 → 9). Mechanizm jest więc ustalony (niedopasowanie stałej fazy siatki, wyznaczanej z ≈ 8 obrazów na starcie, do niestacjonarnego, szerokiego rozkładu przybycia), ale **bezpieczna naprawa wymaga ciągłej adaptacji fazy w trakcie nagrania** — zmiany osi czasu wideo względem dźwięku do ±1 slot i przebudowy etapu slotu, czyli poza ograniczoną naprawą (plan §5, wymaga ADR i osobnego zadania).

## 4. Rozliczenie luk
| ID | Status po Task 039 |
|---|---|
| L-205 | mechanizm ustalony i zmierzony (thinning slotu przy szerokim paśmie przybycia; zależność od fazy siatki); **nierozwiązany** — brak naprawy, limit 0,5 % przekroczony w 6/10 nagrań serii B |
| L-250 | reżim ciężki odtwarza się naturalnie na tej maszynie (16/16); obciążenie sztuczne nie było potrzebne (H5–H7 niewykorzystane); GPU NOT RUN |
| L-263 | zmienność reżimu potwierdzona (P1 4/4 dobre, seria B 6/10 FAIL w jednym oknie czasowym); wpływ LOC-1 nie badany (kod bez zmian); **nierozwiązany**; przyczyna samego przełączenia kompozytora (D/U 1 ↔ 3) nadal nieustalona — H9 (adapter) obalona dla D/U przy adapterze domyślnym (D/U 2,9 na adapterze 0; E1 nieważne) |
| L-273 (część nagrywania) | część nagrywania wyjaśniona: te same FAIL wynikają z reżimu ciężkiego, nie z lokalizacji; część UI poza zakresem |
| L-274 | wybór (a)/(b)/(c) bez zmian: nowe dowody dla opcji „adaptacja fazy” (patrz 3); głębokość bufora nieprzywrócona |

## 5. Zasoby, opóźnienie, A/V
Kopiowanie GPU→CPU: mediana 3,0–4,0 ms (maks. 9–23 ms); kolejki ograniczone (bez przepełnień kodera); czas startu kodera 225–2119 ms (L-261/L-275 → Task 040). **A/V NOT RUN** (brak zmiany silnika); GPU i CPU NOT RUN (brak nieinwazyjnego licznika bez nowych narzędzi).

## 6. Przegląd, bramki, drzewo
Kod produktu bez zmian względem `23902fa`; **pełny łańcuch bramek (quick, check-docs, test-gates, Strict) NIE URUCHOMIONY** zgodnie z wynikiem C (plan §6; zatrzymanie przed kosztownymi bramkami). Zmieniono tylko dokumentację (patrz HANDOFF). Kontrola dokumentacji: `check-docs -Mode All` (wynik w HANDOFF).

## 7. Budżet i granice
Wykorzystanie puli work według księgi: patrz `perf-results/task039/budget` (≈ 3 000 / 4 500 s; final 0 / 5 500). Nierozwiązane: L-205, L-250 (przyczyna przełączenia), L-263, L-274; L-204, L-228, L-268, L-279 bez zmian.

## 8. Opcje dla koordynatora (zalecany zakres Task 040)
1. **Adaptacja fazy siatki slotów w trakcie nagrania** (ADR): ocena fazy z ≥ 300–600 obrazów, powolne przesuwanie siatki ograniczone do ±1 slotu, z zachowaniem wspólnej osi czasu (pts); kandydat z oceną offline: suma strat 105 → 13–32 na 10 śladach przy +2,5 ms średniego opóźnienia; wymaga weryfikacji A/V, serii 10 × 30 s i próby 300 s oraz decyzji o akceptowalnym przesunięciu A/V (≤ 1 slot).
2. Akceptacja głębokości 3/4 z +1 slotem opóźnienia treści (D-265; wymaga kompensacji A/V, tj. odpowiedniego przesunięcia znaczników czasu dźwięku — zmiana poza zakresem tego zadania).
3. Ograniczenie gwarancji 1080p60 do reżimu lekkiego (L-274 c) — dziś nie dające się zagwarantować, bo reżim ciężki jest stanem naturalnym tej maszyny.
Zalecenie: opcja 1, osobne zadanie; L-261/L-275 (start) razem z Task 040 zgodnie z D-272. **Rozstrzygnięcie (D-275):** opcja 1 zbadana w Task 040 (kontroler C2) i niezaakceptowana; L-261/L-275 przeniesione do osobnego Task 041 (tylko plan); kierunek architektoniczny (znaczniki czasu klatek, oś źródłowa, synchronizacja z kompozytorem) — Task 042, bez decyzji.

TASK 039 — CAPTURE STABILITY BLOCKER REMAINS

## 9. Zmienione pliki i retrospektywa
Zmienione w repozytorium (tylko dokumentacja): `CHANGELOG.md`, `docs/DECISIONS.md` (D-272, D-273), `docs/HANDOFF.md`, `docs/KNOWN_ISSUES.md` (L-205, L-250, L-263, L-273, L-274), `docs/PROJECT_STATE.md`, `docs/phases/QUALITY_GATE_STABILIZATION.md` (§12), `docs/phases/CAPTURE_STABILIZATION_TASK039.md`. Kod (`crates/`) bez zmian: diagnostyczna instrumentacja adaptera użyta tylko w `perf-results/task039/bin-d39/`, usunięta z drzewa.
Kontrola dokumentacji: `check-docs -Mode All` (bez `-CommitDelta`, bo nie ma commita): 10/10 PASS (DOC-07 36 commitów, DOC-09, DOC-10).

Retrospektywa:
1. Dobrze: zamrożenie kryteriów reżimu z danych historycznych przed nagraniami; odtworzenie rzeczywistym kodem `Slots` z walidacją na zapisie; sprawdzenie wskaźnika „pasmo + D/U” zamiast samej liczby dostarczeń.
2. Dobrze: decyzja o zatrzymaniu po ustaleniu mechanizmu zamiast wymuszania naprawy poza zakresem (plan §5, wynik C).
3. Źle: pierwsza miara „piku zaległości” była błędna (scalone kopie) — wymieniona na `offer_to_slot_close`; należało ją zweryfikować na jednym śladzie przed analizą całości.
4. Zmienność między nagraniami (P1 4/4 dobre, seria B 6/10 FAIL) pokazuje, że krótkie serie bez znanego stanu kompozytora mogą dać fałszywe PASS — kolejne zadania muszą raportować D/U i pasmo przy każdym nagraniu.
5. Otwarte: przyczyna przełączania D/U 1 ↔ 3 (kompozytor), nie badana dalej (poza zakresem bez zmian ustawień Windows).
6. Dla Task 040: wybór opcji z §8 przez koordynatora; start nagrania (L-261/L-275) razem, bo długi czas uzbrajania (do 2,1 s) wpływa na fazę siatki.
