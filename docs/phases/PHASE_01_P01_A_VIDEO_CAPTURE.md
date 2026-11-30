# PHASE 01 / P01-A — Video Capture Proof of Concept (raport)

Zadanie: Task 003, część B. Data: 2026-11-30. Poprzedni etap: [P01-0R](PHASE_01_P01_0R_HARNESS_HARDENING.md) (bramka przeszła). Decyzje: [ADR 0006](../adr/0006-windows-bindings-p01-a.md) (Proposed — decyzja badawcza), D-017, D-018.
Kod: `poc/capture-poc` (`mf-source`, `mf-capture`) — **eksperymentalny, niezacommitowany** (commit P01-A wymaga odrębnej zgody właściciela). Orkiestrator: `scripts/run-p01a.ps1`. Surowe wyniki: `perf-results/p01a/` (lokalnie, ignorowane przez Git).

Statusy wyłącznie: `PASS` / `FAIL` / `BLOCKED` / `NOT RUN` / `N/A`. Liczby pochodzą z plików wyników i z wyjść poleceń; nic nie wymyślono ani nie zaokrąglono na korzyść. **Przechwytywanie dotyczyło wyłącznie własnego okna testowego (WGC) oraz — za osobną zgodą i po potwierdzeniu monitora — jednego monitora `\\.\DISPLAY1` (DXGI Desktop Duplication); żaden obraz nie został zapisany ani wysłany; nie użyto audio, mikrofonu, gier, PresentMon.** Nie oznaczamy R-03 / R-04 / R-08 jako w pełni zamkniętych.

## 1. Zgody i zakres
- Własne okno testowe (WGC): zgoda D-017. DXGI Desktop Duplication: **osobna** zgoda „Tak, po potwierdzeniu monitora”; monitor `\\.\DISPLAY1` (wbudowana matryca 1920×1080) potwierdzony przez właściciela odpowiedzią w oknie dialogowym przed uruchomieniem A12, z oświadczeniem o braku prywatnych treści. Poza A12 jedyne dodatkowe uruchomienia `dxgi` to dwie kilkusekundowe próby diagnostyczne tego samego monitora (diagnoza §9), też bez zapisu obrazu.
- Aktywny pomiar: **22,6 min** (limit 60 min; każdy scenariusz ≤ 20 min).

## 2. Kryteria ustalone PRZED pierwszym uruchomieniem
Zapisane w nagłówku `scripts/run-p01a.ps1` (A01–A13). Główne kryterium (A03): ≥ 10 min źródła 1080p60 o zweryfikowanym rozmiarze i tempie, ≥ 99,5% **unikalnych** dostępnych klatek (mianownik jawny), brak nieograniczonego wzrostu RAM/uchwytów/tekstur, brak awarii i procesów-sierot. **Kryteria nie były zmieniane po obejrzeniu wyników.** Zmiany po pierwszych uruchomieniach dotyczyły wyłącznie defektów narzędzia (§9) oraz dodania **nowego** scenariusza A07B (jego kryteria są identyczne z A07 i zostały dopisane do nagłówka przed jego uruchomieniem); wynik A07 (FAIL) został zachowany.

**Mianowniki** (`compare.rs`): *PRIMARY* — klatki wyprodukowane przez źródło między czasem prezentacji pierwszej i ostatniej przechwyconej klatki (pomija rozruch i zatrzymanie sesji); *strict* — klatki zaprezentowane w `[start, stop]` sesji. Raportowane są oba. Liczone są **unikalne identyfikatory** — duplikaty tej samej klatki (zob. §6) nie podnoszą wskaźnika.

## 3. Dokumentacja pierwotna (D-013)
Przeczytana przed implementacją (2026-11-30), pełny rejestr i luki: [RESEARCH.md](../RESEARCH.md). Luki, które rozstrzygnął dopiero pomiar: strony `CreateForWindow` nie opisują kosztu zasobów ani zdarzenia `Closed` dla okna bez pompy komunikatów; strony Desktop Duplication nie mówią nic o ponownym tworzeniu duplikacji w tym samym procesie (zob. §9).

