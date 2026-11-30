# ADR 0003 — Polityka licencyjna FFmpeg, kodeków i UI

Status: **Accepted jako kierunek polityki projektowej** (koordynator, Task 002, 2026-11-30). **To nie jest potwierdzenie pełnej zgodności prawnej przyszłego produktu.**
Data: 2026-11-30

## Kontekst
Dystrybucja aplikacji Windows z FFmpeg oraz ewentualnymi kodekami/UI podlega licencjom o różnych obowiązkach. Fakty (wg [FFmpeg Legal](https://www.ffmpeg.org/legal.html) i LICENSE — wynik wyszukiwania 2026-11-30, **nie pełny odczyt**; **nie porada prawna**): FFmpeg domyślnie LGPL v2.1+; `--enable-gpl` (m.in. libx264/libx265) czyni całość GPL; `--enable-nonfree` daje binarki niedystrybuowalne. Lokalny FFmpeg 8.1 (Gyan „full”) jest zbudowany z `--enable-gpl --enable-version3` ([ENVIRONMENT.md](../ENVIRONMENT.md#6-narzędzia-deweloperskie)). Slint: GPL-3.0 / Royalty-free 2.0 (z atrybucją `AboutSlint`) / komercyjna. libmpv: domyślnie GPLv2+, wariant LGPL możliwy. Szczegóły: [RESEARCH.md](../RESEARCH.md#licencje).

## Decyzja (zatwierdzony kierunek)
1. Preferowanym kierunkiem przyszłej dystrybucji jest **FFmpeg LGPL**.
2. Lokalny build GPL (Gyan „full”) — wyłącznie narzędzie deweloperskie i testowe, zgodnie z jego licencją; **jego binariów nie umieszczamy w repozytorium ani w przyszłym instalatorze**.
3. libx264/libx265 — poza głównym buildem; ewentualnie osobna decyzja.
4. Wszystkie zależności Rust przechodzą kontrolę licencji (`cargo deny` lub równoważna weryfikacja; do czasu instalacji narzędzia — ręczny wpis licencji w [DEPENDENCIES.md](../DEPENDENCIES.md)).

## Niezatwierdzone (otwarte)
- Konkretna konfiguracja budowania FFmpeg (flagi, lista komponentów, enkodery sprzętowe).
- Sposób linkowania (DLL vs statycznie) i obowiązki z tego wynikające.
- Kompletna lista komponentów dystrybuowanych z aplikacją; patenty H.264/HEVC.
- **Licencja samej aplikacji (D-011): decyzja otwarta.** Rekomendacja koordynatora: na obecnym etapie projekt prywatny, bez publikacji, z zastrzeżonymi prawami właściciela. Agent nie wybiera licencji MIT/Apache/GPL ani innej; **nie tworzy pliku `LICENSE`** nadającego uprawnienia osobom trzecim bez zgody właściciela.
- Przed Phase 09: przegląd prawny (obowiązki LGPL — m.in. możliwość podmiany biblioteki, prawa użytkownika do inżynierii wstecznej komponentów LGPL).

## Źródło do późniejszej weryfikacji
<https://ffmpeg.org/legal.html> — **do pełnego odczytu przed wyborem konfiguracji buildu** (zasada D-013). Wpływ dynamicznego linkowania na obowiązki — niezweryfikowane.
