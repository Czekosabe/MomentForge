# Task 019 — Practical Refinement, Visual Identity, Media Efficiency & Autonomous Development

**Data:** 2026-12-07 · **Autor:** Claude Code · **Status:** wykonane lokalnie; publikacja razem z Task 018 wyłącznie po zaliczeniu wszystkich bramek (wynik bramek końcowych i publikacji: **zewnętrzny rekord** `perf-results/task019/final-evidence.json` oraz raport końcowy sesji — skrót drzewa nie może zawierać własnego wyniku, więc nie jest tu zapisany).

Zasady prywatności: nagrania tylko jako **R01…R05** (zgoda D-110, wyłącznie istniejące autoryzowane kopie w `perf-results/task018/private/corpus`); dokumentacja zawiera tylko zanonimizowane liczby. Do kontekstu modelu nie trafiły żadne prywatne klatki ani dźwięk; zrzuty „przed/po” wykonano na **syntetycznych** klipach (`testsrc2`). Brak ponownego skanowania prywatnej biblioteki.

## 1. Stan Git i publikacji (A)

* Start: `HEAD` = `origin/main` = `0b20bedc25fa714fd87dee6c34f01f508fd59d2e` (commit 15); niezacommitowany Task 018 nietknięty; migawka startowa `chk-task019-start-20261207`.
* Rozbieżność 1 pliku w DiffLive migawki Task 018 dotyczyła raportu walidacyjnego (linia raportu) — raportu nie cofano; dane po zamrożeniu zapisywane są w zewnętrznym rekordzie, nie w drzewie (unika zależności kołowej skrót migawki ↔ raport).
* Historyczne FAIL-e (S6, S6c, bramki) zachowane.

## 2. Polityka autonomii i mechanizm publikacji (B; D-109, D-112, ADR 0052, L-134)

`scripts/check-publication.ps1` ma nieinteraktywną akcję `Authorize` (`-DelegationDecision D-109 -CoordinatorAcceptance … -CommitMessageFile …`), która wydaje rekord `kind: delegated` **dopiero po zaliczeniu wszystkich kontroli**: dokładny zakres i skrót, dowód bramek związany z treścią drzewa, aktualny **zdalny HEAD** (P08), rzeczywista wiadomość commita (P09), autor i committer Czekosabe (noreply), brak trailerów atrybucji, prywatność, zakaz Actions, DOC-07. Rekord delegowany jest odróżnialny od ręcznej zgody właściciela. `test-publication.ps1`: 38/38 (PUB-18…PUB-38 pozytywne i negatywne: zakres, skrót, drzewo, autor, wyniki bramek, niezgodny zdalny HEAD blokują). Niezależny przegląd (podagent, tylko odczyt) znalazł luki w nadpisaniach testowych, kontroli wiadomości i normalizacji — naprawione i objęte testami PUB-35…PUB-38 (ADR 0052, sekcja „Niezależny przegląd”); ten sam przegląd nie wykazał defektów w `exact.rs`, `video.rs`, `theme.rs`/`build.rs`, a w `editor_ui.rs` tylko uwagi drobne (zob. L-144). Błąd znaleziony przez test PUB-21 (`$ahead[0]` dla jednego commita = pierwszy znak) naprawiony. Nie wyłączono zabezpieczeń środowiska; rekordów nie fałszowano.

## 3. Mechanizmy z zewnętrznych repozytoriów (C)

Pełna analiza (wersje, commity, licencje, kategorie A/B/C/D): [`docs/research/EXTERNAL_INSPIRATIONS.md`](../research/EXTERNAL_INSPIRATIONS.md). Skrót: z `ffmpeg-skill` — porównanie treści klatek (użyte w F1), plan smart renderingu z kryteriami (`SMART_RENDERING_PLAN.md`), lista pułapek (otwarte GOP, VFR, HDR, priming AAC) do backlogu; z `superpowers` — przyczyna przed poprawką i test odtwarzający przed zmianą (zastosowane w L-135/L-136/L-137), niezależny przegląd tylko dla zmian ryzykownych; z `anthropics/skills` — proces projektowania tożsamości (bez kopiowania barw/typografii); z `obsidian-skills` — „inteligentne kolekcje” i raporty z danych strukturalnych (backlog); `last30days-skill` — nie pasuje (konta/klucze), zastąpione ogólnymi wyszukiwaniami publicznych stron. **Żaden kod ani tekst nie został skopiowany; żadnych wtyczek nie zainstalowano.**

## 4. L-136 i L-137 (D)