## 4. Wiązania Windows (spike, ADR 0006)
`windows` 0.62.2 (RAII COM/WinRT) użyte w całym `capture-poc`; harness pozostaje na `windows-sys`. W kodzie crate'a ok. 67 miejsc `unsafe` (116 w całym drzewie wg Q-11, z czego 49 w harnessie) (cienkie wywołania FFI, każde z `SAFETY:`), obiekty COM zwalniane przez `Drop`. Pierwszy build z zależnościami 1 min 07 s (2 wątki, niski priorytet). Wniosek badawczy (nie ostateczny): RAII bardzo ułatwia cykl życia, **ale nie chroni przed błędami semantycznymi** — oba największe defekty narzędzia (§9: nadpisywanie parametru wyjściowego bez zwolnienia, kolejność zwalniania duplikacji) wynikały z API wyjściowych w stylu C, a nie z braku RAII.

## 5. A01 — inwentarz GPU i mapowanie LUID (PASS)
| Adapter | LUID | VRAM dedykowany | Wyjścia | D3D11 |
|---|---|---|---|---|
| AMD Radeon(TM) Graphics (0x1002/0x1638) | `0x00000000_0x00011420` | 496 MiB (+16 054 MiB współdzielone) | **1**: `\\.\DISPLAY1` 0,0,1920,1080 (fizycznie 1920×1080, DPI 120 = 125%, 144 Hz) | 11_1 |
| NVIDIA GeForce RTX 3060 Laptop (0x10DE/0x2520) | `0x00000000_0x0001233B` | 5994 MiB | **0** | 11_1 |
| Microsoft Basic Render Driver (0x1414/0x008C) | `0x00000000_0x000122C1` | 0 | 0 — adapter **programowy** (`DXGI_ADAPTER_FLAG_SOFTWARE`) | 11_1 |

Zbiór LUID z DXGI == zbiór LUID z liczników PDH (`GPU Adapter Memory`) — adaptery identyfikowane po LUID, nie po kolejności (indeks 0 = AMD, ale to nie jest tożsamość). Wyniki wcześniejszego inwentarza sprzed ustawienia świadomości DPI (1536×864) są **wirtualizowane** i nie powinny być używane.

## 6. Wyniki scenariuszy (wersja końcowa binariów; historia nieudanych przebiegów w §9)

| ID | Scenariusz | Status | Wynik |
|---|---|---|---|
| A01 | inwentarz, LUID, D3D11 | **PASS** | §5 |
| A02 | smoke WGC własnego okna 1280×720@30, 3 s | **PASS** | 319 klatek, 319 rozkodowanych, 91 unikalnych id, wskaźnik 100%, rozmiar zawartości 1280×720 |
| A03 | **WGC 1080p60, 600 s** | **PASS** | §6.1 |
| A04 | źródło statyczne | **FAIL** | §6.2 |
| A05 | zmiana rozmiaru źródła | **PASS** (po naprawie źródła) | 3 różne rozmiary (1920×1080, 1280×720, 960×540), 5 zmian, 2537 rozkodowanych klatek, 24 nierozkodowane (przejścia) |
| A06 | zamknięcie źródła w trakcie | **FAIL** | §6.3 |
| A07 | start/stop ×20 w jednym procesie | **FAIL** | §6.4 |
| A07B | j.w., jeden współdzielony `GraphicsCaptureItem` | **PASS** | §6.4 |
| A08 | przeciążony odbiorca (50 ms/klatkę, kolejka 1, 2 bufory) | **PASS** | §6.5 |
| A09 | anulowanie i timeout | **PASS** | anulowanie → kod 10, brak `mf-capture`; skrócony czas harnessu → job zabija proces, brak sierot |
| A10 | macierz adapterów 2×2 | **PASS** | §7 |
| A11 | liczniki GPU na własnych procesach | **PASS** | §8 |
| A12 | DXGI Desktop Duplication (zgoda + potwierdzony monitor) | **PASS** | §6.6 |
| A13 | wstrzykiwanie błędów | **PASS** | `device`, `session-start`, zła tożsamość okna → kod 2 z komunikatem; potem normalne przechwytywanie (292 klatki); brak procesów-sierot |

