# Phase 01 / P01-H — Wydajność interfejsu użytkownika (PoC) — raport

**Status: WYKONANE, NIEZATWIERDZONE, kod NIEZACOMMITOWANY (Task 008, część B; 2026-12-01).** Phase 01 nie jest ukończona; P01-B/C/E/F nie rozpoczęte. Wszystkie liczby pochodzą z wykonanych pomiarów (`perf-results/task008/`, katalog ignorowany przez Git). Kryteria są zarejestrowane w nagłówku `scripts/run-p01h.ps1` **przed** przebiegiem oficjalnym; dwie korekty kryteriów po shakedownie i jedna po przebiegu oficjalnym są wymienione jawnie (§13).

**To jest wynik pomiaru jednej technologii (egui/eframe) na jednej maszynie, na syntetycznych danych — nie makieta produktu, nie projekt graficzny i nie porównanie frameworków pomiarem.** Slint i iced zostały przeanalizowane tylko z dokumentacji (§12).

Powiązania: [ADR 0012](../adr/0012-ui-framework-egui.md) (rekomendacja), [DEPENDENCIES](../DEPENDENCIES.md) (graf eframe, deny/audit), [raport P01-G §17](PHASE_01_P01_G_PLAYBACK.md#17-domknięcie-p01-g--task-008-część-a-2026-12-01), [REQUIREMENTS](../REQUIREMENTS.md), [FEATURE_BACKLOG](../FEATURE_BACKLOG.md).

## 1. Wynik w skrócie

- **Technologia:** `egui`/`eframe` **0.37.0** (dokładne przypięcie, nie 0.38.0 z dnia zadania) + `wgpu` **30.0.2**, backend **DX12** na NVIDIA RTX 3060 (jawnie wymuszone `WGPU_BACKEND=dx12`, `WGPU_POWER_PREF=high`). Okno `mf-ui` z wirtualizowaną biblioteką, miniaturkami, podglądem rzeczywistego wideo z P01-G, osią czasu z przykładowymi zakresami i suwakami ścieżek audio. Żaden kod nagrywania (capture, koder, supervisor) nie jest linkowany; w przebiegach nie wykryto procesów `mf-worker*`, `mf-supervisor`, `mf-encode*`, `mf-capture`.
- **Biblioteka 100 → 50 000 klipów:** przewijanie 3000 px/s (≈ 20 wierszy/s), 8 s na przebieg: **interwał klatek p50/p95/p99 6,9 / 7,5 / 7,8 ms, max 8,1–14,2 ms, 0 interwałów > 33 ms i > 100 ms** na każdym rozmiarze (ekran 144 Hz). Rysowanych kart: **28 niezależnie od N** (wirtualizacja). Pierwsze widoczne karty 10–15 ms, 90% miniaturek 23–28 ms (zimna pamięć podręczna). Generacja 50 000 metadanych 26 ms; sortowanie po nazwie 13 ms, pozostałe operacje ≤ 3,3 ms.
- **Wideo 1080p60 w oknie, 20 s:** 1199/1200 klatek dostarczone do tekstury UI (59,95 fps), **0 odrzuconych**, interwał UI p99 7,8 ms (max 8,9 ms); dokładny seek mediana 69 ms / p95 110 ms, **0 błędnych klatek**; seek do klatki kluczowej p95 27 ms; przełączenie klipu mediana 83 ms.
- **To NIE jest zero-copy.** Ścieżka: dekoder (GPU) → procesor wideo (GPU: NV12→RGBA, skalowanie do 960×540) → **odczyt GPU→CPU** → **wysłanie CPU→GPU** do tekstury egui. Koszt: odczyt średnio 1,10 ms (p95 1,78), wysłanie 0,80 ms (p95 1,12), razem ≈ 1,9 ms/klatkę; CPU procesu 0,81% mocy maszyny. Import współdzielonej tekstury D3D11 do wgpu **nie został podjęty** (§9, §14).
- **Bezczynność:** w stanie ustalonym **1 klatka na 10 s** (jedyne zaplanowane wybudzenie) we wszystkich czterech stanach; CPU ≈ 0%; zminimalizowane okno nie jest rysowane (1 klatka w 2,5 s).
- **Stabilność:** 6 przypadków uszkodzonych/niedekodowalnych plików → komunikat w ≤ 106 ms, UI bez zacięć (max interwał 14,3 ms), dobry plik otwiera się potem; 20 otwarć/zamknięć: uchwyty 1177 → 1125, pamięć 569,8 → 567,0 MiB.
- **Wyniki negatywne / ograniczenia:** (a) **HUI-09 anulowanie miniaturek: FAIL w przebiegu oficjalnym** (0 anulowań — loader czyta z pamięci podręcznej systemu zbyt szybko); wariant z wolnym I/O (gen. 2) **PASS** (anulowano 3820 / 1524 żądań, UI bez zmian); (b) proces UI ma **≈ 530–660 MiB pamięci prywatnej** (≈ 400 MiB zaraz po starcie — inicjalizacja grafiki), nieadekwatne dla przyszłego trybu zasobnika; (c) nie zmierzono fizycznego wyświetlenia (PresentMon/fotodioda — brak zgody), audio/zegara audio, DPI systemowego, Slint/iced.
- Budżet P01-H: **17,4 min z 45** (shakedowny 9,1 + oficjalny 7,6 + wariant wolnego I/O 0,7 min).

## 2. Zgody, budżet, identyfikowalność

Zgody właściciela (Task 008): własne eksperymentalne okna UI, syntetyczne metadane i miniaturki, ≤ 45 min pomiarów P01-H, pobranie zależności Rust UI **egui/eframe 0.37.0** z kompatybilnym wgpu (+ Slint tylko po analizie licencji i osobnej zgodzie — **nie zainstalowany**), przypięcie dokładnych wersji, bez aktualizacji Rusta. Nie udzielono / nie użyto: słyszalnego dźwięku (mikser pisze do cichego ujścia), prywatnych klipów, nagrywania/mikrofonu/gier, PresentMon, zapisu zrzutu okna (nie wykonano).

Identyfikowalność: pełna bramka `-Strict` **PASS=17** (192 testy; Q-06 clippy `-D warnings`, Q-11 unsafe, Q-12 rejestr zależności, Q-13 `cargo audit`, Q-14 `cargo deny`, Q-19 skrypty), `cargo fmt --check`, build release, manifest `perf-results/task008/manifest-b.json` (76 źródeł, 14 binariów, 12 skryptów) zweryfikowany przed i po przebiegu oficjalnym `official-h1` (PASS); kod zmieniony po nim tylko o opcję `--thumb-delay-ms` (testowy parametr wolnego I/O) → nowy manifest `manifest-b2.json` i przebieg `official-h2` (PASS przed i po). Dziennik: `official-h1` 454 s, `official-h2` 42 s, shakedowny `budget-ledger-manual.csv` 546 s (**9,1 min**: m.in. pierwsza próba wideo ubita po 200 s z powodu zawieszenia automatu przy minimalizacji — cecha frameworka, §11).

Środowisko: Windows 11 Pro, Rust 1.100.1, NVIDIA RTX 3060 Laptop (sterownik 32.0.16.2101) renderuje i dekoduje, **panel (144 Hz, 1920×1080, skala systemowa 125%) jest podłączony do iGPU AMD** — prezentacja klatek renderowanych na NVIDIA prawdopodobnie wymaga kopii między adapterami; zgadza się z tym obserwowany silnik `5|Copy` NVIDIA ≈ 15% (przyczyna wnioskowana, **nie zmierzona wprost**).

## 3. Kandydaci i zależności (HUI-01)

| Framework | Wersja / licencja (źródło: crates.io API, 2026-12-01) | Status w tym zadaniu |
|---|---|---|
| **egui / eframe / egui-wgpu** | 0.38.0 najnowsza (opublikowana w dniu zadania); **użyto 0.37.0** (warunek właściciela); MIT OR Apache-2.0; MSRV 1.95 | **zmierzony** |
| wgpu | 30.0.2 (MIT OR Apache-2.0), w grafie eframe 0.37.0; `windows` 0.62.2 w całym grafie (ta sama wersja co `playback-poc`) | użyty |
| Slint | 1.19.1; GPL-3.0-only OR Royalty-free-2.0 OR Software-3.0; **warunki licencji royalty-free nieprzeczytane**; feature `unstable-wgpu-30`/`-29` istnieje, import tekstury D3D11 nieudokumentowany; wirtualizacja `ListView` niezweryfikowana | **tylko analiza**, nie zainstalowany (wymaga analizy licencji i zgody) |
| iced | 0.14.0 (grudzień 2025; MIT); README: „experimental”; renderery wgpu i tiny-skia; widget własny istnieje, import zewnętrznej tekstury niezweryfikowany; `lazy` jako feature | **tylko analiza** |

Zależności: `eframe` z `default-features = false`, features `wgpu` + `accesskit` — **bez `default_fonts`** (czcionki OFL/Ubuntu nie wchodzą do listy; czcionka systemowa Segoe UI ładowana w czasie działania, nic nie jest dystrybuowane). **+332 pakiety** w `Cargo.lock` (19 → 351), z czego 122 kompilowane na Windows. Audyt: `cargo deny` licencje/bany/źródła/advisories PASS (po dopisaniu do listy dozwolonych **`Zlib`** — `foldhash` — i **`ISC`** — `libloading`, obie z uzasadnieniem w DEPENDENCIES); `cargo audit` PASS (baza z 2026-11-30, nieaktualizowana). Najnowsza wersja `eframe` (0.38.0) została opublikowana w dniu zadania (2026-12-01); użyto starszej 0.37.0 zgodnie z decyzją właściciela.

## 4. Architektura PoC okna

`mf-ui` (`poc/ui-poc`): `data.rs` (syntetyczne metadane, sortowanie/filtry; testy), `thumbs.rs` (loader + pamięć podręczna miniaturek; test atlasu), `video.rs` (wątek odtwarzacza), `app.rs` (okno egui i skrypt benchmarków). Wątek UI nie wykonuje I/O ani dekodowania: miniaturki ładują **4 wątki robocze** z pliku atlasu na dysku (256 kafli 160×90 RGBA = 14,7 MB), z kolejką ≤ 512 (najstarsze żądanie odrzucane po przepełnieniu), kanałem wyników 64, **limitem pamięci tekstur w bajtach (32 MiB ≈ 582 miniatury)**, wywłaszczaniem LRU kafli niewidocznych, **limitem 8 wysłań tekstur na klatkę** i anulowaniem żądań niewidocznych (zbiór „chciane” sprawdzany przez wątek roboczy przy pobraniu żądania). Odtwarzacz (`playback_poc`: Media Foundation, tekstury GPU, `VideoPlayer::open_scaled`) działa na własnym wątku z jednym slotem „ostatnia klatka” dla UI; otwarcie, seek i dekodowanie nie blokują UI; błąd = komunikat. Siatka rysowana własnym malarzem wyłącznie dla widocznych wierszy (± 1), `ScrollArea::show_viewport`; karta: miniaturka, nazwa, gra, rozmiar, rozdzielczość/fps/kodek, czas, folder.

## 5. Kryteria i wyniki HUI-01…HUI-12

| ID | Zakres | Status | Skrót wyniku |
|---|---|---|---|
| HUI-01 | analiza kandydatów i zależności | **PASS** (analiza) | §3, ADR 0012; Slint/iced tylko z dokumentacji |
| HUI-02 | minimalne działające okno | **PASS** | DX12 / NVIDIA, wszystkie scenariusze zakończone, brak procesów nagrywania |
| HUI-03 | integracja tekstur dekodera i renderera | **PASS** z zastrzeżeniem: **nie zero-copy** (§9) | 1205/0 klatek GPU/pamięć systemowa; odczyt GPU→CPU + wysłanie CPU→GPU zmierzone |
| HUI-04 | rzeczywiste odtwarzanie 1080p60 | **PASS** | 1199/1200, 0 odrzuconych, UI p99 7,8 ms, V4 `3|VideoDecode` 17,4% |
| HUI-05 | seek i przełączanie | **PASS** | §9 |
| HUI-06 | biblioteka 100–1000 | **FAIL formalnie dla N=1000** (kryterium anulowania miniaturek, §8); przewijanie PASS | §6 |
| HUI-07 | biblioteka 5000–50 000 | **FAIL formalnie dla N=5000/10000/50000** (to samo kryterium); przewijanie, pamięć PASS | §6, §7 |
| HUI-08 | sortowanie, filtrowanie, wyszukiwanie | **PASS** | §7 |
| HUI-09 | miniaturki i ograniczony cache | **FAIL (oficjalny) / PASS (wariant wolnego I/O, gen. 2)** | §8 |
| HUI-10 | bezczynność, pauza, minimalizacja | **PASS** | §10 |
| HUI-11 | stabilność cyklu życia i błędy | **PASS** | §11 |
| HUI-12 | porównanie frameworków i rekomendacja | **Dokumentacja** (jeden framework zmierzony) | §12, ADR 0012 |
| DPI | ppp 1,0 / 1,5 / 2,0 | **PASS** | §11 |

## 6. Biblioteka od 100 do 50 000 klipów (przebieg official-h1)

Interwał klatek = czas między kolejnymi wywołaniami `ui` przy ciągłym przerysowywaniu (zawiera wyczekiwanie na vsync; okno 144 Hz → okres 6,94 ms). Przewijanie: ping-pong 3000 px/s, 8 s na przebieg; „zimny” = pusta pamięć podręczna miniaturek na starcie, „ciepły” = drugi przebieg.

| N | Generacja + sort + widok | Pierwsze karty | 90% miniaturek | Zimny: p50 / p95 / p99 / max (ms) | Ciepły: p50 / p95 / p99 / max (ms) | Czas UI p95 (ms) | Kart rysowanych p95 | Klik p50 / p95 / max (ms) |
|---|---|---|---|---|---|---|---|---|
| 100 | 0,1 / 0,0 ms | 14,5 ms | 28,1 ms | 6,9 / 7,6 / 7,9 / 14,2 | 6,9 / 7,5 / 7,8 / 13,8 | 0,50 | 28 | 6,8 / 7,3 / 7,7 |
| 1000 | 0,5 / 0,0 ms | 12,9 ms | 27,1 ms | 6,9 / 7,5 / 7,8 / 8,1 | 6,9 / 7,6 / 7,7 / 8,4 | 0,59 | 28 | 6,9 / 8,4 / 9,3 |
| 5000 | 4,7 / 0,2 ms | 15,2 ms | 28,2 ms | 6,9 / 7,5 / 7,8 / 8,8 | 6,9 / 7,5 / 7,7 / 13,6 | 0,62 | 28 | 6,9 / 7,9 / 7,9 |
| 10 000 | 5,1 / 0,5 ms | 12,7 ms | 25,9 ms | 6,9 / 7,5 / 7,8 / 10,1 | 6,9 / 7,6 / 7,8 / 8,1 | 0,59 | 28 | 6,8 / 7,8 / 7,9 |
| 50 000 | 26,3 / 2,4 ms | 10,0 ms | 22,9 ms | 6,9 / 7,5 / 7,8 / 10,1 | 6,9 / 7,6 / 7,8 / 8,3 | 0,62 | 28 | 7,1 / 7,4 / 7,4 |

Interwały > 33 ms: 0 na każdym przebiegu; > 100 ms: 0. **Zmienność między przebiegami** (2 dodatkowe przebiegi, ciepłe przewijanie): N=1000 p95/p99/max = 7,5/7,8/9,2 i 7,5/7,9/9,2; N=50 000 = 7,5/7,8/8,2 i 7,6/7,8/9,4 ms. Czas „opóźnienia reakcji na kliknięcie” to **czas od wstrzyknięcia kliknięcia do końca klatki UI, która je obsługuje** (strona CPU; **nie** opóźnienie wejścia→wyświetlenie w systemie operacyjnym, którego nie mierzono).

**Pamięć procesu** (migawki wewnętrzne, MiB; PRIVATE = pamięć prywatna, WS = working set; VRAM = zużycie GPU przez ten proces wg DXGI): po starcie ≈ 397 PRIVATE / 206 WS / 208 VRAM dedykowana; po przebiegu 100 klipów 527 / 309 / 245; po 1000: 567 / 343 / 253; po 5000: 572 / 349 / 253; po 10 000: 578 / 355 / 253; po 50 000: **611 / 389 / 253 (dedykowana), 168 (współdzielona)**. Przyrost od przebiegu 100 do 50 000 klipów: **84,2 MiB** (kryterium ≤ 150), czyli ok. 1,7 KiB/klip łącznie z wektorami widoku, nazwami i narzutem alokatora — brak obiektów graficznych na klip. Uchwyty 1078 → 1174. VRAM dedykowana **płaska** (252,7 MiB) od N=1000. **Absolutne wartości są duże:** ≈ 400 MiB PRIVATE zaraz po starcie (runtime graficzny DX12/wgpu + D3D11/Media Foundation) — **problem dla przyszłego trybu zasobnika (< 100 MB)**; zmierzono tu okno główne, nie zasobnik.

## 7. Operacje na metadanych (wątek UI; maksimum z 3 powtórzeń, ms)

| N | sort nazwa | sort data | sort rozmiar | sort czas | filtr gra | filtr min. rozmiar | szukaj „titan” | szukaj „2024-1” | szukaj bez trafień | szukaj+filtr |
|---|---|---|---|---|---|---|---|---|---|---|
| 1000 | 0,12 | 0,02 | 0,02 | 0,02 | 0,01 | 0,01 | 0,06 | 0,02 | 0,03 | 0,01 |
| 10 000 | 2,28 | 0,34 | 0,33 | 0,32 | 0,13 | 0,15 | 1,15 | 0,43 | 0,77 | 0,15 |
| 50 000 | 13,05 | 1,60 | 1,34 | 0,98 | 0,76 | 0,63 | 3,31 | 2,61 | 3,02 | 0,55 |

Wszystko mieści się w kryteriach (≤ 16 ms przy 1000; sort ≤ 100 ms i filtry/wyszukiwanie ≤ 50 ms przy 50 000). Sortowanie po nazwie 50 000 (13 ms) przekracza okres klatki 144 Hz (6,9 ms) — jedna klatka by się opóźniła; przewijanie w trakcie tej operacji nie było mierzone osobno. Zmiana filtrów podczas odtwarzania (co 500 ms przez 10 s): **0 interwałów > 100 ms**, interwał UI max 8,9 ms. Wyszukiwanie jest liniowe po wstępnie zmniejszonych literach (bez indeksu) — wystarcza do 50 000.

## 8. Miniaturki i pamięć podręczna (HUI-09)

- Zimny przebieg przewijania: załadowano **676 kafli** w 8 s (limit 32 MiB ≈ 582 miniatury; przy N ≥ 1000 pamięć podręczna **osiąga limit i nigdy go nie przekracza**: 32,0 MiB); wywłaszczono 118 (N=1000) … 2719 (N=50 000) tekstur. Wątków roboczych 4, kolejka ≤ 512 (przepełnień 0 w teście oficjalnym), wysłań tekstur ≤ 8/klatkę.
- **Test losowych skoków przewijania co klatkę (3 s):** załadowano 4658 / 9734 / 10 384 / 10 928 kafli, **anulowano 0**, `pending` na końcu ≤ 28. **Kryterium „anulowano > 0” nie zostało spełnione** (FAIL dla N ≥ 1000): loader czyta z pamięci podręcznej systemu (≈ 0,1 ms/kafel), więc prawie każde żądanie kończy się, zanim stanie się nieaktualne — **test nie wywołał mechanizmu**, a nie dowodzi, że działa.
- **Wariant gen. 2 (`official-h2`, opóźnienie 8 ms na kafel, rejestrowany po przebiegu oficjalnym):** N=1000: **anulowano 3820**, załadowano 860, `pending` 28, UI p95/p99/max 7,5/7,8/8,3 ms; N=50 000: anulowano 1524, załadowano 1436, odrzucono z pełnej kolejki 7480 (najstarsze), UI 7,6/7,7/9,0 ms; zimne przewijanie: UI p95/p99 7,5–7,6/7,9 ms, 0 interwałów > 100 ms, pamięć podręczna 32,0 MiB. **Wolne I/O nie spowalnia UI** (I/O tylko na wątkach roboczych) — **PASS**.
- Zimny vs ciepły: dla N=100 cała kolekcja mieści się w pamięci podręcznej (100 tekstur, 5,5 MiB, 0 wywłaszczeń); dla N ≥ 1000 „ciepły” przebieg nadal ładuje (przewijanie 20 wierszy/s ≫ pojemność), więc różnica między zimnym a ciepłym jest w interwałach klatek zaniedbywalna (p95 7,5 vs 7,5–7,6 ms).

## 9. Rzeczywiste odtwarzanie w oknie (HUI-03/04/05)

**Ścieżka klatki (zmierzone, nie zero-copy):** `IMFDXGIBuffer` (tekstura GPU dekodera, 1205 klatek GPU / 0 w pamięci systemowej) → procesor wideo D3D11 (GPU: NV12 → R8G8B8A8, skalowanie 1920×1080 → 960×540) → `CopyResource` do tekstury staging + `Map` (**odczyt GPU→CPU**, 2 MB/klatkę) → pojedynczy slot (bufor wraca do puli) → wątek UI: `ColorImage` + `TextureHandle::set` (**wysłanie CPU→GPU**) → rysowanie egui (wgpu DX12). Rozdzielone etapy (20 s, 1199 klatek): dekodowanie/konwersja na GPU → gotowość tekstury (odczyt) 1,10 ms średnio / 1,78 p95 / 2,83 max → przekazanie do renderera (wysłanie) 0,80 / 1,12 / 1,69 ms → **gotowość → wysłanie p95 6,68 ms** (zawiera oczekiwanie na następną klatkę UI, okres 6,94 ms) → wywołanie prezentacji egui/wgpu (`present`) — **fizyczne wyświetlenie nie jest mierzone** (brak PresentMon/fotodiody). Brak nadpisań slotu (0): UI nadąża.

| Wskaźnik | Wynik |
|---|---|
| Klatki dostarczone do tekstury UI / oczekiwane (20 s) | 1199 / 1200 (59,95 fps), odrzucone późne 0 |
| Interwał UI p50 / p95 / p99 / max | 6,93 / 7,50 / 7,82 / 8,90 ms; > 33 ms: 0 |
| Czas wywołania `ui` średnio / p95 / max | 0,77 / 1,68 / 5,97 ms |
| Silniki GPU NVIDIA (średnia podczas przebiegu wideo) | `3|VideoDecode` 17,4%, `5|Copy` 14,7%, `0|3D` 4,9%, `9|Graphics_1` 5,9% |
| CPU procesu / working set max / private max / uchwyty max | 0,81% maszyny (max 1,82%) / 395 MB / 656 MB / 1196 |
| Otwarcie klipu → pierwsza klatka w UI | 139 ms (pierwsze), 88 ms (ponowne) |
| Dokładny seek (20, losowe, kontrola paskiem numeru klatki) | mediana **69 ms**, p95 110, max 138 ms; **0 błędnych klatek** |
| Seek do klatki kluczowej (20) | mediana 21, p95 27 ms |
| Przełączanie klipów (10) | mediana 83, p95 126 ms |
| Wznowienie po pauzie → 3 klatki w UI | mediana 57 ms (zawiera 2 okresy klatki wideo) |
| Zmiana rozmiaru okna podczas odtwarzania (4 rozmiary × 1,5 s) | interwał p99 13,6 ms, max 22,6 ms, 0 > 100 ms |
| Minimalizacja 2,5 s → przywrócenie | 1 klatka UI i 1 klatka wideo podczas minimalizacji; przywrócenie → 5 klatek 86 ms |

**Zastrzeżenia:** (1) zegar prezentacji = zegar systemowy wątku odtwarzacza, **bez zegara audio** (mikser bez urządzenia; synchronizacja A/V NOT RUN); (2) preview 960×540, nie natywne 1080p — pełny rozmiar zwiększyłby odczyt 4× (≈ 8 MB/klatkę); (3) `ready → uploaded` obejmuje oczekiwanie na vsync, nie jest kosztem pracy; (4) panel na iGPU AMD: silnik `Copy` NVIDIA ≈ 15% to koszt prezentacji między adapterami, nie koszt naszej ścieżki; (5) **zero-copy (współdzielona tekstura D3D11 → wgpu DX12 przez uchwyt NT i fence) nie został spróbowany** — wymaga użycia `unsafe` (`as_hal`) i synchronizacji D3D11↔D3D12; fakty ułatwiające: w grafie jest jedna wersja `windows` 0.62.2, więc typy COM są wspólne z `wgpu-hal`.

## 10. Bezczynność (HUI-10; okno zliczania 10 s po stabilizacji 1,5 s)

| Stan | Klatki w oknie (bez zdarzeń wejścia) | Klatki w stabilizacji | CPU procesu (harness, % maszyny) |
|---|---|---|---|
| biblioteka otwarta, bez wideo | **1** (1) — wybudzenie na końcu okna | 9 | 0% |
| klip otwarty, pauza | **1** (1) | 2 | 0% |
| okno zminimalizowane, klip w pauzie | **3** (3: przy minimalizacji 2 i 16 ms + wybudzenie) | 1 | 0,0145% |
| klip zamknięty | **1** (1) | 5 | 0% |

Całość przebiegu bezczynności: CPU średnio 0,007% (max 0,13%), working set max 340 MB, private max 577 MB, uchwyty max 1173 — cel „< 1% CPU” spełniony z dużym zapasem; **cel < 100 MB RAM dla zasobnika nie jest osiągnięty ani nie był bramką** (okno główne ≈ 340 MB WS / ≈ 530–580 MiB private). Egui renderuje na żądanie (jedyne klatki w oknie ustalonym to nasze zaplanowane wybudzenie). Wcześniejszy shakedown wykazał **artefakty własnego pomiaru** (cykliczne wybudzenia co 500 ms generujące klatki; brak okresu stabilizacji) — poprawione przed przebiegiem oficjalnym (§13). **Zminimalizowane okno nie jest rysowane i `ui` nie jest wywoływane** — to korzystne dla bezczynności, ale oznacza, że zadania zależne od klatek UI muszą mieć własny zegar (automat benchmarku zawiesił się przy pierwszej próbie, dopóki przywracania nie zlecono wątkowi pomocniczemu).

## 11. Stabilność, błędy, DPI (HUI-11)

- **Uszkodzone pliki** (odpowiedź = komunikat w UI lub otwarty klip): brak pliku 7 ms, pusty 7, śmieciowy 7, obcięty 8 ms (odrzucone przez `container::quick_check` — [P01-G §17.7](PHASE_01_P01_G_PLAYBACK.md#177-regresja-na-tym-buildzie-budżet-identyfikowalność), L-41), **uszkodzony w środku otwiera się (106 ms)**, **HEVC niedekodowalne przez Media Foundation → komunikat „SetCurrentMediaType(NV12)… 0xC00D5212” po 77 ms**, dobry plik po błędach otwiera się (77 ms); **UI nie zablokował się** (max interwał 14,3 ms, 0 interwałów > 100 ms).
- **20 cykli otwórz/zamknij** dobrego klipu: 20/20 do pierwszej klatki (p50/p95/max 98/105/105 ms), uchwyty 1177 → 1125, pamięć prywatna 569,8 → 567,0 MiB, UI max interwał 8,6 ms.
- **DPI (pixels-per-point 1,0 / 1,5 / 2,0; ustawienie Windows nie zmieniane):** ciepłe przewijanie N=1000 p95/p99 7,6/7,8 | 7,6/7,8 | 7,5/7,7 ms; kart rysowanych 48 / 18 / 5 (p95); wideo 1199–1200 klatek, UI p99 ≤ 7,9 ms. Uwaga: argument `--play-secs 10` w skrypcie DPI został zignorowany (parser bierze pierwsze wystąpienie), więc wideo grało 20 s (1199–1200 z 1200), a kryterium ≥ 594 z 600 było trywialne — liczby poprawne, kryterium słabsze, niż zakładano. Rzeczywiste ustawienie systemowe (skala 125%) w przebiegach domyślnych.
- **Dostępność:** feature `accesskit` włączony (UI Automation); **nie sprawdzano** czytnika ekranu ani nawigacji klawiaturą poza testami skryptowymi.

## 12. Porównanie frameworków i rekomendacja (HUI-12; szczegóły: [ADR 0012](../adr/0012-ui-framework-egui.md))

Zmierzony jest wyłącznie egui/eframe. Wnioski o Slint i iced pochodzą z dokumentacji i metadanych crate'ów, **nie z pomiarów** (Slint: licencja royalty-free nieprzeczytana, brak zgody na instalację; iced: „experimental”, wersja z grudnia 2025). Rekomendacja ADR (propozycja): **egui/eframe 0.37.x + wgpu jako podstawa dalszych prac nad biblioteką i odtwarzaczem**, pod warunkami: (1) PoC importu współdzielonej tekstury D3D11 do wgpu (usunięcie odczytu GPU→CPU) lub uzasadnienie pozostania przy ścieżce z kopią (koszt 1,9 ms/klatkę przy podglądzie 960×540); (2) analiza pamięci prywatnej procesu (≈ 400 MiB po starcie) i ocena, czy tryb zasobnika ma być osobnym procesem bez grafiki; (3) własna oś czasu edytora (egui nie ma jej — rysowanie własne, jak tu); (4) ocena immediate-mode vs retained dla złożonego edytora; (5) przegląd dostępności (AccessKit) i IME/polskich znaków (czcionka systemowa zadziałała dla znaków polskich w etykietach); (6) polityka licencji czcionek przy dystrybucji.

## 13. Defekty narzędzi, korekty kryteriów i incydenty (zgłoszone)

1. **Zawieszenie automatu przy minimalizacji** (pierwsza próba wideo, 200 s): `eframe` nie wywołuje `ui` dla zminimalizowanego okna, więc moje przywracanie w `ui` nigdy się nie wykonało. Naprawa: wątek pomocniczy `restore_later`; dodany limit 90 s na krok i zapis wyników częściowych.
2. **Artefakty pomiaru bezczynności** (shakedown): cykliczne wybudzenia co 500 ms i brak okresu stabilizacji zawyżały liczbę klatek (7–14 na 3 s); naprawione (jedno wybudzenie, stabilizacja 1,5 s), a kryterium dopisano przed przebiegiem oficjalnym.
3. **Baza pamięci HUI-07:** pierwotnie „przed 100 klipami” (zawiera ~400 MiB jednorazowej inicjalizacji grafiki); poprawiono na „po pierwszym przebiegu (100 klipów)” **przed przebiegiem oficjalnym** (shakedown); wartości bezwzględne raportowane.
4. **Kryterium anulowania miniaturek** (HUI-09) niezaliczone w przebiegu oficjalnym (zbyt szybki loader); dopisano wariant z wolnym I/O jako **generację 2 PO przebiegu oficjalnym**, oba wyniki zachowane (§8).
5. Argument `--play-secs` w przebiegach DPI zignorowany (§11).
6. W `app.rs` zakłada się 60 fps do wyliczenia celów seeku (plik testowy 60 fps; dla innych plików wymaga odczytu fps).

## 14. Czego NIE zmierzono / ograniczenia

- Fizyczne wyświetlenie klatek (PresentMon/fotodioda/DWM) oraz rzeczywiste opóźnienie wejścia → wyświetlenie: **NOT RUN**; interwał UI jest ograniczony odświeżaniem 144 Hz — nie wyznacza „jakości” poniżej 6,9 ms.
- Zero-copy tekstury D3D11 → wgpu: **NOT RUN** (ścieżka z kopią zmierzona).
- Porównanie z Slint i iced: **tylko analiza**.
- Audio fizyczne i zegar audio; HDR; wiele monitorów; zmiana DPI systemowego; czytnik ekranu; testy wielogodzinne (najdłuższy przebieg: 97 s biblioteki, 20 s odtwarzania).
- Rzeczywiste miniaturki wyciągane z plików (tu: atlas 256 kafli) i prawdziwy skaner/SQLite — poza zakresem (zadanie §15).
- Jedna maszyna, n = 1 przebieg oficjalny (+2 dodatkowe dla wariancji przewijania), syntetyczne dane; wyniki nie obejmują gier ani innej konfiguracji GPU.

## 15. Dowody i polecenia

`perf-results/task008/p01h/official-h1/results-official-h1.json` (+ `lib.json`, `video.json`, `idle.json`, `stab.json`, `dpi-*.json`, `repeat-*.json`, katalogi `harness-*`), `official-h2/results-official-h2.json` (wolne I/O), `p01h-mini/` i `ui/` (shakedowny — nie wyniki), manifesty `manifest-b.json`, `manifest-b2.json`, dzienniki `budget-ledger-official-h1.csv`, `-h2.csv`, `budget-ledger-manual.csv`. Polecenia: `pwsh -NoProfile -File scripts\run-p01h.ps1 -RunId official-h1 -ManifestPath perf-results/task008/manifest-b.json` → exit 1 (HUI-06/07 `fling_no_cancel`); `… -RunId official-h2 -ManifestPath perf-results/task008/manifest-b2.json -Parts slow` → exit 0; `target\release\mf-ui.exe --bench lib,video,idle,stab …` (z `WGPU_BACKEND=dx12`, `WGPU_POWER_PREF=high`).

## 16. Rekomendacje i następny krok (do decyzji koordynatora)

1. Zatwierdzić albo zmienić ADR 0012 (egui/eframe jako kandydat; nie ostateczny wybór).
2. Zdecydować o PoC **zero-copy** (import współdzielonej tekstury D3D11, `unsafe`/ADR) vs pozostaniu przy kopii 1,9 ms/klatkę dla podglądu — zależy od docelowego rozmiaru podglądu i trybu zasobnika.
3. Zdecydować o osobnym procesie (bez grafiki) dla zasobnika/nagrywania, skoro okno główne ma ≈ 530–660 MiB prywatnej pamięci.
4. Dalej wg priorytetu właściciela: produkcyjna biblioteka (SQLite, skaner, miniaturki z plików) i odtwarzacz z oknem — **osobne zadanie**; P01-H nie należy rozszerzać.
5. **Commit P01-H wymaga osobnej zgody; commit P01-G (jeśli zatwierdzony) powinien objąć kod z manifestu `manifest-a.json` bez zmian P01-H w `playback-poc`** — procedura rozdzielenia w [HANDOFF](../HANDOFF.md).

## Uzupełnienie akceptacyjne i zakres commita (Task 009, 2026-12-02)

**Decyzja koordynatora (Task 009 §3):** P01-H jest zaakceptowane jako **ograniczony baseline badawczy** interfejsu i wirtualizacji. Nie jest to dowód wydajności produkcyjnej biblioteki. Historyczne FAIL **pozostają** w rejestrach i nie zostały zmienione na PASS.

- **HUI-06/07/09 zachowują historyczne FAIL.**
- Wariant symulowanego wolnego I/O potwierdza działanie anulowania **w zbadanym zakresie**. Nie wymagano rzeczywistego anulowania w przebiegu, w którym wszystkie zadania zdążyły się zakończyć. Przyszłe testy mają deterministycznie wymuszać anulowanie i sprawdzać brak nieaktualnych wyników.
- 50 000 syntetycznych wpisów i 28 renderowanych kart to zaakceptowany wynik **badawczy**, nie dowód wydajności produkcyjnej biblioteki.
- Podgląd wideo był skalowany do 960×540: **nie** deklarujemy odtwarzania w pełnej rozdzielczości prezentacji 1080p.
- Pamięć 400–660 MiB prywatnej pamięci procesu pozostaje istotnym ryzykiem optymalizacyjnym (Task 009 część C: inwentaryzacja kosztów).
- DPI, rzeczywiste miniaturki i fizyczna prezentacja wymagają dalszych kontroli.

**Zakres commita P01-H:** `poc/ui-poc`, `scripts/run-p01h.ps1`, ADR 0012, ten raport, rozszerzenia `Presenter`/`VideoPlayer` w `playback-poc` (`new_scaled`, `read_back`, `open_scaled`), członek workspace i wpisy `Cargo.lock`/`deny.toml` dla egui/eframe oraz dokumentacja współdzielona obu zakresów Task 008 (nie udało się rozdzielić hunków dokumentów mieszających G i H bez ryzyka niespójności, dlatego trafiła do tego commita w całości). Pomiary P01-H dotyczą buildu opisanego manifestem `perf-results/task008/manifest-b*.json`; kod `ui-poc` nie był zmieniany po pomiarach, natomiast `sink.rs` i `player.rs` w tym commicie różnią się od wersji w commicie P01-G wyłącznie dodatkami P01-H.
