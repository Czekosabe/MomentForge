# PHASE 01 / P01-0 — Rust Toolchain and Measurement Harness (raport)

**Data:** 2026-11-30 · **Wykonawca:** Claude Code (Task 002) · **Zakres:** wyłącznie P01-0. P01-A i dalsze PoC **nie zostały rozpoczęte**. Phase 01 jako całość **nie jest ukończona**. Poprzednia faza: [PHASE_00_FOUNDATION.md](PHASE_00_FOUNDATION.md#zamknięcie-phase-00) (zamknięta w tym samym zadaniu).

> Kod w `poc/` jest **eksperymentalny** — nie jest pierwszą wersją MomentForge. Wyniki harnessu dotyczą *procesów testowych* (`mf-target`) i **nie mogą być przypisywane przyszłej aplikacji**.

## 1. Środowisko Rust

| Element | Stan (zweryfikowane 2026-11-30) |
|---|---|
| Zgoda | Wyraźna zgoda właściciela udzielona w sesji (zakres: rustup z oficjalnego `https://win.rustup.rs/x86_64`; toolchain `stable-x86_64-pc-windows-msvc`, profil minimal + rustfmt + clippy; zapis do `%USERPROFILE%\.cargo` i `%USERPROFILE%\.rustup`; **bez zmiany PATH**; bez admina; bez instalacji VS/SDK) — decyzja D-010 w [DECISIONS.md](../DECISIONS.md) |
| Instalator | `rustup-init 1.29.3` (edbc831ce 2026-11-02), 12 839 424 B; SHA-256 `38027d51…c7db` **zgodny** z opublikowanym `…/rustup-init.exe.sha256` (static.rust-lang.org); **niepodpisany** Authenticode (zgodnie z ostrzeżeniem Microsoftu); flagi `-y --default-toolchain none --profile minimal --no-modify-path` potwierdzone przez `--help` przed użyciem; ustawiono `RUSTUP_INIT_SKIP_MSVC_CHECK=1`, aby instalator nie próbował sam instalować Visual Studio |
| Toolchain | `rustc 1.100.1 (20ddd0171 2026-11-25)`, LLVM 23.1.5, host `x86_64-pc-windows-msvc` · `cargo 1.100.1 (3acc79c0c 2026-11-05)` · `clippy 0.1.100` · `rustfmt 1.11.0-stable` · zainstalowany target: `x86_64-pc-windows-msvc` |
| Konfiguracja | `rust-toolchain.toml` w korzeniu repo: `channel = "1.100.1"`, `profile = "minimal"`, komponenty `rustfmt`, `clippy`, target `x86_64-pc-windows-msvc` — **dokładna wersja, nie kanał**. Rustup sam ustawił `stable` jako domyślny; cofnięto to oficjalnym `rustup default none` i odinstalowano duplikat `stable`. Poza projektem `rustc` odmawia pracy („no default is configured”). Bramka Q-00 sprawdza zgodność aktywnego kompilatora z przypiętą wersją |
| PATH | użytkownika i systemu **niezmieniony**; sesyjnie `. .\scripts\env.ps1` dodaje `%USERPROFILE%\.cargo\bin` |
| Linker | MSVC `link.exe` **14.29.30158.0** (`C:\Program Files (x86)\Microsoft Visual Studio\2019\Community\VC\Tools\MSVC\14.29.30133\bin\HostX64\x64\link.exe`, wskazany przez `rustc --print=link-args`) — istniejące VS 2019 wystarczyło, **nic nie dobierano** |
| Windows SDK | `10.0.19041.0` — jedyny zainstalowany; wersja użyta przez linker to **wniosek** (linkowanie powiodło się, a alternatyw brak), nie zapis z logu linkera (`/VERBOSE:LIB` nie wypisuje przy sukcesie w trybie cargo) |
| Smoke test | kompilacja, linkowanie, uruchomienie binarium x64, odczyt nagłówka PE (Machine `0x8664`), propagacja kodów wyjścia 0/7/255 i błędów użycia 64 — debug i release: PASS |
| Problemy | brak błędów linkowania; jedyna niespodzianka: rustup bez ostrzeżenia ustawił domyślny toolchain (naprawione); `cargo` nie wypisuje szczegółów linkera przy sukcesie |

Zmiany poza katalogiem projektu (wyłącznie z zatwierdzonej instalacji): `%USERPROFILE%\.cargo` (binaria rustup/cargo, cache rejestru crates.io z `windows-sys`, `windows-link`) i `%USERPROFILE%\.rustup` (toolchain 1.100.1 + `settings.toml`). Pliki robocze sesji (pobrany instalator) trzymano w katalogu roboczym sesji, nie w repozytorium.

## 2. Workspace

```text
Cargo.toml                      workspace (resolver 3, edition 2024, rust-version 1.100, publish = false, bez pola license)
Cargo.lock                      śledzony (aplikacja, nie biblioteka)
rust-toolchain.toml  clippy.toml
poc/                            EKSPERYMENTY — oddzielone od przyszłego kodu produkcyjnego (kontrola DOC-06)
├── toolchain-smoke/            lib + bin + testy: dowód kompilacji/linkowania/x64/kodów wyjścia; #![forbid(unsafe_code)]
└── measurement-harness/        lib `mf_harness` + 2 binaria:
    ├── src/{json,csvio,stats}.rs       czysty bezpieczny kod (JSON writer, CSV, statystyki i trendy)
    ├── src/win.rs  src/gpu.rs          JEDYNE moduły z unsafe (Win32, PDH)
    ├── src/{sampler,cli,scenarios}.rs  pętla próbkowania, CLI, procesy testowe
    ├── src/bin/mf-harness.rs           narzędzie pomiarowe
    ├── src/bin/mf-target.rs            kontrolowany proces testowy
    └── tests/e2e.rs                    testy end-to-end na prawdziwych binariach
scripts/  env.ps1  check-docs.ps1  quality.ps1  run-p010-measurements.ps1  test-gates.ps1
```

Decyzja o podziale: dwa crate'y PoC w jednym workspace (bez pustych crate'ów na przyszłe moduły). `mf-target` i `mf-harness` są w **jednym pakiecie**, bo testy integracyjne Cargo mogą uruchamiać tylko binaria własnego pakietu (`CARGO_BIN_EXE_*`).