### 6.1. A03 — kryterium główne (PASS)
Warunki wstępne zweryfikowane: klient źródła **1920×1080** (okno bez ramki, adapter AMD, 144 Hz, DPI 120), tempo prezentacji źródła **60,0 kl./s** (wymagane 59–61). 600,0 s przechwytywania, wyjście 0.

| Miara | Wynik |
|---|---|
| Unikalne klatki przechwycone | **36 001**; brakujących id **0**; najdłuższa seria braków 0; luki id 0; nierozkodowanych 0 |
| Wskaźnik przechwycenia | **100%** (PRIMARY: 36 001/36 001; strict: 36 000/36 000), próg 99,5% |
| Klatki dostarczone przez WGC | 73 494 (średnio 122,5 kl./s) — **w tym 37 493 duplikatów** tej samej klatki (51%); zob. uwaga poniżej |
| Odstęp przybycia klatek | p50 7,30 ms, p95 16,13 ms, p99 17,16 ms, max 21,7 ms |
| Odstęp `SystemRelativeTime` | p50 6,59 ms, p95 19,30 ms, p99 33,2 ms, max 38,0 ms |
| Prezentacja źródła → przybycie klatki | p50 5,75 ms, p95 19,54 ms, p99 20,44 ms (QPC w jednej domenie czasu) |
| Koszt diagnostycznego odczytu id (kopia 320×8 do staging + `Map`) | p50 213 µs, p95 1,48 ms, p99 2,96 ms, max 16,8 ms — **ścieżka diagnostyczna, kosztowana osobno**; pełnej klatki nie odczytywano |
| Obsługa klatki łącznie | p50 261 µs, p95 1,54 ms, p99 3,05 ms |
| Klatki trzymane jednocześnie | max **3** (pula: 3 bufory); żywych na końcu **0**; wszystkie `Close()` |
| Proces przechwytywania | WS 20,9–25,5 MiB; uchwyty 280–290 (STABLE); wątki 6–13; CPU średnio 0,15% jednego CPU (p95 1,56%, max 3,1%) |
| Pamięć prywatna | 6,8 → 13,6 MiB (7,0 MiB w 10. s), **schodkowo** (zob. poniżej); werdykt harnessu `WARMUP_THEN_STABLE` |
| GPU (adapter AMD) | VRAM dedykowany procesu 34,1 MiB (stały), współdzielony 0,7 MiB; silnik 3D ≤ 1,4% |

**Zastrzeżenia (nie ukrywam):**
1. **Duplikaty:** WGC dostarcza klatki w tempie zbliżonym do odświeżania ekranu (144 Hz), powtarzając ostatnią klatkę źródła — ok. dwa razy więcej niż produkuje źródło. Wskaźnik liczy unikalne id, więc wynik 100% nie jest zawyżony duplikatami, ale odbiorca **musi deduplikować** (po id/czasie). Przyczyny nie zweryfikowano.
2. **Pamięć prywatna rosła schodkowo** (+0,4 MiB ~100 s, +0,8 ~180 s, +1,5 ~300 s, +3,7 ~540 s). Harness: nachylenie całego okna 0,415 MiB/min (poniżej progu wykrywania 0,5 MiB/min), ogon bez trendu (z = 0,78) → `WARMUP_THEN_STABLE`. **Hipoteza (niezweryfikowana osobnym eksperymentem):** wektory statystyk per klatka w `mf-capture` (~40 B/klatkę × 73 494 ≈ 2,9 MiB + zapas przy podwajaniu pojemności; schodki pasują do podwajania). Narzędzie ogranicza to twardym limitem czasu (≤ 1200 s), ale **to nie jest dowód braku wycieku** (L-15); w produkcie dane per klatka muszą być agregowane/ograniczone.
3. **`SystemRelativeTime` jest późniejszy niż moment wywołania zdarzenia** (różnica przybycie − `SystemRelativeTime`: p50 −14,7 ms, p95 −11,6 ms) — to **nie jest** opóźnienie przechwytywania; semantyka znacznika wymaga osobnego zbadania, **nie używać go jako miary latencji**.

