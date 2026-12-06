# ADR 0034 — Utwardzenie ładowania FFmpeg i walidacja ABI (D-079; domyka L-82)

Status: **REKOMENDOWANY — realizacja Task 014 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `crates/player-ffmpeg/src/{ffi,loadcheck,sha256}.rs`, `tests/load_hardening.rs`, `scripts/check-ffmpeg-native.ps1`, `scripts/check-ffmpeg-offsets.ps1`. Wynik rozliczenia D-073.

## Decyzja

1. **Przypięcie treści:** `PINNED_DLLS` — nazwa i SHA-256 czterech bibliotek wersji, dla której zweryfikowano ręcznie zapisane offsety; inna treść = odmowa **przed** `LoadLibrary`. Własna implementacja SHA-256 (`sha256.rs`, wektory testowe) jest dodatkowo porównywana z `Get-FileHash` w `check-ffmpeg-native.ps1` (FFI-R01.2) — własny kod nie jest jedynym sędzią.
2. **TOCTOU:** każdy plik otwierany raz z `FILE_SHARE_READ` (nikt nie zapisze, nie usunie, nie zmieni nazwy), liczony skrót przez ten sam uchwyt, uchwyt trzymany do końca życia `Api`. Odmowa dla dowiązań/punktów ponownej analizy (plik i folder).
3. **Ścieżka:** folder musi być bezwzględny i kanoniczny; ładowanie pełną ścieżką z `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32` (zależności tylko z folderu DLL i System32; nigdy PATH ani bieżący katalog). **Zmiana zachowania:** ścieżka względna jest odrzucana z komunikatem.
4. **Po załadowaniu:** `loadcheck` (Toolhelp) porównuje listę modułów procesu — dokładnie cztery pinned DLL z kanonicznego folderu, nic więcej z tego folderu, nic z lokalizacji zapisywalnej.
5. **ABI:** `check-ffmpeg-offsets.ps1` kompiluje program C (MSVC, narzędzie deweloperskie) z **prawdziwymi nagłówkami** i porównuje każdy offset/rozmiar/stałą z `ffi.rs` (FFI-R01.1). Zgodność numeru ABI nie dowodzi poprawności offsetów.
6. **Opcje otwarcia wejścia:** `protocol_whitelist=file`, `format_whitelist=mov,mp4,…,matroska,webm` (część kodu Task 013).

## Ograniczenie rezydualne

Folder DLL jest zapisywalny dla grup „Użytkownicy” i „Użytkownicy uwierzytelnieni” (FFI-R01.3b: **WARN**, nie ukryte). Między uruchomieniami procesu DLL mogłaby zostać podmieniona; hash przy ładowaniu to wykrywa, uchwyt wyłączny chroni tylko, gdy proces go trzyma.

## Korekta faktu

`FMT_IFORMAT` (offset używany przez kod zapisu szybkiego) istniał **wyłącznie w niezatwierdzonym kodzie Task 013** — **nie** w opublikowanym `db26c22` (wcześniejsze zapisy sugerowały inaczej; poprawiono ADR 0028 i CHANGELOG).

## Podział publikacji

Próba wydzielenia samej poprawki FFI (zakres A): patrz raport Phase 04-B §Podział zakresu.
