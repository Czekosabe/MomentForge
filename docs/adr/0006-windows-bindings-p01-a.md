# ADR 0006 — Wiązania Windows dla PoC P01-A (WGC / D3D11 / DXGI)

Status: **Proposed — decyzja badawcza dla PoC P01-A, NIE ostateczna architektura produktu** (ADR 0004 pozostaje Proposed).
Data: 2026-11-30 · Podstawa: spike kompilacyjny `poc/capture-poc` na Rust 1.100.1 / MSVC 14.29

## Kontekst
Harness używa `windows-sys` (surowe deklaracje C). P01-A wymaga WinRT (`GraphicsCaptureItem`, `Direct3D11CaptureFramePool`, zdarzenia `TypedEventHandler`), COM (D3D11, DXGI) i interfejsów interop (`IGraphicsCaptureItemInterop`, `IDirect3DDxgiInterfaceAccess`).

## Porównanie (zmierzone w spike'u, nie z pamięci)

| Kryterium | `windows-sys` (surowe) | `windows` (windows-rs) 0.62.2 |
|---|---|---|
| COM/WinRT | brak klas WinRT i obiektów-wrapperów; wymagałoby ręcznych vtable, `IUnknown`/`IInspectable`, tokenów zdarzeń i delegatów | typy `ID3D11Device`, `IDXGISwapChain1`, `GraphicsCaptureItem`, `Direct3D11CaptureFramePool`, `TypedEventHandler` gotowe |
| Referencje COM | ręczne `AddRef`/`Release` (każdy błąd = wyciek lub use-after-free) | RAII: `Drop` wywołuje `Release`; `Clone` = `AddRef` |
| Błędy | surowe `HRESULT`/`BOOL` | `Result<T, windows::core::Error>`, ścieżki błędów przez `?` |
| Zdarzenia WinRT | brak | `TypedEventHandler::new(closure)` (+ jawne `Remove*` przy zatrzymaniu) |
| `unsafe` | wszystko | w spike'u **61** linii z `unsafe` na ~1 100 linii kodu (wywołania FFI nadal `unsafe`, ale obiekty są bezpieczne) |
| Koszt kompilacji | sekundy (harness: ~4 s inkrementalnie) | pierwszy build `windows` + 15 crate'ów pomocniczych: **1 min 07 s** (2 wątki, niski priorytet) |
| Zależności | `windows-sys`, `windows-link` (2) | +14 pakietów zewnętrznych (16 łącznie): `windows`, `windows-core/-result/-strings/-link/-sys/-future/-collections/-numerics/-threading/-implement/-interface`, `proc-macro2`, `quote`, `syn`, `unicode-ident` — wszystkie **MIT OR Apache-2.0** (`unicode-ident`: `(MIT OR Apache-2.0) AND Unicode-3.0`) |
| Ryzyko ręcznej implementacji interfejsów | wysokie | niskie (generowane z metadanych Windows) |
| Kompatybilność z Rust 1.100.1 | tak | tak (kompilacja bez błędów przy pierwszej próbie) |

## Decyzja badawcza
Dla **P01-A** użyć `windows` 0.62.2 (RAII dla COM/WinRT, mniej miejsc na wyciek referencji — kluczowe dla wymogu zwalniania zasobów GPU). **Harness pozostaje na `windows-sys`** (bez przepisywania). Każda nowa zależność jest w [DEPENDENCIES.md](../DEPENDENCIES.md) i podlega `cargo audit` oraz `cargo deny`; dodano licencję `Unicode-3.0` do `deny.toml` wyłącznie dla `unicode-ident` (przechodnia zależność makr proceduralnych `windows-implement/-interface`).

## Konsekwencje
Większe drzewo zależności (+14 pakietów) i dłuższy pierwszy build; mniejsze ryzyko błędów cyklu życia COM. Wybór dla produktu zależy od wyników P01-A/G/H i zostanie podjęty osobnym ADR.

## Warunek ponownej oceny
Jeśli audyt (`cargo deny`/`audit`) wykaże problem z którąś z dodanych zależności lub jeśli koszt kompilacji/rozmiar okażą się istotne dla instalatora (Phase 09).

## Wyniki spike'u po P01-A (2026-11-30)
- `windows` 0.62.2 wystarczył do WGC (`GraphicsCaptureItem` przez interop, `Direct3D11CaptureFramePool::CreateFreeThreaded`, `TypedEventHandler`), D3D11/DXGI (swap chain flip-model, staging, `IDXGIOutputDuplication`) bez ręcznych vtable; kod `capture-poc` ma ok. 67 miejsc `unsafe` (cienkie wywołania FFI z `SAFETY:`), a referencje COM zwalnia `Drop`.
- RAII **nie** chroni przed błędami semantycznymi API wyjściowych: (1) parametr wyjściowy `Option<T>` jest nadpisywany **bez zwolnienia** poprzedniej wartości (wyciek widoku RTV, który uniemożliwił `ResizeBuffers`); (2) kolejność zwalniania/tworzenia duplikacji (nowa przed zwolnieniem starej → `E_INVALIDARG`). Obie pułapki wystąpiły i zostały naprawione — wchodzą do wytycznych dla kodu FFI.
- Brak argumentów przeciw `windows` z perspektywy P01-A; decyzja o wyborze dla produktu nadal oczekuje (ADR pozostaje Proposed), zob. [raport P01-A](../phases/PHASE_01_P01_A_VIDEO_CAPTURE.md).