### 6.2. A04 — źródło statyczne (FAIL)
Kryterium: ≤ 10 klatek dla okna niezmieniającego treści. Wynik: **165 klatek w 8,08 s (20,4 kl./s), wszystkie z id 0** (164 duplikaty). W dwóch wcześniejszych przebiegach: 85 klatek (10,5 kl./s) i 135 (16,7 kl./s). **WGC dostarcza klatki także bez nowej treści**, w zmiennym tempie 10–20 kl./s; kursor nie jest przechwytywany (`IsCursorCaptureEnabled = false`). Przyczyna niezweryfikowana (hipotezy: ponowna kompozycja okna przez DWM; aktywność systemu). Wniosek dla projektu: **nie zakładać, że brak klatek = brak zmian i nie zakładać „jedna klatka = jedna zmiana”** — potrzebna deduplikacja i, dla Instant Replay, kontrola przepływu niezależna od liczby klatek WGC.

### 6.3. A06 — zamknięcie źródła podczas przechwytywania (FAIL)
Kryterium: zdarzenie `GraphicsCaptureItem.Closed` widziane i sesja kończy się sama ≤ 5 s po zamknięciu. Wynik: **zdarzenie `Closed` nie nadeszło w żadnym z 3 przebiegów** (0/3), mimo że okno zostało zniszczone (strumień klatek urwał się w chwili zamknięcia). Zapasowe wykrywanie przez odpytywanie `IsWindow` (dodane po pierwszym FAIL, raportowane osobno) zadziałało: okno wykryte jako zniszczone po **4,77 s**, sesja zakończyła się sama po łącznie 6,5 s, kod 0, brak sierot. Przyczyna niedostarczenia zdarzenia niezweryfikowana (hipoteza: model wątkowy MTA bez dispatchera/pompy komunikatów w `mf-capture`). **Wniosek:** w produkcie zamknięcie źródła wykrywać redundantnie (zdarzenie + odpytywanie), nie polegać wyłącznie na `Closed`.

### 6.4. A07 / A07B — start/stop ×20 w jednym procesie (A07 FAIL, A07B PASS)
Kryterium: 20/20 cykli ok, uchwyty po cyklu 20 ≤ po cyklu 3 + 8, pamięć prywatna ≤ + 20 MiB. **A07: cykle ok, ale uchwyty 191 → 227 (+36 w 17 cykli = dokładnie +2,0/cykl, liniowo, powtarzalnie w 3 przebiegach)**, pamięć 4,4 → 5,2 MiB. **Lokalizacja** (diagnostyczna podkomenda `leakprobe`, 20–30 cykli na etap w jednym procesie): urządzenie D3D11, urządzenie WinRT, pula klatek, sesja, handlery zdarzeń i `StartCapture` **nie** dodają uchwytów; **przyrost +1 uchwyt na każde wywołanie `IGraphicsCaptureItemInterop::CreateForWindow`** (etapy `item`…`start` ~1/cykl; etapy `device`, `winrt-device` 0). Pełne przechwytywanie dodaje dodatkowo ~+1/cykl (nie zlokalizowane). **Test obejścia:** jeden współdzielony `GraphicsCaptureItem` (`--reuse-item 1`, ponowne użycie przez wszystkie cykle) — przyrost **0** w probe (`item+reuse`, `start+reuse`) i **A07B: 191 → 193 (+2 w 17 cykli), PASS**. Wniosek: tworzyć element raz na okno i ponownie go używać; nie tworzyć nowego elementu przy każdym starcie nagrania. Czy uchwyt jest zwalniany przy zniszczeniu okna lub końcu procesu — niezweryfikowane.

