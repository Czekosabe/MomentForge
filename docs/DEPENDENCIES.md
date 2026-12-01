# DEPENDENCIES — rejestr zależności zewnętrznych

Źródło prawdy dla zależności (crate'y Rust, biblioteki natywne, narzędzia wbudowane w proces budowania). Polityka licencji: [adr/0003-licensing-policy.md](adr/0003-licensing-policy.md). Inwentarz `unsafe`/FFI: [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md).

## Zasady (obowiązują od pierwszego kodu)

Każda zależność **musi** mieć wpis z: (1) uzasadnieniem użycia, (2) zweryfikowaną wersją (z `Cargo.lock`, nie z pamięci), (3) licencją (z metadanych crate'a — `cargo metadata`), (4) zakresem odpowiedzialności (które crate'y workspace jej używają i do czego), (5) uwagami (`unsafe`, FFI, dodatkowe zależności przechodnie, plan wymiany). Zależność bez wpisu = naruszenie bramki: kontrola **Q-12** w `scripts/quality.ps1` porównuje `Cargo.lock` z tą tabelą (nazwa, wersja, licencja).

Zasada ograniczania: minimalna liczba zależności; żadnych frameworków UI, bindingów FFmpeg, GStreamer ani dużych bibliotek multimedialnych bez zatwierdzonego zadania. Narzędzia `cargo-audit` **0.23.0** i `cargo-deny` **0.22.2** są zainstalowane lokalnie w `tools/cargo-tools/` (ignorowane przez Git; zgoda właściciela, Task 003; odtworzenie: `scripts/install-cargo-tools.ps1` — `cargo install --locked --root tools/cargo-tools`, na przypiętym Rust 1.100.1, bez zmiany PATH). Bazy advisory trzymane lokalnie w `tools/advisory-db` i `tools/advisory-db-deny`. Polityka: `deny.toml` (allow-lista licencji MIT, Apache-2.0, Unicode-3.0; podatności, yanked, wildcard i źródła spoza crates.io — zabronione; lista `ignore` pusta). Kontrole Q-13 (`cargo audit`) i Q-14 (`cargo deny check`) są **wymagane** w `quality.ps1 -Mode full`.

## Zależności kodu (stan: koniec P01-0, 2026-11-30)

Źródło wersji i licencji: `cargo metadata --locked` oraz `Cargo.lock`, odczytane 2026-11-30. Wszystkie pochodzą z crates.io. Crate'y własne (`toolchain-smoke`, `measurement-harness`) nie mają zadeklarowanej licencji — decyzja D-011 jest otwarta i nie tworzymy pliku `LICENSE`.

| Crate | Wersja | Licencja | Uzasadnienie użycia | Zakres odpowiedzialności | Uwagi |
|---|---|---|---|---|---|
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | Surowe wiązania Win32 potrzebne harnessowi: metryki procesu (`GetProcessMemoryInfo`, `GetProcessTimes`, uchwyty, I/O), job objects, Toolhelp, liczniki PDH (GPU), wolne miejsce na dysku, obsługa Ctrl+C. Biblioteka standardowa nie udostępnia tych API. Wybrano `windows-sys` zamiast `windows` (mniejsza powierzchnia kompilacji, stabilne sygnatury C, brak potrzeby COM). Wybór `windows-rs` dla P01-A (WGC/COM) pozostaje otwarty (ADR 0004) | tylko `poc/measurement-harness`, moduły `win` i `gpu` (jedyne miejsca z `unsafe`) | deklaracje FFI generowane; funkcje włączane featurami (`Win32_Foundation`, `Win32_System_Threading`, `Win32_System_ProcessStatus`, `Win32_System_JobObjects`, `Win32_System_Performance`, `Win32_System_Diagnostics_ToolHelp`, `Win32_Storage_FileSystem`, `Win32_System_Console`, `Win32_System_SystemInformation`, `Win32_Security`); plan wymiany: brak potrzeby |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | Zależność przechodnia `windows-sys` (makro `link!` — dynamiczne linkowanie funkcji systemowych) | pośrednio `poc/measurement-harness` | nie używana bezpośrednio; nie zawiera logiki biznesowej |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | Wiązania COM/WinRT z RAII dla PoC P01-A (WGC, D3D11, DXGI): [ADR 0006](adr/0006-windows-bindings-p01-a.md). Wybór badawczy, nie ostateczny | tylko `poc/capture-poc` | zawiera deklaracje FFI i bezpieczne wrappery; features ograniczone do używanych modułów (Graphics_Capture, Win32_Graphics_Direct3D11/Dxgi, Win32_System_WinRT*, Win32_UI_*; od Task 004 także `Wdk_Foundation` — wyłącznie `NtQueryObject` do spisu typów uchwytów własnego procesu, `Win32_Security` i `Win32_System_Com` — `CoIncrementMTAUsage`/`CreateEventW`; bez nowych pakietów); **Task 006 (P01-D):** dodane wyłącznie features (bez nowych pakietów w `Cargo.lock`): `Win32_Media_MediaFoundation` + `Win32_Media` (Media Foundation: `MFTEnum2`, MFT, `IMFDXGIDeviceManager`, `ICodecAPI`), `Win32_Graphics_Direct3D10` (`ID3D10Multithread` — ochrona wielowątkowa urządzenia), `Win32_Graphics_Direct3D_Fxc` (`D3DCompile` — HLSL scen syntetycznych; biblioteka systemowa), `Win32_System_Variant`/`Win32_System_Ole`/`Win32_System_Com_StructuredStorage`/`Win32_UI_Shell_PropertiesSystem` (typy `VARIANT`/`PROPVARIANT` dla `ICodecAPI`); wymaga niżej wymienionych pakietów pomocniczych |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | Podstawowe typy COM/WinRT (`Interface`, `Error`, `Result`) dla `windows` | pośrednio `poc/capture-poc` | przechodnia |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 | `HRESULT`/`Error` dla `windows-core` | pośrednio | przechodnia |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 | `HSTRING`/`BSTR`/`PCWSTR` dla `windows-core` | pośrednio | przechodnia |
| `windows-future` | 0.3.2 | MIT OR Apache-2.0 | `IAsyncOperation` i pokrewne dla WinRT (zależność `windows`) | pośrednio | przechodnia |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 | kolekcje WinRT (zależność `windows`) | pośrednio | przechodnia |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 | typy liczbowe WinRT (`Vector2` itd.; zależność `windows`) | pośrednio | przechodnia |
| `windows-threading` | 0.2.1 | MIT OR Apache-2.0 | pula wątków WinRT (zależność `windows-future`) | pośrednio | przechodnia |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 | makro proceduralne implementacji interfejsów COM (używane przez `TypedEventHandler::new`) | pośrednio (czas kompilacji) | makro proc.; ciągnie `syn`, `quote`, `proc-macro2` |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 | makro proceduralne deklaracji interfejsów COM | pośrednio (czas kompilacji) | makro proc. |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | parser Rust dla makr proceduralnych `windows-implement/-interface` | pośrednio (czas kompilacji) | nie trafia do binariów |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | generowanie kodu dla makr proceduralnych | pośrednio (czas kompilacji) | nie trafia do binariów |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | warstwa pod `syn`/`quote` | pośrednio (czas kompilacji) | nie trafia do binariów |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | tablice identyfikatorów Unicode dla `proc-macro2`/`syn` | pośrednio (czas kompilacji) | **jedyna zależność wymagająca licencji `Unicode-3.0`** (dopuszczona w `deny.toml` wyłącznie dla niej; nie trafia do binariów) |

## Narzędzia zewnętrzne (nie są zależnościami kodu)

| Narzędzie | Rola | Licencja / uwagi |
|---|---|---|
| FFmpeg 8.1 (Gyan „full”, lokalnie) | referencja testowa i narzędzie deweloperskie | build GPL — **nie dystrybuować, nie wkładać do repo** (ADR 0003) |
| rustup 1.29.3 / Rust 1.100.1 (MSVC) | kompilator i narzędzia (instalacja za zgodą D-010) | oficjalna dystrybucja rust-lang; toolchain niepodpisany Authenticode; przypięty w `rust-toolchain.toml` |
| Visual Studio 2019 Community 16.11.43 (MSVC 14.29, linker 14.29.30158) i Windows SDK 10.0.19041.0 | linker i biblioteki systemowe dla targetu MSVC | istniejąca instalacja; Community — licencja VS (użycie indywidualne) |

## Zmiany w Task 005 (2026-12-01)

**Brak nowych zależności zewnętrznych** i brak zmian `Cargo.lock` (16 pakietów zewnętrznych, Q-12 PASS; audyt i `cargo deny` PASS — [raport końcowy](phases/PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md)). Nowe moduły (`ipc`, `supervisor`, `worker`, `isolation`, `criteria`, `phases`) i binaria (`mf-supervisor`, `mf-worker`, `mf-fake-worker`) korzystają wyłącznie z biblioteki standardowej, istniejącego crate'a `measurement-harness` i już zarejestrowanego `windows`. Nie wprowadzono zewnętrznych bibliotek RPC, serializacji ani asynchroniczności (protokół sterujący to tekstowe linie, [ADR 0008](adr/0008-capture-process-isolation.md)).

## Narzędzia zewnętrzne poza produktem (Task 006)

| Narzędzie | Wersja / pochodzenie | Licencja | Użycie | Uwagi |
|---|---|---|---|---|
| `ffmpeg` / `ffprobe` | wersja zainstalowana w systemie (pierwsza linia `-version` i SHA-256 w `perf-results/task006/manifest-b-ext.json`) | zbudowane z GPL (informacja z `ffmpeg -version`; konfiguracja `--enable-gpl`) | **wyłącznie walidacja i badania** (remux `-c copy`, dekodowanie, `psnr`/`ssim`, `ffprobe`); nie jest zależnością produktu, nie jest linkowane, nie jest dołączane do repozytorium ani do wydania | zgodnie z [RESEARCH.md](RESEARCH.md) (Licencje): FFmpeg w produkcie wymagałby osobnego ADR i analizy licencyjnej |
| `nvEncodeAPI64.dll`, `amfrt64.dll` | biblioteki sterowników GPU w `System32` | własnościowe (sterownik) | tylko odczyt wersji przez `LoadLibrary`/`GetProcAddress` (`probe.rs`); **żadne SDK nie jest instalowane ani linkowane** | wersje i hashe w manifeście rozszerzonym |

