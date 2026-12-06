# ADR 0037 — Proces pomocniczy mediów: skan pliku źródłowego i szybki zapis poza procesem okna (D-082; zmienia D-076)

Status: **REKOMENDOWANY — realizacja Task 015 (FFI-ISO-01)**. Data: 2026-12-05. Dotyczy `crates/editor/src/{helperproto,isolated}.rs`, `src/bin/mf-mediahelper.rs`.

## Kontekst

ADR 0031/D-076 zostawił skan i remux (parsowanie niezaufanego kontenera biblioteką FFmpeg przez ręczne FFI) w procesie okna i opisał projekt izolacji bez wdrożenia (L-84).

## Decyzja

1. Skan pliku źródłowego (otwarcie edytora) i zapis szybki (remux) wykonuje **`mf-mediahelper.exe`** uruchamiany przez `proc_job::run_helper`: Job Object kill-on-close, ograniczone linie i łączne wyjście, limit czasu (skan 5 min, zapis 2 h — konfigurowalne), anulowanie, **≤ 2 równoległe**, jeden proces na operację (żaden nie czeka bezczynnie).
2. Protokół jest tekstowy; łańcuchy z pliku w hex; liczby pakietów/strumieni/metadanych ograniczone; brak linii `END`/`DONE` = wynik odrzucony (nie używany częściowo).
3. **Brak cichego powrotu** do ścieżki w procesie: brak lub awaria pomocnika = błąd widoczny dla użytkownika. Ścieżka w procesie istnieje dla testów porównawczych (`--in-process`) i dla pomocnika.
4. Nie jest to piaskownica (uprawnienia użytkownika). Poza zakresem: odczyt zapisanego pliku do weryfikacji (plik własny), odtwarzanie, miniatury.
5. **FFI-R01:** nie twierdzimy, że hash + ścieżka bezwzględna rozwiązują zapisywalny folder DLL (TOCTOU między procesami); `mf-mediahelper.exe` leży obok programu bez pinowania hashu — do rozstrzygnięcia przy instalatorze (KNOWN_ISSUES).

## Konsekwencje

Narzut: start procesu + ładowanie bibliotek na operację; zmierzony w Task 015 (ISO-OVERHEAD, PHASE_05_A §8). Aplikacja wymaga zbudowania obu binariów (`cargo build --release -p editor -p library-app`).