### 6.5. A08 — przeciążony odbiorca (PASS)
Odbiorca 50 ms/klatkę, kolejka 1, pula 2 bufory, 20 s: przetworzono 393 klatki (callback 394), **0 odrzuceń „kolejka pełna”** (WGC sam nie dostarcza klatek, gdy pula nie ma wolnych buforów), **802 id nieprzechwycone** (wskaźnik 32,9%, najdłuższa seria braków 3), brak duplikatów, klatek trzymanych max 2, żywych na końcu 0, zatrzymanie czysto, wyjście 0, brak sierot. Przeciążenie osiągnięte (nie BLOCKED). Wniosek: przeciążony odbiorca **traci klatki po stronie systemu, bez narastania pamięci po stronie aplikacji** — limit zasobów jest ograniczony liczbą buforów puli.

### 6.6. A12 — DXGI Desktop Duplication (PASS)
Wyjście `\\.\DISPLAY1` na adapterze AMD (urządzenie D3D11 utworzone na adapterze właściciela wyjścia), 30,0 s, `AcquireNextFrame` zawsze z ograniczonym timeoutem (100 ms), `ReleaseFrame` przez strażnik RAII.

| Miara | Wynik |
|---|---|
| Wywołania `AcquireNextFrame` | 2404, timeouty 0 |
| Aktualizacje obrazu pulpitu | **1802** (60,06/s); `AccumulatedFrames` suma 1802 (nie równa liczbie wywołań) |
| Aktualizacje wyłącznie kursora | **602** — liczone **osobno** (`LastPresentTime == 0 && LastMouseUpdateTime != 0`) |
| Unikalne id źródła | 1801 (1 duplikat); wskaźnik **100%** (PRIMARY 1801/1801, strict 1800/1800), brakujących 0 |
| Prezentacja źródła → przybycie | p50 2,20 ms, p95 2,78 ms, p99 3,17 ms |
| Odstęp aktualizacji | p50 16,68 ms, p95 17,49 ms, p99 17,90 ms |
| `ACCESS_LOST` | rzeczywistych 0; **symulowane odzyskanie 1× udane** (0,43 ms) po naprawie kolejności zwalniania (§9) |
| Zawartość chroniona | zamaskowane klatki: 0; złączone prostokąty: 0 |

Obrazów nie zapisywano ani nie wysyłano; odczytywany był wyłącznie pasek id 320×8 px z własnego okna testowego.

## 7. A10 — macierz adapterów (PASS, wersja końcowa)
Źródło renderuje na adapterze R, przechwytywanie (urządzenie D3D11 + pula WGC) na adapterze C; wyświetlacz jest podłączony do AMD.

| Render → przechwytywanie | Klatek (20 s) | Wskaźnik | Dostarczone kl./s | Krzyżowo |
|---|---|---|---|---|
| AMD → AMD | 2456 | 100% | 122,7 | nie |
| AMD → NVIDIA | 2426 | 100% | 121,3 | tak |
| NVIDIA → AMD | 2463 | 100% | 123,2 | tak |
| NVIDIA → NVIDIA | 2444 | 100% | 122,2 | nie |