**Zależności** (pełny rejestr z licencjami: [DEPENDENCIES.md](../DEPENDENCIES.md)): `windows-sys 0.61.2` (MIT OR Apache-2.0) — surowe wiązania Win32 dla harnessu — oraz przechodnia `windows-link 0.2.1`. Nic więcej: brak `clap`, `serde`, bibliotek statystycznych, frameworków UI ani multimedialnych (JSON, CSV i parsowanie argumentów napisano ręcznie na ~300 linii). **Unsafe/FFI:** wyłącznie `win.rs` i `gpu.rs` (38 miejsc), każde z komentarzem `SAFETY:`, w [UNSAFE_INVENTORY.md](../UNSAFE_INVENTORY.md); reszta kodu ma `forbid/deny(unsafe_code)`; Clippy wymusza `undocumented_unsafe_blocks`; kontrola Q-11.

## 3. Measurement harness (`mf-harness`)

**Architektura.** `run -- <program>`: harness tworzy *job object* z `KILL_ON_JOB_CLOSE`, uruchamia proces testowy, przypisuje go do jobu (monitorowanie całego drzewa) i próbkuje w stałym rytmie bez dryfu (deadline = start + n·interwał; spóźnione tiki są pomijane, nie nadrabiane). `monitor --pid` dołącza do istniejącego procesu **testowego** (uchwyt blokuje ponowne użycie PID; tożsamość = PID + czas utworzenia + nazwa pliku exe bez ścieżki). Wyniki zapisują się **przyrostowo** do `samples.csv` (flush po każdej próbce; limit 16 MiB i 20 000 próbek w pamięci, konfigurowalne), a na końcu `summary.json` (statystyki, trendy, koszt własny, dostępność metryk). Obsługa: anulowanie (Ctrl+C lub `--cancel-file`), limit czasu (≤ 1200 s bez `--allow-long`), sprzątanie (`clean` usuwa tylko pliki z manifestu przebiegu; job zabija drzewo także przy awarii harnessu). Podkomendy: `run`, `monitor`, `analyze`, `gpu-probe`, `bench`, `clean`, `version`. Kody wyjścia: 0 ok · 2 użycie · 3 cel · 4 wyjście · 5 GPU niedostępne · 10 anulowano · 20 wzrost (`analyze --fail-on-growth`).

**Dostępność metryk (stan faktyczny).**

| Metryka | Źródło | Status |
|---|---|---|
| Czas monotoniczny, czas trwania | `Instant` (QPC) | **dostępna** |
| PID i tożsamość procesu | `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW` (tylko nazwa pliku) | **dostępna** |
| Private bytes / working set / peak working set | `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX`) | **dostępna** (przy braku `PROCESS_VM_READ` oznaczana `NA` z powodem) |
| CPU time, CPU % (na rdzeń i znormalizowane przez 12 logicznych CPU) | `GetProcessTimes`; różnica / czas ścienny | **dostępna** (pierwsza próbka `NA` — brak różnicy) |
| Uchwyty | `GetProcessHandleCount` | **dostępna** |
| Wątki | `NtQuerySystemInformation(SystemProcessInformation)` (poprzednio Toolhelp — zob. §6) | **dostępna** (API ntdll — Microsoft zastrzega, że może się zmienić; błąd = `NA`) |
| Operacje i bajty I/O | `GetProcessIoCounters` | **dostępna** |
| Wolne miejsce na dysku | `GetDiskFreeSpaceExW` (wolumin katalogu wyników) | **dostępna** |
| Drzewo procesów | job object: lista PID (≤ 64), sumy private/WS/uchwytów/wątków, CPU z księgowości jobu (także zakończone procesy) | **dostępna** (ograniczenie: dziecko mogące się zrodzić przed przypisaniem do jobu nie jest łapane) |
| GPU: dedykowana i współdzielona pamięć per proces, silniki per proces | PDH „GPU Process Memory”, „GPU Engine” (`PdhAddEnglishCounterW`, filtr `pid_<PID>_`, osobno per adapter LUID) | **dostępna dla procesów z instancją GPU** — zweryfikowano odczyt (`gpu-probe`, `dwm.exe`: 46 wierszy silników, 4 pamięci, 2 adaptery) — zob. §7; **ścieżka zapisu `gpu.csv` z prawdziwymi danymi nie została przećwiczona na własnym procesie testowym** (patrz ograniczenia) |
| GPU: „Video Encode/Decode per proces” | j.w. | **niejednoznaczne**: nazwy typów silników zależą od producenta (NVIDIA `VideoEncode`/`VideoDecode`, AMD `Video Codec 0`/`Video Decode 1`); harness zapisuje surowy `engtype`, bez mapowania — potwierdzenie V4 dopiero w P01-D |

Niedostępny licznik jest zapisywany jako `NA`/`null`, **nigdy jako zero**; proces bez instancji GPU = `NO_INSTANCE`, a nie 0. Wartości całych adapterów (`GPU Adapter Memory`) nie są przypisywane procesom.

