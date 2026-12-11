# PHASE 00 — Project Foundation (raport fazy)

**Data:** 2026-11-30 · **Wykonawca:** Claude Code · **Status: ZAMKNIĘTA — zatwierdzona przez koordynatora, data zamknięcia 2026-11-30** (po wykonaniu kontroli zamykających z Task 002, zob. §Zamknięcie Phase 00). Plan fazy: [ROADMAP.md](../archive/2026-12-11/ROADMAP-to-2026-12-11.md#phase-00--project-foundation).

> Uwaga o zapisach historycznych: sekcje „Wyniki bramek” i „Propozycja Phase 01” poniżej opisują stan z pierwszej sesji (Task 001) i **nie są przepisywane**; zmiany po przeglądzie koordynatora opisuje §Zamknięcie Phase 00 oraz dokumenty źródłowe (DECISIONS, ENVIRONMENT, QUALITY_GATES).

## Zakres wykonany

1. Inspekcja katalogu: jedyny istniejący plik — logo; brak Git (również w katalogach nadrzędnych: `D:\Miki\Programowanie`, `D:\Miki`, `D:\` bez `.git`).
2. Weryfikacja logo (tylko odczyt): PNG, 1254×1254, 450 786 B, przezroczyste tło; hash zapisany w [BRANDING.md](../BRANDING.md).
3. `git init -b main` (lokalnie; bez zdalnego, bez commitów).
4. Dokumentacja trwała wg struktury z zadania, z treścią merytoryczną i jednym źródłem prawdy per kategoria ([AGENTS.md §2](../../AGENTS.md)).
5. Audyt środowiska (nieinwazyjny) + syntetyczne testy enkoderów/dekoderów FFmpeg: [ENVIRONMENT.md](../ENVIRONMENT.md).
6. Analiza technologii z etykietami fakt/hipoteza/rekomendacja i źródłami: [RESEARCH.md](../RESEARCH.md).
7. Analiza Rust Anything na podstawie odczytu publicznych plików repozytorium: [RESEARCH.md](../RESEARCH.md#analiza-rust-anything-rekomendacja-nie-wykorzystywać), [ADR 0002](../adr/0002-rust-anything.md).
8. Wstępna architektura, roadmapa, strategia testów i wydajności, bramki: [ARCHITECTURE.md](../ARCHITECTURE.md), [ROADMAP.md](../ROADMAP.md), [TESTING.md](../TESTING.md), [PERFORMANCE.md](../PERFORMANCE.md), [QUALITY_GATES.md](../QUALITY_GATES.md).
9. Bramka dokumentacyjna `scripts/check-docs.ps1`.

**Poza zakresem / celowo niewykonane:** kod, instalacje (Rust, PresentMon…), przechwytywanie ekranu/audio/mikrofonu, uruchamianie gier/GG, `rust-anything setup`, benchmarki, commity, push.

## Utworzone pliki

Katalog główny: `CLAUDE.md`, `AGENTS.md`, `README.md`, `CHANGELOG.md`, `.gitignore`.
`docs/`: `PROJECT_VISION.md`, `REQUIREMENTS.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `PROJECT_STATE.md`, `HANDOFF.md`, `DECISIONS.md`, `QUALITY_GATES.md`, `PERFORMANCE.md`, `TESTING.md`, `KNOWN_ISSUES.md`, `ENVIRONMENT.md`, `BRANDING.md`, `RESEARCH.md`.
`docs/adr/`: `README.md`, `0001-record-architecture-decisions.md`, `0002-rust-anything.md`, `0003-licensing-policy.md`, `0004-technology-direction.md`.
`docs/phases/`: `PHASE_00_FOUNDATION.md` (ten plik).
`scripts/`: `check-docs.ps1`.
Zmodyfikowane istniejące pliki: **brak** (logo nietknięte).

## Wnioski kluczowe

- Środowisko: Ryzen 5 5600H + RTX 3060 Laptop (6 GiB) + iGPU AMD, 31 GiB RAM, 2× NVMe, Windows 11; **brak Rust**; FFmpeg 8.1 (GPL, dev). NVENC/AMF H.264+HEVC otwierają się, AV1 encode niedostępny.
- Kierunek techniczny (rekomendacja, nie decyzja): WGC + DXGI DD fallback; WASAPI process loopback; FFmpeg LGPL; MKV/MP4; egui kandydat UI; SQLite; izolacja ryzykownych komponentów do rozstrzygnięcia PoC ([ADR 0004](../adr/0004-technology-direction.md)).
- Rust Anything: nie wykorzystywać (ADR 0002).
- Największe niewiadome: process loopback i niezawodność identyfikacji aplikacji, dryf A/V, układ hybrydowy GPU, kontrola rozmiaru enkoderów HW, zero-copy w odtwarzaczu, licencje ([KNOWN_ISSUES.md](../KNOWN_ISSUES.md#rejestr-ryzyk-i-niewiadomych)).

## Wyniki bramek

Wykonanie: `pwsh -NoProfile -File scripts/check-docs.ps1` (2026-11-30) → **kod wyjścia 0**; `SUMMARY: PASS=8 FAIL=0 BLOCKED=0 NOT RUN=2`.

| ID | Status | Dowód / uwagi |
|---|---|---|
| G0-01 | PASS | 21 wymaganych plików + `docs/adr/`, `docs/phases/`, 4 ADR |
| G0-02 | PASS | 24 pliki `.md`, brak markerów pustych szablonów; próg 1200 B nie dotyczy `CHANGELOG.md` i `docs/adr/README.md` (jawnie w skrypcie) |
| G0-03 | PASS | 153 linki względne, wszystkie pliki i kotwice istnieją |
| G0-04 | PASS | logo PNG, SHA-256 `DCB6871F…DBD9` zgodny ze skryptem i BRANDING.md |
| G0-05 | PASS | `git check-ignore`: ignorowane nagrania/cache/logi/sekrety (8 wzorców), nieignorowane logo/docs/`Cargo.lock` (5 ścieżek) |
| G0-06 | PASS | brak `*.rs` i `*.toml` |
| G0-07 | PASS | brak zdalnych repo; liczba commitów 0 = deklaracja w PROJECT_STATE |
| G0-08 | PASS | wszystkie użyte R-xx (18 zdefiniowanych), REQ/NO-* (69), D-xxx (11) istnieją |
| G0-09 | PASS (ręczny przegląd) | `PERFORMANCE.md` §7 = „Brak pomiarów”; budżety §3 jawnie „PROPOZYCJE”; jedyne liczby techniczne to wyniki syntetycznych testów możliwości FFmpeg w ENVIRONMENT.md, opisane jako takie |
| G0-10 | PASS (ręczny przegląd) | PROJECT_STATE/HANDOFF/raport zgodne z rzeczywistością: `git status` = repo bez commitów, wszystkie pliki niezaśledzone; brak kodu; logo bez zmian |

**Weryfikacja samej bramki (test negatywny):** na kopii w katalogu roboczym wstrzyknięto: zepsutą kotwicę, marker pustego szablonu, odwołania do niezdefiniowanych identyfikatorów ryzyka i decyzji, zmienione logo, plik `.rs` → skrypt zwrócił FAIL dla G0-02/03/04/06/08 (kod wyjścia 1). Kopię usunięto. W trakcie pracy bramka wykryła też 2 realne defekty (link do logo z `%20` — błąd checkera; zbyt krótki CHANGELOG — próg doprecyzowano), poprawione bez osłabiania pozostałych kontroli.

Bramki kodu Q-01…Q-16 ([QUALITY_GATES.md §3](../QUALITY_GATES.md#3-bramka-kodu--scriptsqualityps1-quality-gate-v1-zaimplementowana-w-p01-0)): **N/A w Phase 00** (brak kodu); dodatkowo **BLOCKED** do czasu instalacji Rust (brak `cargo`) — to nie jest zaliczenie.

## Decyzje

- **Podjęte (organizacyjne):** D-001 język dokumentacji; D-002 lokalne repo; D-003 statusy; D-004 źródła prawdy.
- **Rekomendowane (czekają na zatwierdzenie):** D-005 Rust Anything — nie wykorzystywać; D-006 polityka licencyjna FFmpeg; D-007 kierunek techniczny.
- **Otwarte:** D-008 granica procesów; D-009 UI/odtwarzacz/format segmentów/RAM-vs-dysk; D-010 instalacja Rust; D-011 licencja aplikacji.
Rejestr: [DECISIONS.md](../DECISIONS.md).

## Propozycja Phase 01

**Nie rozpoczynać bez osobnego zadania.** Cel: rozstrzygnąć największe niewiadome ograniczonymi PoC (kod w `poc/`, jednorazowy, oznaczony jako nieprodukcyjny). Każde PoC: protokół z [PERFORMANCE.md](../PERFORMANCE.md), wyniki z datą/sprzętem/poleceniem, ADR z rozstrzygnięciem. Liczby poniżej to **proponowane kryteria akceptacji** do zatwierdzenia przez koordynatora — nie wyniki.

**Warunki wstępne:** zgoda właściciela na instalację Rust (`rustup`, `stable-x86_64-pc-windows-msvc`, `clippy`, `rustfmt`) i narzędzi pomiarowych (PresentMon); zgoda na krótkie nagrywanie własnego ekranu/dźwięku testowego; zamknięcie GG/Sonar podczas pomiarów (lub świadome odnotowanie); wskazanie 1–2 gier testowych.

| Kolejność | PoC | Zakres | Mierzalne kryteria akceptacji (propozycja) | Rozstrzyga |
|---|---|---|---|---|
| 0 | **P01-0** Toolchain i szkielet pomiarowy | instalacja Rust, test linkowania MSVC 14.29, workspace `poc/`, harness próbkowania zasobów (private bytes, handles, GPU per PID) z testem „celowy wyciek” | `cargo build` + `clippy` + `fmt --check` = PASS; harness wykrywa wstrzyknięty wyciek ≥ 1 MiB/min | R-14, metodologia §5 |
| 1 | **P01-A** Capture obrazu | WGC (okno + monitor) i DXGI DD; tekstura D3D11; matryca adapterów (iGPU/dGPU) | 1080p60 przez 10 min: ≥ 99,5% klatek dostarczonych (dla gry testowej), brak wzrostu RAM/VRAM w trendzie; zmierzony koszt kopii (liczba kopii, MB/s PCIe/CPU) dla każdej kombinacji adapterów; lista zachowań dla FSE i okna borderless | R-03, R-04, R-08 |
| 2 | **P01-D** Enkodery HW | NVENC i AMF (H.264, HEVC) z wejściem D3D11; tryby: CQP, VBR (limit), CBR; Media Foundation jako odniesienie | 1080p60 w czasie rzeczywistym; CPU ≤ 10% całk.; macierz „tryb × rozmiar pliku dla 2 klipów (prosty/dynamiczny, 4 min)” z rozrzutem; potwierdzone użycie silnika Video Encode (liczniki GPU) | R-06, REQ-SIZE |
| 3 | **P01-B** Process loopback | 3 aplikacje + drzewo procesów (przeglądarka, Discord) + mikrofon; restart aplikacji; obecność Sonar/Voicemod/VB-Cable | każdy proces nagrany do osobnego pliku WAV bez przesłuchu (korelacja ścieżek < próg do ustalenia); po restarcie aplikacji źródło wraca ≤ 3 s bez restartu PoC; brak podwójnego nagrania (REQ-AUD-07) | R-01, R-16 |
| 4 | **P01-C** Synchronizacja i skalowanie audio | wiele źródeł → wspólna podstawa QPC; resampling; test „klaps”; N = 1,2,4,8,16 źródeł | dryf A/V ≤ ±40 ms po 1 h (cel 2 h) i nie narastający; CPU/RAM vs N zmierzone; wskazanie praktycznego limitu N (REQ-AUD-03) | R-02, R-07 |
| 5 | **P01-E** Mux i bufor replay | MKV vs fMP4; wiele ścieżek; zapis segmentów RAM/dysk/hybryda; kill procesu w trakcie | po `kill` odzyskane ≥ 95% nagrania i plik odtwarzalny (`ffprobe`/dekod bez błędów krytycznych) w ≥ 9/10 prób; pamięć bufora ograniczona (plateau); wybór RAM/dysk/hybryda z uzasadnieniem pomiarowym | R-13, REQ-REP-06 |
| 6 | **P01-F** Izolacja procesowa | probe/decode w procesie pomocniczym vs w procesie; opcjonalnie recorder host | narzut IPC (opóźnienie, CPU) zmierzony; crash procesu pomocniczego (wstrzyknięty) nie zabija UI w 10/10 prób; rekomendacja granicy | R-09, R-17 |
| 7 | **P01-G** Odtwarzanie i mixer | FFmpeg HW decode → tekstura; mixer N ścieżek z gain/mute/solo; libmpv jako odniesienie | seek p95 i czas do pierwszej klatki zmierzone; 4K60 H.264/HEVC bez dropów na dev-laptopie lub raport granicy; N = 8 ścieżek audio jednocześnie bez glitchy; liczba kopii klatki opisana | R-05, REQ-PLY-04 |
| 8 | **P01-H** UI | egui(wgpu) (i opcjonalnie Slint): wideo-tekstura, wirtualna siatka 50 000 elementów, prosty timeline | idle CPU < 1%, RAM zmierzony; przewijanie siatki ≥ 60 FPS; startup zmierzony; wniosek licencyjny dla Slint do decyzji właściciela | R-18, R-11 |
| 9 | **P01-Z** Podsumowanie | skonsolidowane wyniki, aktualizacja RESEARCH/ARCHITECTURE/KNOWN_ISSUES, ADR-y | każdy R-01…R-18 oznaczony: rozstrzygnięty / nadal otwarty z uzasadnieniem; bramki kodu Q-01…Q-04 (+Q-11, Q-16) PASS; `scripts/quality.ps1` zaimplementowany i uruchomiony | — |

Kolejność uzasadnienie: najpierw narzędzia (0), potem rdzeń nagrywania obraz+enkoder (A, D) — największe ryzyko FPS i rozmiaru; audio (B, C) — krytyczna funkcja; zapis i odzyskiwanie (E); dopiero potem izolacja (F), odtwarzanie (G) i UI (H), których wybór zależy od wcześniejszych wyników. Czas/limit prób każdego PoC ustali zadanie.

## Zamknięcie Phase 00

Data zamknięcia: **2026-11-30**. Podstawa: przegląd koordynatora Phase 00 (wynik pozytywny pod warunkiem kontroli zamykających, Task 002).

| Kontrola zamykająca (Task 002) | Wynik |
|---|---|
| Protokół startu: katalog roboczy, odczyt dokumentacji, stan Git, porównanie raportu z rzeczywistością | wykonane; **brak rozbieżności** (zapis: [MANUAL_REVIEWS.md](../MANUAL_REVIEWS.md), G0-10) |
| Ponowne uruchomienie bramki dokumentacyjnej | wykonane; wynik: [§Wyniki ponownych kontroli](#wyniki-ponownych-kontroli) |
| Ręczne G0-09 i G0-10 | PASS z zapisem w [MANUAL_REVIEWS.md](../MANUAL_REVIEWS.md) (data, dowód, wynik) |
| Decyzje koordynatora zapisane (ADR 0001–0004, D-005…D-015) | wykonane: [DECISIONS.md](../DECISIONS.md), [ADR](../adr/README.md) |
| Poprawka: opis środowiska testowego | wykonana: [ENVIRONMENT.md](../ENVIRONMENT.md#1-system), [KNOWN_ISSUES.md](../KNOWN_ISSUES.md) R-19 |
| Poprawka: rozróżnienie poziomów weryfikacji sprzętowej V1–V5 | wykonana: [ENVIRONMENT.md §3.1](../ENVIRONMENT.md#31-wyniki-syntetycznych-testów-kodowaniadekodowania-ffmpeg-81-1080p60-testsrc2-2-s--null) |
| Poprawka: zasada dokumentacji pierwotnej (D-013) | wykonana: [RESEARCH.md](../RESEARCH.md#rejestr-dokumentacji-pierwotnej-przed-poc), [AGENTS.md](../../AGENTS.md) |
| Poprawka: bramki — tryb historyczny i aktualny, osobne raportowanie auto/ręcznych | wykonana: [QUALITY_GATES.md §2](../QUALITY_GATES.md#2-bramki-dokumentacyjne-scriptscheck-docsps1--dwa-jawne-zakresy-d-014), `scripts/check-docs.ps1` |
| Baseline Git | pierwszy commit lokalny `docs: establish MomentForge project foundation` za zgodą właściciela (D-012); hash w `docs/BASELINES.md` (tworzony po commicie) |

### Wyniki ponownych kontroli

Kandydat na baseline, przed commitem (2026-11-30): `pwsh -NoProfile -File scripts/check-docs.ps1 -Mode Historical -Candidate` → **kod wyjścia 0**.

- **AUTO — wykonano 8 kontroli** (G0-01…G0-08): PASS=8, FAIL=0 (27 plików `.md`, 184 linki względne i kotwice).
- **MANUAL — sprawdzono 2 zapisy** (G0-09, G0-10 w [MANUAL_REVIEWS.md](../MANUAL_REVIEWS.md)): PASS=2. Skrypt weryfikuje obecność i kompletność zapisu, nie jego treść.
- Wynik **nie** jest prezentowany jako „10/10 automatycznych PASS”: automatycznie wykonano osiem kontroli, dwie pozostałe to zapisy ręczne.

Kontrole stanu bazowego **nie są usuwane** — G0-06 („brak kodu”) działa nadal, ale względem baseline commita (tryb Historical), a nie bieżącego drzewa.

## Przekazanie

Punkt wznowienia: [HANDOFF.md](../HANDOFF.md). Stan: [PROJECT_STATE.md](../PROJECT_STATE.md).