W pierwszym przebiegu (źródło z wyciekiem referencji RTV, §9) kombinacje z przechwytywaniem na NVIDIA dawały 95,7% (AMD→NVIDIA) i 94,3% (NVIDIA→NVIDIA); po naprawie źródła wszystkie cztery to 100%. **Nie rozstrzygam, czy różnica wynikała z wycieku, czy ze zmienności** — n = 1 przebieg na kombinację, brak powtórzeń. Pamięć GPU procesu przechwytywania zmierzona tylko na adapterze renderującym (orkiestrator czytał jeden LUID): AMD→AMD 51 MiB dedyk., NVIDIA→NVIDIA 33 MiB; wiersze krzyżowe puste (proces nie ma pamięci na adapterze renderującym) — **pełna tabela per LUID nie została zebrana**. Kombinacje spoza dwóch adapterów sprzętowych (Intel itp.): **NIEZWERYFIKOWANE** (brak sprzętu).

## 8. A11 — liczniki GPU na własnych procesach (PASS)
- **Obciążenie:** własne źródło 1080p60 (PID zmienny) na adapterze AMD (`…11420`): 29 próbek silnika 3D, **max 5,3%** wykorzystania 3D, 58 wierszy pamięci (dedykowana i współdzielona rozdzielone); typy silników widoczne dla procesu: 3D, Compute 0/1, Copy, High Priority Compute, Security 1, Timer 0, Video Codec 0, Video Decode 1, Video JPEG (zero poza 3D).
- **Kontrola bezczynna:** własny proces bezczynny z włączonymi licznikami GPU → status `NO_INSTANCE: counters work, but the process had no GPU instance (not zero)` (nie zero).
- **Poziom weryfikacji V4:** osiągnięty **wyłącznie dla silnika 3D** (silnik faktycznie używany przez własny proces). **Silniki Video Encode/Decode: NIE zweryfikowane** (nie były używane) — V4 dla kodowania pozostaje na P01-D.
- **Koszt harnessu z licznikami GPU:** koszt próbki p95 **5,25 ms** (A11, 1. przebieg), **7,51 ms** (A11, końcowy), **7,58 ms** (A03, 600 próbek); średnia 2,9 ms, pierwsza próbka 21 ms (inicjalizacja PDH); odczyt wątków p95 ~4,2–4,8 ms; CPU własne harnessu 0,9–1,1% jednego CPU. Kryterium H10 (p95 < 5 ms) dotyczyło próbkowania **bez** liczników GPU — z licznikami **nie jest spełnione**, więc liczniki GPU włączać tylko tam, gdzie są potrzebne (lub próbkować rzadziej).

## 9. Defekty narzędzia znalezione i naprawione w trakcie (kryteria bez zmian)
Wszystkie nieudane przebiegi zachowane w `perf-results/p01a/` (`*-first-run`, `*-second-run`, `results-*FAIL*`).

| # | Objaw | Przyczyna (zweryfikowana) | Naprawa |
|---|---|---|---|
| 1 | A02: 113/113 klatek nierozkodowanych, rozmiar 1282×759 | okno z ramką: WGC przechwytuje całą powierzchnię okna (pasek tytułu + ramki), pasek id leży w obszarze klienckim | źródło = okno `WS_POPUP` w (0,0): powierzchnia = obszar kliencki |
| 2 | porównanie ze źródłem „brak pliku” | log źródła zapisywany na końcu jego pracy, porównanie próbowało go czytać w trakcie | podkomenda `compare` uruchamiana po zakończeniu źródła; źródło czeka na koniec (nie jest zabijane) |
| 3 | A05: źródło ginie na `ResizeBuffers` (E_INVALIDARG), strumień urywa się po pierwszej zmianie rozmiaru | **wyciek referencji widoku RTV w pętli klatek źródła**: `CreateRenderTargetView(..., Some(&mut rtv))` nadpisuje parametr wyjściowy **bez zwolnienia poprzedniej wartości**, każda klatka przypinała bufor tylny | `rtv = None` przed każdym tworzeniem; `ClearState`+`Flush` przed `ResizeBuffers` |
| 4 | A05: kryterium „≥ 3 rozmiary” niemożliwe do spełnienia | źródło przełączało tylko 2 rozmiary (błąd w projekcie generatora, nie w kryterium) | źródło cyklicznie: pełny, 2/3, 1/2 — kryterium nietknięte |
| 5 | A06: zdarzenie `Closed` nie nadchodzi | nieznana (§6.3) | dodatkowe odpytywanie `IsWindow`, raportowane osobno |
| 6 | A07: +2 uchwyty/cykl | `CreateForWindow` (§6.4) | opcja `--reuse-item`, scenariusz A07B |
| 7 | A12: `DuplicateOutput` → E_INVALIDARG po symulowanym `ACCESS_LOST` | nowa duplikacja tworzona, gdy stara jeszcze istnieje — dotyczyło też **prawdziwej** ścieżki `ACCESS_LOST` | zwolnienie starej (`take()`/`drop`) przed utworzeniem nowej |
| 8 | A12: argument `\\.\DISPLAY1` → `\.\DISPLAY1` przez `pwsh -File` | gubienie podwójnego ukośnika | normalizacja nazwy w orkiestratorze |