**Detekcja trendów** — metoda i zarejestrowane progi: [PERFORMANCE.md §5.1](../PERFORMANCE.md#51-implementacja-metodologii-w-p01-0-zarejestrowane-parametry). Format wyników: `samples.csv` (31 kolumn, `NA` dla braków, nagłówek z nazwami), `meta.json` (narzędzie, wersja, build, `os_version`, CPU, konfiguracja, cel), `summary.json`; surowe dane w `perf-results/` (ignorowane przez Git; ~690 KiB po wszystkich przebiegach), a konfiguracje i kryteria są w wersjonowanych skryptach.

## 4. Kryteria ustalone PRZED pomiarami

Zapisane w nagłówku `scripts/run-p010-measurements.ps1` (hash skryptu zapisany w każdym `results*.json`): H01 stabilny 64 MiB / 240 s → wszystkie trendy `STABLE`, mediana 60–90 MiB, ≥ 230 próbek · H02 wyciek 1 MiB/min / 600 s → `GROWING`, nachylenie 0,7–1,3 MiB/min, uchwyty `STABLE` · H03 rampa 60 s do 64 MiB / 300 s → bez wyłączania rozgrzewki `WARMUP_THEN_STABLE`, z wyłączeniem 60 s `STABLE` · H04 cykl alokacja/zwolnienie 32 MiB / 240 s → nie `GROWING`, oscylacja ≥ 16 MiB (inaczej `BLOCKED`) · H05 +20 uchwytów/min do 128 / 300 s → uchwyty `GROWING` z nachyleniem 14–26/min, pamięć nie `GROWING`, brak procesów po teście · H10 narzut: przy 1000 ms CPU < 1% rdzenia, WS < 20 MiB, p95 kosztu próbki < 5 ms, p95 błędu interwału < 20 ms; przy 100 ms CPU < 5% rdzenia · GPU/GPUPROBE: odczyt liczników per PID. Ponadto (H09) oczekiwania testów jednostkowych ustalone w kodzie testów przed ich pierwszym uruchomieniem — z jedną **jawną korektą projektu przed uruchomieniem** (porównanie median głowy/ogona zastąpiono dolną obwiednią, bo mediana myliła cykl piłokształtny z rozgrzewaniem; zmiana wykonana po napisaniu testu, a przed jego pierwszym uruchomieniem).

## 5. Wyniki testów H01–H10

Platforma: Windows 11 Pro ([R-19](../KNOWN_ISSUES.md#rejestr-ryzyk-i-niewiadomych)), Ryzen 5 5600H, plan zasilania Ultimate Performance, procesy SteelSeries uruchomione (nie zamykano ich — odnotowano), binaria **release**. Dowody: `perf-results/p010/<przebieg>/` (`samples.csv`, `meta.json`, `summary.json`) i `perf-results/p010/results*.json` — **lokalne, poza Git**; odtworzenie: `pwsh -File scripts/run-p010-measurements.ps1`.

| Test | Kryterium | Czas pomiaru | Oczekiwane | Rzeczywiste | Status | Dowód |
|---|---|---|---|---|---|---|
| **H01** stabilny proces | private/handles/threads `STABLE`; mediana 60–90 MiB; ≥ 230 próbek | 240 s (239 s zmierzone), 240 próbek | `STABLE`×3 | private `STABLE` (nachylenie ogona 0,000 MiB/min), handles `STABLE`, threads `STABLE`, mediana 64,7 MiB | **PASS** (przebieg 1) | `h01-1796037677-1468` |
| H01 powtórzony na buildzie z `NtQuerySystemInformation` | j.w. | 240 s, 240 próbek | j.w. | private `STABLE` (nachylenie ogona 0 MiB/min), handles `STABLE`, **threads `STABLE`**, mediana 64,7 MiB | **PASS** | `h01-1796040108-10000`, `results-run2-h01.json` |
| **H02** wzrost ~1 MiB/min | `GROWING`, nachylenie 0,7–1,3 MiB/min, uchwyty `STABLE` | 600 s, 600 próbek | `GROWING` ≈ 1,0 MiB/min | `GROWING`, **1,004 MiB/min** (z = 24,5), uchwyty `STABLE` | **PASS** | `h02-1796037917-20344` |
| **H03** rozgrzewanie cache | bez wyłączenia rozgrzewki `WARMUP_THEN_STABLE`; z 60 s `STABLE` | 300 s | `WARMUP_THEN_STABLE` / `STABLE` | `WARMUP_THEN_STABLE` / `STABLE`; nachylenie ogona 0,000 MiB/min | **PASS** | `h03-1796038517-20872` |
| **H04** cykliczna alokacja/zwolnienie | nie `GROWING`; oscylacja ≥ 16 MiB | 240 s | `STABLE` | `STABLE`; amplituda 32,2 MiB (0,6–32,7 MiB) → **alokator zwracał pamięć systemowi**, oscylacja faktycznie wystąpiła; nachylenie 0,000 MiB/min | **PASS** | `h04-1796038817-12816` |
| **H05** wzrost uchwytów | uchwyty `GROWING`, 14–26/min; pamięć nie `GROWING`; brak procesu po teście | 300 s | `GROWING` ≈ 20/min | `GROWING`, **20,00/min** (z = 17), 63 → 162 uchwytów, pamięć `STABLE`, brak procesu `mf-target` po teście (uchwyty zwolnione przez `Drop`) | **PASS** | `h05-1796039057-14988` |
| **H06** zakończenie normalne/nieoczekiwane | wynik zachowany, kod wyjścia zapisany, brak procesu | ~4 s | zachowanie próbek, kod ≠ 0 dla awarii | `h06_normal_exit…` i `h06_unexpected_termination…` w `tests/e2e.rs`: `ended_reason=target_exited`, kod 0 / kod awarii zapisany, ≥ 3 próbki zachowane, proces nieżywy | **PASS** | `cargo test` (Q-07) |
| **H07** błędne wejścia | brak paniki; właściwy kod wyjścia; brak śmieci | ~4 s | kody 2/3/4, brak katalogów wyjściowych po odrzuceniu | nieistniejący PID i PID 0 → 3; interwał 0/10/„abc”, czas 0/5000, ujemna rozgrzewka, zła etykieta → 2; niezapisywalne wyjście → 4 (plik istniejący nietknięty); chroniony `csrss.exe` → 0 lub 3 bez paniki; niedostępne dane GPU → `NO_INSTANCE`, `gpu.csv` tylko nagłówek; test wykrył i pomógł naprawić **defekt** (pusty katalog wyników po błędnym PID) | **PASS** | `cargo test` |
| **H08** anulowanie | zatrzymanie ≤ 10 s, kod 10, dane zapisane, brak procesu | ~3 s | kod 10 | `ended_reason=cancelled`, ≥ 5 próbek, proces celu zakończony (job) | **PASS** | `cargo test` |
| **H09** poprawność statystyk | tolerancje zdefiniowane w testach | < 1 s | 11 przypadków syntetycznych | płaski+szum `STABLE`; 1 MiB/min `GROWING` z nachyleniem 0,8–1,2; rampa→plateau `WARMUP_THEN_STABLE`/`STABLE`; outliery `STABLE`; braki i nieregularne odstępy `GROWING` (1,6–2,4 MiB/min); za krótkie dane `INSUFFICIENT_DATA`; liczniki schodkowe; cykl piłokształtny `STABLE`; wzrost poniżej progu `STABLE` (jawne ograniczenie) | **PASS** | `cargo test` |
| **H10** narzut — przebieg 1 | 1000 ms: CPU < 1% rdzenia, WS < 20 MiB, p95 kosztu < 5 ms, p95 błędu interwału < 20 ms | 180 s | w budżecie | CPU 0,154% rdzenia, WS 4,9 MiB, błąd interwału p95 0,39 ms, **koszt próbki p95 10,6 ms (średnio 8,2 ms)** | **FAIL** (koszt próbki) | `results-run1.json` |
| H10 — przebieg 1, 100 ms | CPU < 5% rdzenia | 60 s | w budżecie | CPU 1,65% rdzenia, WS 5,3 MiB, koszt p95 10,1 ms | PASS | `results-run1.json` |
| **H10** narzut — przebieg 2 (po poprawce) | j.w. (kryteria **niezmienione**) | 180 s | w budżecie | CPU **0,126%** rdzenia (pomiar zewnętrzny; własny 0,139%), WS 5,9 MiB, błąd interwału p95 0,33 ms, **koszt p95 4,89 ms**, 159 B/próbkę | **PASS** (margines 0,1 ms — marginalnie) | `results-run2-h10.json` |
| H10 — przebieg 2, 100 ms | CPU < 5% rdzenia | 60 s | w budżecie | CPU 0,383% rdzenia, WS 6,5 MiB, koszt p95 5,10 ms | PASS | `results-run2-h10.json` |

Łączny czas aktywnych pomiarów P01-0: **ok. 40 min** (przebieg 1: 32,1 min; przebieg 2 H10+GPUPROBE: 4,0 min; powtórzenie H01: 4,0 min; krótkie testy e2e i bench: ~1 min) — w limicie 60 min; żaden pojedynczy scenariusz nie przekroczył 20 min (najdłuższy: H02, 10 min).

## 6. Narzut harnessu (H10) — pomiar, przyczyna, poprawka

- **Przebieg 1 nie spełnił kryterium** kosztu próbki (p95 10,6 ms > 5 ms), mimo że CPU harnessu było niskie (0,15% rdzenia). Wall-clock kosztu ticku (≈ 8 ms) był wielokrotnie większy niż zużycie CPU (≈ 1,5 ms/tick).
- **Przyczyna zmierzona** (nie zgadywana) podkomendą `mf-harness bench` (300 iteracji, µs, średnia / p95): `probe.sample()` 7 / 10 · `process_snapshot()` Toolhelp **7 408 / 9 932** · `disk_free_bytes()` 139 / 201 · zapis CSV bez flush 1,2 / 2,1 · zapis + flush 12,6 / 18,2. Jedynym istotnym składnikiem był snapshot Toolhelp użyty do zliczania wątków (320 procesów w systemie).
- **Poprawka:** zliczanie wątków przez `NtQuerySystemInformation(SystemProcessInformation)` do reużywanego bufora o twardym limicie 32 MiB: **3 602 / 4 649 µs** (testowo zgodne z Toolhelp: `thread_counter_agrees_with_toolhelp_snapshot`). Koszt ticku spadł do p95 4,89 ms.
- **Wniosek i ryzyko:** po poprawce kryterium jest spełnione z **małym marginesem 0,11 ms** (4,89 vs 5,0 ms) — wynik zależy od liczby procesów w systemie (koszt ~ liczba procesów i wątków) i może się zmieniać. Dla P01-A/D rozważyć: rzadsze zliczanie wątków (metryka „zalecana”), wyłączenie wątków flagą, albo tańsze źródło. ~~Przy 100 ms interwale koszt ticku (5,1 ms) przekracza już połowę interwału~~ — **skorygowane w P01-0R, zob. „Korekta interpretacji”**: 5,1 ms / 100 ms = 5,1% interwału (nie ponad 50%).
- Struktury danych są ograniczone: bufor wątków ≤ 32 MiB (domyślnie 512 KiB), ≤ 20 000 próbek w pamięci, CSV ≤ 16 MiB, ≤ 64 procesy drzewa. Rozmiar zapisu: ~159 B/próbkę (~0,57 MB/h przy 1 Hz).

### Korekta interpretacji (P01-0R, 2026-11-30)

Historyczne wyniki pomiarów powyżej **nie zostały zmienione**. Poprawiono wyłącznie ich opis:

1. **Procent interwału.** Koszt ticku 5,1 ms przy interwale 100 ms to **5,1% interwału** (5,1 / 100), a nie „ponad połowa”, jak błędnie napisano. Przy 1000 ms koszt 4,89 ms to 0,49% interwału.
2. **Margines.** Koszt p95 4,89 ms przy limicie 5 ms daje margines **0,11 ms (2,2% limitu)** — mały, ale nie zerowy; określenie „zerowy margines” było nieścisłe.
3. **Rozróżnienie pojęć użytych w raporcie** (od P01-0R obowiązują w całej dokumentacji): *czas ścienny operacji* (ile trwa wywołanie, w tym oczekiwanie w jądrze); *zużycie CPU* (czas procesora zużyty przez proces); *procent jednego logicznego procesora* (`cpu_pct_core`: 100 = jeden logiczny CPU w pełni zajęty, tak podają kryteria H10: „CPU < 1% jednego logicznego procesora”); *procent całkowitej mocy CPU* (`cpu_pct_total` = `cpu_pct_core` / 12 logicznych CPU); *margines* (limit minus wartość zmierzona); *koszt p95* (95. percentyl czasu ściennego jednego ticku próbkowania, nie zużycia CPU). Wartość „CPU 0,126%” w tabeli H10 to **procent jednego logicznego procesora**, czyli ok. 0,01% całkowitej mocy CPU.
4. **Literówka:** nazwa procesora to **Ryzen 5 5600H** (nie „Ryzyko 5 5600H”).
5. **Wykrywanie wątków** (§3, §6): po przeglądzie koordynatora zmieniono sposób odczytu — zob. [raport P01-0R](PHASE_01_P01_0R_HARNESS_HARDENING.md): osobny interwał (domyślnie 5 s), dynamiczne ładowanie `NtQuerySystemInformation`, walidacja i zapasowy odczyt Toolhelp, znacznik czasu odczytu. Wyniki H01–H05/H10 z P01-0 dotyczą wcześniejszego buildu i **nie są** przenoszone na obecny — rewalidacja jest w raporcie P01-0R.
## 7. Liczniki GPU (P010-13)

- **Zbadane:** zestawy „GPU Engine” (828 instancji w chwili badania), „GPU Process Memory” (190), „GPU Adapter Memory” (3 adaptery), „GPU Local/Non Local Adapter Memory” — wszystkie **dostępne** bez uprawnień administratora; nazwy angielskie mimo ustawień regionalnych pl-PL (harness używa `PdhAddEnglishCounterW`, więc niezależnie od języka). Instancje mają format `pid_<PID>_luid_0x…_phys_<n>_eng_<n>_engtype_<Typ>` (silniki) i `pid_<PID>_luid_0x…_phys_<n>` (pamięć) — filtrowanie po PID, rozróżnienie adapterów po LUID; w systemie widoczne **3 LUID** (przypisanie do iGPU AMD / RTX 3060 / trzeciego adaptera **niezweryfikowane**).
- **Zweryfikowane:** `mf-harness gpu-probe --pid <dwm.exe>` (3 próbki): 46 wierszy silników (typy: 3D, Compute 0/1, Copy, High Priority Compute, Security 1, Timer 0, **Video Codec 0**, **Video Decode 1**, Video JPEG) na 2 adapterach oraz 4 wiersze pamięci (dedykowana/współdzielona) — [GPUPROBE PASS](#5-wyniki-testów-h01h10) w `results-run2-h10.json`; dowód: `perf-results/p010/gpuprobe-dwm.txt`. Odczyt dotyczył procesu systemowego `dwm.exe` (wyłącznie liczby, tylko do weryfikacji instalacji liczników; nie jest to proces testowy).
- **Przebieg 1, scenariusz „GPU” (`monitor --pid dwm.exe --gpu`): BLOCKED** — `monitor` nie może otworzyć chronionego procesu `dwm.exe` (odmowa dostępu), choć `gpu-probe` czyta jego liczniki (nie otwiera procesu). Test pokazał, że scenariusz był źle zaprojektowany, nie że liczniki są niedostępne; zastąpiono go `GPUPROBE` (kryterium zapisane przed jego pierwszym uruchomieniem).
- **Ograniczenia:** (1) nazwy silników zależą od producenta (NVIDIA `VideoEncode`/`VideoDecode`, AMD `Video Codec 0`/`Video Decode 1`) — brak jednolitego „Video Encode”; mapowanie wymaga PoC per adapter (P01-D); (2) liczniki są per instancja (silnik × adapter) — sumowanie ma sens tylko w obrębie adaptera; (3) pierwszy odczyt liczników szybkości jedynie „rozgrzewa” (stan `Priming`); (4) **potwierdzenie, że kodowanie sprzętowe obciąża właściwy silnik właściwego adaptera (poziom V4) nie zostało wykonane** — wymaga własnego procesu z kontekstem GPU (P01-D/P01-A); (5) ścieżka zapisu `gpu.csv` z prawdziwymi danymi GPU została zweryfikowana wyłącznie testem jednostkowym formatowania wierszy (patrz niżej) i przypadkiem `NO_INSTANCE`, nie przebiegiem na procesie z obciążeniem GPU.

## 8. Wyniki `quality.ps1`

Polecenia uruchomione na rzeczywistym repozytorium po zakończeniu prac (2026-11-30, `. .\scripts\env.ps1` w sesji):

| Polecenie | Kod wyjścia | Wynik |
|---|---|---|
| `pwsh -File scripts/quality.ps1 -Mode quick` | **0** | `PASS=11 FAIL=0 BLOCKED=0 NOT RUN=0 N/A=6` — Q-00 `rustc 1.100.1 (20ddd0171 2026-11-25)` zgodny z pinem; Q-01 docs (Current) PASS; Q-03 logo PASS; Q-04 Cargo PASS; Q-05 rustfmt PASS; Q-06 clippy `-D warnings` PASS; Q-07 **59 testów** PASS; Q-08 build debug PASS; Q-11 `unsafe`/FFI: 15 plików przeskanowanych, 2 z unsafe (38 miejsc), wszystkie udokumentowane PASS; Q-12 rejestr zależności (2 pakiety) PASS; Q-17 brak procesów PASS |
| `pwsh -File scripts/quality.ps1 -Mode full` | **0** | `PASS=14 FAIL=0 BLOCKED=2 NOT RUN=0 N/A=1` — jak wyżej oraz Q-02 docs (baseline historyczny) PASS, Q-09 build release PASS, Q-10 testy release (**59**) PASS; **Q-13 `cargo audit` = BLOCKED [advisory]** i **Q-14 `cargo deny` = BLOCKED [advisory]** (narzędzia niezainstalowane, brak zgody) — **to nie jest zaliczenie** |
| `pwsh -File scripts/quality.ps1 -Mode full -Strict` | **2** | Q-13/Q-14 traktowane jako wymagane → bramka nie jest zaliczona (zgodnie z zasadą „brak narzędzia ≠ PASS”) |
| `pwsh -File scripts/check-docs.ps1 -Mode All` | **0** | Historical: AUTO 8 wykonanych kontroli PASS + 2 zapisy ręczne PASS; Current: AUTO 8 PASS (w tym DOC-06: kod tylko w `poc/`) + 2 zapisy ręczne PASS |
| `cargo test --workspace --locked` / `--release` | 0 / 0 | 59 testów / 59 testów (debug / release) |
| `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo build --workspace [--release] --locked` | 0 | PASS |

Nie wykonano przez `quality.ps1 -Mode measure` (Q-16): **NOT RUN** jako opakowanie — długie scenariusze uruchamiano bezpośrednio skryptem `scripts/run-p010-measurements.ps1` (przebieg 1 pełny: 32,1 min; przebieg 2: H10+GPUPROBE 4,0 min; H01 4,0 min). Opakowanie `-Mode measure` nie było uruchamiane end-to-end, bo powtórzyłoby cały ~33-min zestaw ponad budżet 60 min.

Defekty bramek znalezione i naprawione w trakcie (każdy ujawnił test lub uruchomienie, nie przegląd): (1) `check-docs.ps1`: filtr katalogów po ścieżce bezwzględnej odrzucał pliki wypakowanego baseline (`checked=0`); (2) `run-p010-measurements.ps1` i `quality.ps1`: argument tablicowy przekazany przez `pwsh -File` dochodził jako jeden napis → **0 wykonanych kontroli i kod 0** (naprawione: rozdzielanie po przecinku + kod 2 przy braku wykonanych kontroli); (3) `quality.ps1` Q-11: ten sam błąd filtra po ścieżce bezwzględnej → 0 przeskanowanych plików w kopii pod `target\` (naprawione + zabezpieczenie: skan 0 plików przy istniejącym workspace = FAIL); (4) `test-gates.ps1`: wyjątek wstrzykiwania defektu przerywał całość (naprawione: zapis FAIL).

## Testy negatywne bramek

Polecenie: `pwsh -File scripts/test-gates.ps1` (2026-11-30; wynik: `perf-results/gate-negative-tests.json`, kod wyjścia **0**). Każdy przypadek działa w **kopii** repozytorium w `target/gatetest` (usuwanej po teście); wstrzykiwany jest jeden defekt. **19 przypadków, 0 niezgodnych z oczekiwaniem.**

| ID | Wstrzyknięty defekt / sytuacja | Sprawdzana kontrola | Oczekiwane | Zaobserwowane |
|---|---|---|---|---|
| P0 | brak (kontrola pozytywna: nietknięta kopia) | cała bramka quick | exit 0 | exit 0 — PASS |
| N1 | błąd formatowania (rustfmt) | Q-05 | FAIL, exit 1 | FAIL, exit 1 |
| N2 | błąd kompilacji (`let x: u32 = "text"`) | Q-08 | FAIL, exit 1 | FAIL, exit 1 |
| N3 | niezaliczona asercja w teście jednostkowym | Q-07 | FAIL, exit 1 | FAIL, exit 1 |
| N4 | ostrzeżenie Clippy objęte `-D warnings` (`&Vec<u8>`) | Q-06 | FAIL, exit 1 | FAIL, exit 1 |
| N5 | blok `unsafe` bez komentarza `SAFETY:` | Q-11 | FAIL, exit 1 | FAIL, exit 1 (wykryty dopiero po naprawie błędu filtra Q-11, patrz §8) |
| N6 | błąd dokumentacyjny (zepsuta kotwica) | Q-01 | FAIL, exit 1 | FAIL, exit 1 |
| N7 | zmienione oficjalne logo | Q-03 | FAIL, exit 1 | FAIL, exit 1 |
| N8 | zależność z `Cargo.lock` bez wpisu w `DEPENDENCIES.md` | Q-12 | FAIL, exit 1 | FAIL, exit 1 |
| N9 | brak obowiązkowego narzędzia (profil użytkownika bez toolchaina Rust) | Q-06 | BLOCKED, exit 2 | BLOCKED, exit 2 |
| N10 | jawne pominięcie obowiązkowej kontroli (`-Skip Q-07`) | Q-07 | NOT RUN, exit 2 | NOT RUN, exit 2 |
| N11 | opcjonalne narzędzie łańcucha dostaw niezainstalowane | Q-13 | BLOCKED, exit 0 (advisory) | BLOCKED, exit 0 |
| N12 | j.w. w trybie `-Strict` | Q-13 | BLOCKED, exit 2 | BLOCKED, exit 2 |
| N13 | pozostawiony proces testowy | Q-17 | FAIL, exit 1 | FAIL, exit 1 |
| D1 | `check-docs -Mode Current` przy kodzie Rust w `poc/` | DOC-06 | exit 0 | exit 0 |
| D2 | `check-docs -Mode Historical` mimo istniejącego kodu (sprawdza baseline commit) | G0-06 | exit 0 | exit 0 |
| D3 | kod `.rs` poza `poc/` (kopia) | DOC-06 | FAIL, exit 1 | FAIL, exit 1 |
| D4 | baseline wskazujący hash, który nie jest commitem | G0-07 | FAIL, exit 1 | FAIL, exit 1 |
| D5 | brak zapisu ręcznego przeglądu G0-09 | G0-09 | NOT RUN, exit 2 | NOT RUN, exit 2 |

Wnioski: bramka wykrywa wszystkie wstrzyknięte defekty; brak narzędzia i pominięcie obowiązkowej kontroli **nie** są PASS; historyczny wymóg „brak kodu” (G0-06) nadal jest kontrolowany względem baseline commita i nie blokuje rozwoju. Ograniczenie meta-testów: sprawdzają wybrane defekty, nie wszystkie możliwe; nie testują wydajności samej bramki ani zachowania przy braku `git`/`pwsh`.

## 9. Rozliczenie kryteriów akceptacji P010-01…P010-18

| ID | Kryterium | Status | Uzasadnienie / dowód |
|---|---|---|---|
| P010-01 | Kontrole zamykające Phase 00 wykonane i udokumentowane | **PASS** | [Zamknięcie Phase 00](PHASE_00_FOUNDATION.md#zamknięcie-phase-00): protokół startu, ponowna bramka, ręczne G0-09/G0-10 ([MANUAL_REVIEWS.md](../MANUAL_REVIEWS.md)), ADR/decyzje, poprawki ENVIRONMENT/KNOWN_ISSUES/RESEARCH/QUALITY_GATES, baseline commit za zgodą (D-012) |
| P010-02 | Działający Rust, Cargo i target MSVC | **PASS** | §1: rustc/cargo 1.100.1, host i target `x86_64-pc-windows-msvc`, kompilacja i uruchomienie |
| P010-03 | Powtarzalna konfiguracja toolchaina | **PASS** | `rust-toolchain.toml` z dokładną wersją 1.100.1; Q-00 sprawdza zgodność; brak globalnego domyślnego toolchaina |
| P010-04 | Kompilacja debug i release | **PASS** | Q-08, Q-09 |
| P010-05 | Rustfmt, Clippy i testy | **PASS** | Q-05, Q-06, Q-07, Q-10 (59 testów debug i release) |
| P010-06 | Harness zbiera podstawowe metryki procesu | **PASS** | §3 (tabela dostępności), testy `win::tests`, H01 |
| P010-07 | Wykrywa wzrost pamięci ≈ 1 MiB/min | **PASS** | H02: 1,004 MiB/min (z = 24,5) wobec 1,0 |
| P010-08 | Odróżnia stabilizację cache od narastającego trendu | **PASS** | H03 (`WARMUP_THEN_STABLE`/`STABLE`), H04 (`STABLE`), H09 |
| P010-09 | Wykrywa wzrost liczby uchwytów | **PASS** | H05: 20,00/min (z = 17), 63 → 162 |
| P010-10 | Bezpiecznie obsługuje zakończenie i anulowanie | **PASS** | H06, H08 (e2e): dane zachowane, kod wyjścia zapisany, brak procesu po teście |
| P010-11 | Wyniki w powtarzalnym formacie | **PASS** | CSV (31 kolumn, `NA`), `meta.json`, `summary.json`; odtworzenie: `scripts/run-p010-measurements.ps1` |
| P010-12 | Narzut harnessu zmierzony | **PASS (z zastrzeżeniem)** | H10: przebieg 1 FAIL (koszt p95 10,6 ms), przyczyna zmierzona (`bench`), poprawka, przebieg 2 PASS przy **małym marginesie 0,11 ms** (4,89 vs 5,0 ms) — L-08. Narzut zmierzony i opisany; budżet kosztu próbki spełniony tylko marginalnie |
| P010-13 | Dostępność liczników GPU zbadana, ograniczenia jawne | **PASS (z ograniczeniami)** | §7, [ENVIRONMENT.md §3.2](../ENVIRONMENT.md#32-liczniki-wydajności-gpu-zbadane-w-p01-0-2026-11-30): liczniki dostępne i odczytane per PID (`gpu-probe`), ograniczenia opisane. **Liczniki GPU NIE są uznane za w pełni zweryfikowane:** brak V4, ścieżka `gpu.csv` z prawdziwymi danymi nieprzećwiczona, scenariusz `monitor --gpu` na `dwm.exe` = BLOCKED |
| P010-14 | Działająca bramka `quality.ps1` z rzeczywistymi kontrolami | **PASS** | §8: quick exit 0, full exit 0 (2 advisory BLOCKED), strict exit 2 |
| P010-15 | Negatywne testy bramki wykrywają błędy | **PASS** | [Testy negatywne bramek](#testy-negatywne-bramek): 19/19 zgodnych z oczekiwaniem |
| P010-16 | Dokumentacja, stan i handoff aktualne | **PASS** | [PROJECT_STATE.md](../PROJECT_STATE.md), [HANDOFF.md](../HANDOFF.md), ENVIRONMENT, PERFORMANCE, TESTING, QUALITY_GATES, DECISIONS, KNOWN_ISSUES, CHANGELOG, ROADMAP, ten raport; zapisy ręczne DOC-M1/DOC-M2 |
| P010-17 | Logo zachowane, brak zmian w innych projektach | **PASS** | SHA-256 logo `DCB6871F…` zgodny (Q-03, w baseline commicie i w pliku roboczym); wszystkie zapisy tylko w `D:\Miki\Programowanie\MomentForge` (+ zatwierdzone `%USERPROFILE%\.cargo`/`.rustup`); inne projekty nietknięte |
| P010-18 | Brak pozostawionych procesów i niekontrolowanych plików tymczasowych | **PASS** | Q-17 (brak `mf-target`/`mf-harness`), testy e2e z jawną weryfikacją śmierci celu i dzieci; scratch `target/gatetest` usunięty; instalator rustup z katalogu roboczego sesji usunięty; surowe pomiary tylko w `perf-results/` (ignorowane, ~0,7 MiB) |

Nie uznaje się Phase 01 za ukończoną; P01-A i dalsze PoC nie zostały rozpoczęte.

## 10. Ograniczenia metodologiczne i ryzyka

- Wszystkie pomiary pochodzą z **jednej maszyny, jednej konfiguracji systemu** (Windows 11), przy działających procesach SteelSeries; wyniki nie są przenoszalne na inne konfiguracje i **nie dotyczą przyszłej aplikacji**.
- Przebiegi H01–H05 wykonano wersją harnessu z zliczaniem wątków przez Toolhelp; po zmianie na `NtQuerySystemInformation` powtórzono tylko H01 (finalny build; obejmuje trend wątków). Kod trendów, CSV i JSON nie zmienił się między przebiegami; H02–H05 nie były powtarzane (limit 60 min).
- Minimalna wykrywalna szybkość wzrostu wynika z progów (0,5 MiB/min dla pamięci, 1/min dla uchwytów); wolniejszy wyciek nie zostanie zgłoszony przy krótkim pomiarze — to opisane ograniczenie, nie dowód braku wycieku. Każdy test „STABLE” potwierdza tylko brak wzrostu ponad próg w danym oknie.
- Pojedyncze przebiegi (n = 1 na scenariusz, poza H10 i H01) — brak oceny zmienności między przebiegami; wnioski o stabilności metody opierają się na deterministycznych testach H09 oraz zgodności wyników z zadanymi wartościami (1,004 MiB/min wobec 1,0; 20,00/min wobec 20).
- `NtQuerySystemInformation` jest API ntdll o statusie „może się zmienić”; błąd = metryka niedostępna.
- Job object nie łapie procesów-dzieci tworzonych przed przypisaniem do jobu (okno wyścigu tuż po `spawn`); dla `mf-target` nieistotne.
- Brak `cargo-audit`/`cargo-deny` (nie zainstalowano; brak zgody) — Q-13/Q-14 `BLOCKED` (advisory); licencje sprawdzone ręcznie w rejestrze zależności.
- Smart App Control: stan nieznany; toolchain niepodpisany — kompilacja i uruchamianie binariów działały bez blokad.
- GPU: zob. §7 — V4/V5 nie osiągnięto.

## 11. Propozycja zakresu P01-A (NIE rozpoczęto)

Proponowany zakres kolejnego zadania (do zatwierdzenia przez koordynatora i właściciela; **wymaga** wcześniejszego przeczytania dokumentacji pierwotnej wg D-013: Windows.Graphics.Capture, `GraphicsCaptureSession`, interop `IGraphicsCaptureItemInterop`, DXGI Desktop Duplication, Direct3D 11 — rejestr w [RESEARCH.md](../RESEARCH.md#rejestr-dokumentacji-pierwotnej-przed-poc)):

1. Wybór `windows-rs` vs `windows-sys` dla COM (WGC/D3D11) — ADR po krótkim spike'u kompilacji.
2. Minimalny capture jednego okna własnego procesu testowego (nie gry) przez WGC → tekstura D3D11; następnie monitora przez DXGI DD; liczniki: dostarczone klatki, utracone klatki, jitter PTS, liczba kopii; **bez enkodera**.
3. Podłączenie `mf-harness` (RAM/VRAM/GPU per PID z liczników `GPU Engine`/`GPU Process Memory`, własny proces z kontekstem GPU) — to przećwiczy ścieżkę `gpu.csv` na prawdziwych danych i da pierwszy wynik V4 dla silnika 3D.
4. Matryca adapterów (iGPU/dGPU) dla capture i koszt kopii między nimi (R-03).
5. Kryteria (propozycja): ≥ 99,5% klatek w 10 min 1080p60 dla okna testowego; brak wzrostu RAM/VRAM (trend `STABLE` według tej samej metodologii); koszt harnessu ≤ 1% rdzenia; wyniki z datą i buildem systemu (R-19).
6. Warunki wstępne: zgoda właściciela na krótkie przechwytywanie **własnego okna testowego** (bez gier i bez GG), zamknięcie/odnotowanie procesów SteelSeries, decyzja o PresentMon (niezainstalowany; wymaga zgody) dopiero od testów z grą.

## 12. Stan końcowy

Stan Git, logo, procesy i pliki tymczasowe: [PROJECT_STATE.md](../PROJECT_STATE.md). Punkt wznowienia: [HANDOFF.md](../HANDOFF.md).