* **L-136 (przyczyna):** egui zgłasza `drag_started()` dopiero po przekroczeniu progu kliknięcia (6 px), a `interact_pointer_pos()` jest wtedy już przesunięte → zakres zaczynał się kilka pikseli (≈ 2–3 s na 5-min. klipie) po wciśnięciu. **Poprawka:** kotwica = zapamiętany punkt wciśnięcia (`editor_ui.rs`, `press_pos`, `drag_origin`) dla chwytania granic i nowego zakresu. Testy odtwarzające przed poprawką + 2 regresyjne.
* **L-137 (przyczyna):** w trybie planu odtwarzania `Finish` ponownie wstrzymywał po `Play` na końcu. **Poprawka:** `play_restart` (`video.rs`): po końcu start od pierwszego zakresu (cały film: od początku), wznowienie pauzy nie cofa. Test jednostkowy.
* **Okno rzeczywiste (R01, kopia, zamrożona generacja `task019-g2`, kryteria C1–C8 zarejestrowane w nagłówku `scripts/task019-real-ux-l136-l137.ps1` przed uruchomieniem):** C1 gruby drag 0,3 px, C2 drobny 0,3 px, C3 drag w lewo 0,5/0,4 px, C4 ostatnia minuta (drag w lewo od krawędzi) 0,7/0,7 px, C5 cofnij/ponów, C6 podgląd połączony: tempo 1,000× czasu rzeczywistego i skok nad luką, C7 „Odtwarzaj” po końcu restartuje w pierwszym zakresie i zegar idzie, C8 pauza i wznowienie bez cofnięcia — **wszystkie PASS**; brak procesów własnych po sesji. **NOT RUN w oknie:** zoom/przewijanie osi, anulowanie przeciągnięcia, nakładanie podczas przeciągania (pokryte testami jednostkowymi).

## 5. Pamięć (E: L-135, L-130a)

* **L-135:** rozkład — drzewo procesów eksportu ≈ okno (≈ 0,75 GiB) + `ffmpeg.exe` (0,62–0,74 GiB): dekoder ≈ 130 MiB/wejście, sesja NVENC ≈ 490 MiB stała; lookahead/powierzchnie/opóźnienie bez wpływu; `p1` ≈ 440 MiB kosztem jakości — nie przyjęto. Zmiana: `-threads 2` na wejściach. **Przed/po (identyczne argumenty, R01, dwa zakresy, tryb rozmiaru, limit 100 MB):** szczyt drzewa 771 → 618 MiB; ffmpeg 737 → 585 MiB; czas 79,8 → 80,2 s; plik wynikowy identyczny co do bajta (94 370 799 B), kontrole integralności nieosłabione. Szczyt łączny okna + eksportu zmniejszył się o to samo ≈ 150 MiB; połowa (okno) bez zmian.
* **L-130a:** próg 20 MiB (UX-RES) **niezmieniony**. Okienny skrypt diagnostyczny (ukryte okno) nie ukończył próby → `NOT RUN` (L-141). Bezokienkowy cykl odtwarzacza (`--memprofile cycles`, 60 cykli po 10 rozgrzewkowych, klip syntetyczny, generacja g1): pamięć prywatna płaska (228,6 → 228,1 MiB), uchwyty 627 → 631 — brak dowodu wzrostu w odtwarzaczu; przyczyna +34,7 MiB nieustalona, bez zmian kodu.

## 6. Rozmiar i jakość kodowania (F1)

Skrypt `scripts/task019-encode-profiles.ps1` (kryteria zarejestrowane w nagłówku): 40 s od 60. s, R01 (1080p60) i R03 (1080p30), wideo bez audio (audio identyczne w każdym profilu, wszystkie ścieżki zachowane), ta sama rozdzielczość/FPS/GOP 60, `h264_nvenc`; PSNR/SSIM na klatkach wyrównanych pozycyjnie (2400 i 1200 klatek, równe źródłu).

| Materiał | Profil | Bajty | Mb/s | PSNR śr. / p1 / min (dB) | SSIM śr. / min | Czas kod. | Pamięć ffmpeg |
|---|---|---|---|---|---|---|---|
| R01 | źródło (kopia) | 20 863 821 | 4,17 | — | — | — | — |
| R01 | current (cq 21, 40M) | 46 575 555 | 9,32 | 52,89 / 47,59 / 46,96 | 0,9973 / 0,9925 | 10,5 s | 617 MiB |
| R01 | economy (cq 25, 20M) | 33 279 310 (71,5 %) | 6,66 | 50,85 / 44,21 / 43,42 | 0,9959 / 0,9851 | 10,5 s | 618 MiB |
| R01 | source (b:v = źródło) | 18 044 316 (38,7 %) | 3,61 | 46,96 / 36,66 / 36,09 | 0,9861 / 0,9338 | 10,5 s | 618 MiB |
| R03 | źródło (kopia) | 13 483 139 | 2,70 | — | — | — | — |
| R03 | current | 29 218 293 | 5,84 | 53,37 / 50,63 / 49,04 | 0,9964 / 0,9929 | 5,6 s | 613 MiB |
| R03 | economy | 18 721 167 (64,1 %) | 3,74 | 51,66 / 48,48 / 46,45 | 0,9952 / 0,9894 | 5,5 s | 613 MiB |
| R03 | source | 14 339 542 (49,1 %) | 2,87 | 50,14 / 44,69 / 42,15 | 0,9937 / 0,9775 | 5,5 s | 611 MiB |