Pierwszy przebieg A12 został zaliczony przez skrypt jako FAIL (brak JSON) — to był defekt orkiestratora/narzędzia, nie systemu; dwa kolejne FAIL-e również są zachowane. Wyniki A10/A08/A11/A13 z pierwszego przebiegu pochodzą ze źródła z defektem nr 3 i zostały **powtórzone na finalnych binariach** (tabele w tym raporcie to wersja końcowa).

## 10. Stabilność, cykl życia tekstur i sprzątanie
- Klatki WGC: każda zamykana (`Close`), licznik żywych klatek na końcu = **0** we wszystkich scenariuszach; maks. jednocześnie trzymanych: 3 (A03), 2 (A08).
- Zasoby COM zwalniane przez `Drop`; kopie obrazu: **nie twierdzimy „zero-copy”** — liczba kopii wewnętrznych systemu `UNVERIFIED` (niewidoczna z aplikacji); jawnie wykonywana jest jedna kopia pod-prostokąta 320×8 w ścieżce diagnostycznej (kosztowana osobno), zero w ścieżce normalnej.
- Brak procesów `mf-source`/`mf-capture`/`mf-target`/`mf-harness` po każdym scenariuszu (sprawdzane przez orkiestrator; końcowa kontrola: 0). Brak awarii.
- Wyciek uchwytów w A07 zlokalizowany i obejściem usunięty (§6.4). Przyrost pamięci prywatnej w A03 — §6.1 pkt 2.

## 11. Rozliczenie
| Wymaganie zadania | Status | Dowód |
|---|---|---|
| Dokumentacja pierwotna przeczytana (D-013) | PASS | RESEARCH.md; luki wskazane |
| Spike `windows` vs `windows-sys` + ADR | PASS (ADR Proposed) | §4, ADR 0006 |
| Inwentarz DXGI + mapowanie LUID↔PDH | PASS | §5 |
| Syntetyczne źródło D3D11 z id; rzeczywisty rozmiar/DPI/odświeżanie/tempo | PASS | §6.1 (1920×1080, DPI 120, 144 Hz, 60,0 kl./s) |
| WGC własnego okna (tożsamość HWND/PID, ograniczona pula, zwalnianie klatek, zmiana rozmiaru, zamknięcie, timeout) | PASS z zastrzeżeniami | A02–A09; A06 FAIL (zdarzenie `Closed`) |
| Zarządzanie teksturami/kopiami (bez pełnego odczytu; diagnostyka osobno) | PASS | §6.1, §10 |
| DXGI Desktop Duplication (za zgodą) | PASS | §6.6 |
| Metodologia metryk (mianowniki, duplikaty, luki, jitter, latencja, CPU/RAM/VRAM) | PASS | §2, §6.1 |
| Macierz adapterów | PASS (2 adaptery sprzętowe; pełna tabela GPU niezebrana) | §7 |
| Weryfikacja liczników GPU harnessu (obciążenie + bezczynność; V4 tylko dla użytych silników; koszt) | PASS | §8 |
| Scenariusze A01–A13 (≤ 20 min każdy, ≤ 60 min razem, ≥ 20 cykli w A07, bez resetów sterowników) | PASS | 22,6 min; 20 cykli; żaden reset |
| Kryterium główne (A03) | **PASS** | §6.1 |
| Nieudane scenariusze zachowane i przeanalizowane | PASS | A04, A06, A07 (+ historia §9) |
| Bramki: `quality full -Strict` + rzeczywisty wynik pomiaru | PASS | 16 PASS / 0 FAIL, 85 testów; pomiary: `perf-results/p01a/results-*.json` |

