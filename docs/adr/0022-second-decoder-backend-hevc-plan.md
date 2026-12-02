# ADR 0022 — Drugi backend dekodowania (HEVC i inne): plan Phase 03-B (D-063)

Status: **PROPONOWANY — niezatwierdzony; wymaga osobnej zgody właściciela** na każdą nową zależność. Data: 2026-12-02. Nic w tym ADR nie zostało zbudowane ani zainstalowane.

## Kontekst

REQ-PLY-11: obsługa popularnych formatów, w tym HEVC. Na maszynie testowej Media Foundation nie dekoduje HEVC (0xC00D5212); H.264 natywnie, VP9/AV1 przez dekodery rozszerzeń (jeśli zainstalowane). Lokalnie jest FFmpeg n8.1.3 w wariancie LGPL ze współdzielonymi bibliotekami (`version3`, bez `gpl`, bez `nonfree`) — używany dotąd wyłącznie jako narzędzie weryfikacyjne poza repozytorium.

## Opcje

| Opcja | Zalety | Koszty / ryzyka |
|---|---|---|
| A. Zostać przy MF; HEVC → komunikat | zero nowych zależności | nie spełnia REQ-PLY-11; klipy HEVC bez odtwarzania |
| B. FFmpeg LGPL (DLL współdzielone) przez **własne, wąskie FFI** (`avformat`/`avcodec`/`avutil`/`swresample`, kilkanaście funkcji) | mały, audytowalny zakres; brak crate'ów | `unsafe` (ADR + inwentarz), DLL do dystrybucji (obowiązki LGPL: dynamiczne łączenie, zachowanie licencji, wersja i źródła, możliwość wymiany), HEVC objęty patentami (kwestia prawna dla właściciela), seek: znany problem otwartego GOP (L-42) |
| C. Powiązania `ffmpeg-next`/`ffmpeg-sys` | gotowe API | duża powierzchnia `unsafe`, kompilacja zależna od zainstalowanego FFmpeg, łańcuch zależności do rejestru; wersje i licencje do weryfikacji |
| D. Rozszerzenie MF „HEVC Video Extensions” (Microsoft Store) | natywne dekodowanie, możliwe sprzętowe | zależy od instalacji u użytkownika; poza naszą kontrolą; zmiana stanu systemu |

## Rekomendacja (do decyzji koordynatora i właściciela)

Phase 03-B: **opcja B w osobnym procesie** (`mf-decoder.exe`, por. ADR 0020 §4), dzięki czemu awaria natywna nie zabija okna, a DLL są poza procesem UI. Zakres zadania: dokładne wersje (n8.1.3 lub nowsza), źródło pobrania i skróty, pliki licencji, test „bez GPL/nonfree” (flagi konfiguracji), DLL **nie** w repozytorium (lokalna ścieżka konfigurowana, `docs/DEPENDENCIES.md`), pomiar seeku na otwartym GOP, pomiar pamięci/CPU dekodowania programowego 1080p/1440p/4K, kontrola wyniku względem referencji. Do tego czasu klipy HEVC są jawnie oznaczone jako nieobsługiwane. Odtwarzanie H.264 wielościeżkowe **nie** zależy od tego ADR.

## Konsekwencje

Brak zmian w kodzie Task 011. Odtwarzacz zachowuje bramkę „tylko H.264” z komunikatem wskazującym Phase 03-B.