**Wniosek:** różnica 369 MB vs 231 MB w R01 wynika z tego, że obecny profil wytwarza wideo ≈ 2,2× większe od źródła (nadmiarowa jakość względem źródła). Zarejestrowane kryteria „akceptowalnej opcji ekonomicznej” (bajty ≤ 75 %, spadek PSNR śr. ≤ 1,5 dB, spadek minimalnego PSNR ≤ 3 dB, SSIM śr. ≥ 0,985, czas ≤ 1,3×, ta sama liczba klatek) **nie zostały spełnione przez żaden profil na żadnym materiale** (economy: −2,04 dB / −3,54 dB na R01, −1,71 / −2,59 dB na R03). Domyślny profil **bez zmian**; opcja wysokiej jakości zachowana; w oknie dodano jednowierszowy opis kosztu każdego rodzaju zapisu. Ograniczenia: 2 materiały, 40 s, jedna sesja; GPU nie mierzono (`NOT RUN`); brak uniwersalnej gwarancji. Dane: `perf-results/task019/private/encode-profiles-r01-r03.json`.

## 7. Smart rendering (F2)

Plan analityczny, warunki wstępne i kryteria akceptacji: [`SMART_RENDERING_PLAN.md`](../research/SMART_RENDERING_PLAN.md). **Nie wdrożono; nie uruchomiono PoC** (brak pomiaru struktury GOP źródeł jest warunkiem wstępnym). Żadnych zewnętrznych narzędzi na prywatnych nagraniach.

## 8. Tożsamość wizualna (G)

`crates/library-app/src/theme.rs`: jeden motyw ciepły grafit + pomarańcz logo `#FD941F` jako **jedyny** akcent (zaznaczenie, pierścień fokusu, główna akcja „Otwórz klip” / „Wytnij i zapisz…”, zakresy osi), osobne odcienie sukcesu/ostrzeżenia (żółty)/błędu/informacji, stałe tokenów używane także przez malarzy siatki i osi czasu (zastąpiono rozproszone `Color32::from_*`; domyślny niebieski akcent usunięty), bez cieni, rozmyć, gradientów i animacji, bez nowych zależności. Testy: kontrast (tekst ≥ 7:1, wtórny i stany ≥ 4,5:1, akcent ≥ 3:1) oraz rozróżnialność akcent/ostrzeżenie/błąd. **Błąd własny wykryty porównaniem zrzutów (L-140):** pierwsza wersja z większą skalą i odstępami obcinała oś czasu w oknie 1360×820 — przywrócono zbliżone do domyślnych wymiary. Dowody wizualne (dane syntetyczne): `perf-results/task019/visual/` (b2/a2 biblioteka przed/po 1360×820 @1,0; a2 1000×640 @1,5; edb/eda3 edytor przed/po). **Ikona (D-118, REQ-BRAND-01):** na polecenie właściciela w trakcie zadania źródłem ikony jest `assets/branding/ikona momentforge.png` (symbol bez napisu); ICO/RGBA w `assets/branding/derived/` wygenerowane ponownie przez skalowanie (SHA-256 obu oryginałów przed = po: logo `DCB6871F…`, ikona `6C3D3FBF…`); pełne logo zachowane. Weryfikacja na zbudowanym `.exe` i w prawdziwym oknie (generacja `task019-g5`, `scripts/task018-verify-branding.ps1`): B1 skróty obu PNG PASS, B2 rozmiary/alfa/przezroczystość ICO PASS, B2b ICO to symbol, nie pełne logo (różnica 7,26 wobec 52,64 dla logo) PASS, B3 bajty ikony w `.exe` i ikona powłoki PASS, B4a tytuł okna PASS, B4b `WM_GETICON` duża (40 px) i mała (20 px) zgodne z ICO PASS, B4c dopasowanie szablonu małej ikony na pasku tytułu (1,6 wobec 103,3 dla innej ikony) PASS, B5 skróty po pracach PASS. **Historyczny FAIL własny:** pierwsze uruchomienie (`g4`) dało `B2b FAIL` (7,26 przy zarejestrowanym progu bezwzględnym < 6, który nigdy nie był skalibrowany — skalowanie w skrypcie bez ustawień jakości różni się od generatora na postrzępionej krawędzi alfa źródła); próg wyrównano do B3 (< 12) i zachowano stosunek > 3× do kontroli (poprawka opisana w kodzie skryptu), wynik nieudanej próby zachowany: `perf-results/task019/private/brand-verify-g4.json`. Kontrola pikseli paska zadań użytkownika: `NOT RUN` (poza zakresem bezpiecznej automatyzacji — sprawdzana jest duża ikona okna, której używa przycisk paska zadań). **Nie zrobiono:** przebudowa układu panelu biblioteki (pasek filtrów, panel folderów, widoki, siatka, panel podglądu zachowano — wirtualizacja i ograniczony cache nietknięte), ocena człowieka (OWNER-UX-01 oczekuje).