**Podsumowanie:** kryterium główne P01-A (A03) spełnione z wskaźnikiem 100% unikalnych klatek 1080p60 przez 10 minut na własnym oknie; 3 scenariusze FAIL (A04 powtarzające się klatki w oknie statycznym; A06 brak zdarzenia `Closed`; A07 wyciek uchwytu przy `CreateForWindow`) zachowane, przeanalizowane, dla A07 znaleziono i przetestowano obejście. **Wyniki dotyczą jednego laptopa, jednego źródła syntetycznego (nie gry) i jednego przebiegu na scenariusz; nie zamykają R-03/R-04/R-08.**

## 12. Ograniczenia
- Jedno urządzenie (AMD iGPU + NVIDIA dGPU), Windows 11 (R-19), SteelSeries działa w tle (R-16).
- Źródło syntetyczne (prosty render w stałym tempie), **nie gra**: zachowanie WGC/DD dla gier pełnoekranowych, anty-cheatu, treści chronionych, wielu monitorów, zmiany DPI/rozdzielczości w trakcie — **NIEZWERYFIKOWANE**.
- n = 1 przebieg A03 (10 min); brak testów długotrwałych (godziny); `STABLE` ≠ brak wycieku (L-15).
- Brak kodowania i audio — poza zakresem.

## Dopisek datowany 2026-11-30 (Task 004): decyzje koordynatora i status

- **P01-A nie jest zatwierdzone jako zakończony etap** (A04, A06, A07 FAIL oraz niewiadome dotyczące pamięci i podstawy czasu). Poniższe wyniki **nie zostały zmienione**; kolejne badania i nowe kryteria: [P01-AR](PHASE_01_P01_AR_CAPTURE_RELIABILITY.md).
- **A04:** decyzja koordynatora — założenie „powtarzające się id = defekt do deduplikacji” było błędne; powtórna dostawa obrazu nie jest sama w sobie defektem WGC. Pierwotny FAIL A04 i jego kryterium pozostają; nowe kryteria **A04R** (scheduler CFR) — wynik: FAIL na jednym zarejestrowanym warunku, zachowanie schedulera poprawne (P01-AR §8.2).
- **A06:** przyczyna braku zdarzenia `Closed` nadal nieustalona (0/6 w dodatkowych wariantach MTA/STA/DispatcherQueue); wykrywanie redundantne działa (P01-AR §7).
- **A07:** przyczyna zlokalizowana: port `ALPC Port` na każdy NOWY element capture, element jest niszczony (P01-AR §6); poprzednie sformułowanie „+1 uchwyt na CreateForWindow” pozostaje prawdziwe jako obserwacja.
- **Pamięć A03** (6,8 → 13,6 MiB): przyczyną były wektory per klatka — **potwierdzone** (po zamianie na struktury strumieniowe brak wzrostu); wcześniejszy opis „hipoteza” zastąpiony ustaleniem w P01-AR §10.
- **`SystemRelativeTime`:** ujemne różnice nie wynikają z błędnej konwersji; znacznik leży po `Present` i po callbacku w 100% dostaw (P01-AR §9).
- Binaria testów P01-A nie miały zapisanych hashów; wyniki nie są przypisywane do finalnego buildu (macierz: P01-AR §12).