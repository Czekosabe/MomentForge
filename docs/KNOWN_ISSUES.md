# KNOWN_ISSUES — błędy, ograniczenia i ryzyka

Źródło prawdy dla ryzyk (R-xx), ograniczeń środowiska (L-xx) i błędów (B-xx). Stan na **2026-11-30 (Phase 00)**: brak kodu → brak błędów aplikacji (B-xx: pusto). Ryzyka powstały z analizy ([RESEARCH.md](RESEARCH.md)) i audytu ([ENVIRONMENT.md](ENVIRONMENT.md)); żadne nie zostało jeszcze zmierzone ani rozstrzygnięte. Plan weryfikacji: [ROADMAP.md](ROADMAP.md).

Skala: Prawdopodobieństwo (P) i Wpływ (W): N/Ś/W (niskie/średnie/wysokie) — **oceny eksperckie, nie pomiary**.

## Rejestr ryzyk i niewiadomych

| ID | Opis | P/W | Potencjalne konsekwencje | Proponowane zabezpieczenia | Weryfikacja (PoC/faza) |
|---|---|---|---|---|---|
| R-01 | Process loopback (WASAPI) może zachowywać się niestabilnie: aktywacja zależna od PID, restart aplikacji, procesy potomne, niespójna dokumentacja minimalnej wersji (20348 vs 20438) | Ś/W | brak dźwięku aplikacji, cisza w nagraniu, brak wsparcia Windows 10 | identyfikacja aplikacji niezależna od PID (reguły + monitor startu procesów + reaktywacja), watchdog ciszy, fallback loopback urządzenia (z ostrzeżeniem o miksie) | P01-B: nagrywanie ≥ 3 aplikacji, restart aplikacji w trakcie, drzewo procesów przeglądarki/Discorda |
| R-02 | Dryf i niezgodność zegarów (wiele urządzeń, loopback, WGC), utrata pakietów, zmiana częstotliwości próbkowania | W/W | desynchronizacja A/V narastająca z czasem, trzaski | wspólna podstawa QPC, adaptacyjny resampling, wstawianie ciszy, metryki dryfu | P01-C: test „klaps” 1 h i 2 h; limit ±40 ms (propozycja) |
| R-03 | Laptop hybrydowy (iGPU AMD podpięte do panelu + RTX 3060): kopie klatek między adapterami, różny adapter capture vs encode; nieznany MUX | W/W | wyższe użycie PCIe/pamięci, spadek FPS gry, niższa niezawodność capture | pomiar ścieżek (capture na adapterze wyjścia, encode na adapterze gry vs iGPU), jawne wskazywanie adaptera, licznik kopii | P01-A/D: matryca {adapter capture × adapter encode}, pomiar kosztów i FPS gry |
| R-04 | Anti-cheat/tryb fullscreen exclusive: WGC nie przechwytuje FSE; część AC może flagować użycie WGC; brak jednoznacznych danych dla Vanguard/EAC/BattlEye | W/W | brak obrazu, czarny ekran, ryzyko blokady konta użytkownika | wyłącznie udokumentowane API; brak hooków; komunikaty i tryb fallback (DXGI DD / okno); lista zgodności testowana per gra; **nie** obchodzimy AC | P01-A: testy na grach wskazanych przez właściciela (zgoda), dokumentacja wyników |
| R-05 | Brak ścieżki zero-copy HW decode → tekstura UI (wgpu/D3D11 interop) | Ś/W | wyższe CPU/RAM/VRAM, kopie klatek, spadek płynności w odtwarzaczu | pula tekstur, jedna kopia GPU→GPU akceptowalna po pomiarze, libmpv jako odniesienie | P01-G |
| R-06 | Enkodery HW różnią się kontrolą bitrate (CQP/VBR/CBR, lookahead, HRD) → rozmiar nieprzewidywalny; „2 GB vs 300 MB” może wynikać z trybu jakości | W/W | złamanie REQ-SIZE/EXP, niezaufanie użytkownika | macierz trybów per enkoder, estymator z przedziałem, twarda weryfikacja pliku w eksporcie, ograniczone ponowienia | P01-D (macierz), Phase 05/06 |
| R-07 | Skalowanie liczby ścieżek audio (CPU kodowania Opus/AAC, kontener, odtwarzacze) | Ś/Ś | limity praktyczne, glitche | pomiar limitów (REQ-AUD-03: brak limitu *sztucznego*), ostrzeżenie przy zbliżaniu się do limitów mierzalnych | P01-C/E: N = 1…16+ źródeł |
| R-08 | Wpływ nagrywania na FPS/frametime gry | Ś/W | niższy FPS, szarpanie | kodowanie HW, brak kopii CPU, niski priorytet wątków, pomiary PresentMon | P01-A/D + Phase 08 |
| R-09 | Kod natywny (FFmpeg/COM/sterowniki) przy plikach uszkodzonych lub błędnych sterownikach: crash, wyciek | W/W | crash aplikacji (jak w GG), wyciek RAM/VRAM | proces pomocniczy dla probe/decode, fuzzing/korpus uszkodzonych plików, limity i watchdog | P01-F (koszt izolacji), Phase 02/03 |
| R-10 | Nieograniczony wzrost buforów/cache przez błąd projektowy | Ś/W | wyciek-podobny wzrost RAM | każda struktura z limitem+metryką+testem (ARCHITECTURE §5), test kontrolny „celowy wyciek” | od P01; Phase 08 |
| R-11 | Licencje/patenty: FFmpeg LGPL vs GPL (x264/x265), `--enable-nonfree`, libmpv GPL, Slint (GPL/Royalty-free z atrybucją), patenty H.264/HEVC; licencja aplikacji nieustalona | Ś/W | niemożność dystrybucji, obowiązki otwarcia kodu | własny build FFmpeg LGPL, `cargo deny`, ADR 0003 z decyzją właściciela, konsultacja prawna przed wydaniem | ADR 0003 przed Phase 09; zalążek w P01-D |
| R-12 | Tylko jedna konfiguracja testowa (AMD Ryzen + NVIDIA RTX 3060 Laptop, Win 11); brak Intel QSV, AMD dGPU, Windows 10 | W/Ś | błędy na innym sprzęcie | jawny zakres wsparcia w dokumentacji, detekcja możliwości przez próbne otwarcie enkodera, prośba o testerów z innym sprzętem | Phase 08/09 |
| R-13 | Instant Replay: wybór RAM/dysk/hybryda, pełny dysk, spójność segmentów po awarii, format (MKV/fMP4) | Ś/W | utrata klipów, wzrost zużycia | pomiary, manifest segmentów, pinning, atomowe zapisy, test kill | P01-E, Phase 07 |
| R-14 | Brak toolchaina Rust; VS 2019 (MSVC 14.29) zamiast nowszych narzędzi; SDK 10.0.19041 bez nowszych nagłówków | Ś/Ś | opóźnienie startu Phase 01, problemy z linkowaniem/zależnościami natywnymi | instalacja rustup po zgodzie, test linkowania na początku Phase 01, ewentualnie VS Build Tools 2022 / SDK ≥ 22000 | start Phase 01 |
| R-15 | Analiza Phase 00 oparta o fragmenty wyników wyszukiwania (nie pełny odczyt źródeł); numery wersji bibliotek niezweryfikowane; część twierdzeń `[WIEDZA-WŁASNA]` | Ś/Ś | błędne wybory | **zasada D-013:** przed każdym PoC przeczytać pełną dokumentację pierwotną używanych API/bibliotek i odnotować to w [RESEARCH.md](RESEARCH.md#rejestr-dokumentacji-pierwotnej-przed-poc); wynik wyszukiwania ≠ odczyt źródła; niedostępność źródła oznaczać jawnie | P01 (przed każdym PoC) |
| R-16 | Środowisko z wirtualnymi urządzeniami audio (Sonar, Voicemod, VB-Cable) + działające procesy SteelSeries: podwójne nagranie, zmiany domyślnych urządzeń, zakłócenia pomiarów | Ś/Ś | zdublowany dźwięk, mylące wyniki | wykrywanie powiązań źródeł (REQ-AUD-07), protokół pomiaru z zamkniętym GG, test w obecności Sonar | P01-B/C |
| R-17 | Złożoność wieloprocesowa (IPC, cykle życia, debugowanie) vs korzyść izolacji | Ś/Ś | większa złożoność i błędy | wprowadzać tylko wg ADR z pomiarami; typowany protokół; watchdog | P01-F |
| R-18 | Framework UI: wydajność timeline/dużych list, wideo jako tekstura, IME/dostępność, licencja (Slint), dojrzałość (iced) | Ś/W | przebudowa UI, zła responsywność | PoC z kryteriami (virtual grid 50k, wideo, timeline), porównanie 2 frameworków | P01-H |
| R-19 | **Pojedyncza konfiguracja środowiska testowego:** szczegóły stanu systemu operacyjnego (wersja szczegółowa, poprawki) są zapisywane wyłącznie w lokalnych metadanych pomiarów i nie są publikowane | W/Ś | wyniki pomiarów ważne tylko dla tej konfiguracji (zmiana wersji Windows/sterowników zmienia API przechwytywania, audio, GPU) | `os_build` w metadanych każdego pomiaru (lokalnie); po zmianie konfiguracji powtórzyć pomiary bazowe; testowanie wsparcia na aktualnej wersji Windows 11 przed Phase 09; w testach używamy wyłącznie własnych procesów testowych | przy każdym pomiarze (metadane); Phase 08/09 (test na aktualnym Windows 11) |

## Ograniczenia środowiska i narzędzi (L-xx)

| ID | Ograniczenie | Skutek / obejście |
|---|---|---|
| L-01 | Brak Rust/Cargo/rustup na laptopie ([ENVIRONMENT.md §6](ENVIRONMENT.md#6-narzędzia-deweloperskie)) | Kontrole kodu `BLOCKED` do instalacji (wymaga zgody) |
| L-02 | Lokalny FFmpeg (Gyan „full”) to build **GPL** | Tylko narzędzie dev/wyrocznia testowa; nie dystrybuować |
| L-03 | Git 2.38.1 (stary) | Wystarczający do Phase 00; aktualizacja opcjonalna |
| L-04 | Odczyt dokumentacji online przez wyniki wyszukiwania (nie pełne strony) | Patrz R-15 |
| L-05 | Testy enkoderów syntetyczne (otwarcie enkodera, nie wydajność/jakość); `-hwaccel` exit 0 nie dowodzi użycia sprzętu | Pomiar rzeczywisty w P01 |
| L-06 | Brak PresentMon | Instalacja po zgodzie (Phase 01) |

## Błędy aplikacji (B-xx)

Brak — aplikacja nie istnieje.

## Rozbieżności wykryte między raportami a rzeczywistością

Brak (pierwsza sesja; brak poprzednich raportów).