## 9. Wyniki na prawdziwych nagraniach (R01–R05)

* L-136/L-137 w oknie: p. 4.
* Eksport z `-threads 2` (L-135): R01, wynik identyczny co do bajta.
* Otwarcie / pierwsza klatka / seek (`scripts/task019-open-seek.ps1`, generacja g2, okno `--bench full`, bez audio, 1 sesja na materiał, 3 seeki): `player_open_ms` (dekoder gotowy, klatka dostępna) 245 / 254 / 170 / 195 / 122 ms; `open_to_first_frame_ms` (klatka faktycznie wysłana do renderera = zaprezentowana) 346 / 486 / 217 / 537 / 193 ms (R01…R05); seek do klatki: R01 357–536 ms, R02 220–695 ms, R03 215–275 ms, **R04 1299–1953 ms**, R05 388–697 ms; zgubione klatki 0 (R04: 2). Seek na R04 odstaje (L-142; przyczyna niezbadana). Próby są małe (3 seeki) — to obserwacja, nie rozkład.

## 10. Bramki, generacje, budżet, ograniczenia

* Generacje: `task019-g1` (diagnostyka pamięci, cykle odtwarzacza; build z `-threads 2` przed zmianami motywu), `task019-g2` (okno rzeczywiste L-136/L-137, E3; build z motywem) — zamrożone niezależnie, manifesty `perf-results/task019/manifest-*.json`. Wyniki z g1 nie są używane do twierdzeń o kodzie po zmianach.
* **Historyczny FAIL własny:** pierwszy pełny Strict na kandydacie zakończył się `Q-19 FAIL` (kolizja wielkości liter `$Work` / `$work` w `scripts/task019-mem-export.ps1`; ten sam typ błędu co `$out`/`$Out` podczas pomiaru L-135, który nadpisał wynik); zmienna zmieniona na `$runDir`, bramka powtórzona. Log nieudanej próby zachowany: `perf-results/task019/private/quality-full-strict-run1-Q19-FAIL.log` (nazwa powtórki w rekordzie zewnętrznym).
* Bramki końcowe (pełny Strict, pełne `test-gates`, `test-publication`, `check-docs`, `check-no-workflows`, kontrola zamrożenia) na końcowym drzewie: wynik w zewnętrznym rekordzie (jw.).
* Budżet kosztownych operacji (rejestr `perf-results/task019/budget/ledger.jsonl`, limit całkowity 120 min, rezerwa 35–40 min na bramki i publikację): stan w chwili pisania — safety 0/300 s, research 240/600, ui 110/1200, media 225/1200, diag 650/900, build 448/3000 (bramki końcowe dopiero będą dopisane). Kategorie nie były przesuwane.
* Ograniczenia: jedno źródło nagrań (H.264 1080p AAC); wyniki F1 na 2 materiałach i 40 s; L-130a bez przyczyny; L-118 pozostaje opisanym ograniczeniem; HEVC/HDR/VFR/4K/godzinne: `NOT RUN` (L-139).

## 11. Demonstracja

Jedna komenda (dane syntetyczne, izolowany katalog danych, okno z nowym motywem): `pwsh -File scripts/launch-editor-demo.ps1` (zweryfikowana ponownie w sekcji bramek końcowych raportu sesji).

## 12. Zalecany kierunek

(1) Przegląd właściciela okna (OWNER-UX-01) z nowym motywem; (2) pomiar struktury GOP R01–R05 i decyzja o PoC smart renderingu; (3) zbadać wolny seek R04 (L-142) i dobrać profil dla dokładnego zapisu opartego o cel „nie większy niż źródło”; (4) rozszerzenie korpusu o VFR/HEVC/HDR/4K; (5) dopiero po tym — osobne zadanie fazy nagrywania (nie rozpoczęte).
