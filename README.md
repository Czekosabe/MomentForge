# MomentForge

![MomentForge](assets/branding/Logo%20MomentForge.png)

**MomentForge** to projektowana, lekka, lokalna aplikacja dla Windows 11 (pisana w Rust) do zarządzania nagraniami wideo: przeglądania biblioteki klipów, odtwarzania, edycji i eksportu, z opcjonalnym modułem nagrywania gier. Działa w całości na Twoim komputerze: bez konta, bez telemetrii, bez chmury.

> **Stan: wczesny etap badawczy. To nie jest jeszcze aplikacja, którą można zainstalować i używać.** Repozytorium zawiera dokumentację, decyzje projektowe i kod eksperymentalny (prototypy), które mierzą, co jest technicznie możliwe. Nie ma instalatora ani wydania (Releases).

## Do czego MomentForge ma służyć

- Szybka biblioteka klipów, która nie zacina się przy dużej liczbie plików.
- Odtwarzacz z wieloma ścieżkami dźwięku (bez ograniczenia ich liczby) i niezależnym miksowaniem.
- Edycja niedestrukcyjna: oryginalne nagrania nigdy nie są nadpisywane.
- Eksport z kontrolą rozmiaru pliku (np. pod limit wysyłania w komunikatorach).
- Opcjonalne nagrywanie i Instant Replay. Aplikacja ma być w pełni użyteczna **bez** modułu nagrywania.
- Niezależność od innych programów: bez kodu i zasobów SteelSeries GG, bez zależności od SteelSeries Sonar.

Zasady, które obowiązują cały projekt (stabilność przed liczbą funkcji, wydajność tylko z pomiarów, brak nieograniczonych kolejek i cache), opisuje [PROJECT_VISION](docs/PROJECT_VISION.md).

## Aktualny stan rozwoju

Stan na **2026-12-02**. Projekt jest w fazie 01 („Technical Proof of Concept”), która **nie jest ukończona**. Źródło prawdy: [PROJECT_STATE](docs/PROJECT_STATE.md).

### Ukończone

- Fundament projektu: dokumentacja, wymagania, architektura wstępna, plan faz, bramki jakości (faza 00, zamknięta i zatwierdzona).
- Lokalne bramki jakości (formatowanie, lint, testy, audyt zależności i licencji, kontrola unsafe) uruchamiane na komputerze autora, **bez zdalnego CI**.

### Eksperymentalne (prototypy z pomiarami, nie funkcje produktu)

| Obszar | Co sprawdzono | Ważne ograniczenia |
|---|---|---|
| Przechwytywanie obrazu (Windows Graphics Capture, DXGI) | Własne okno testowe i jeden monitor; izolacja w osobnym procesie roboczym | Brak testów na grach, w pełnym ekranie wyłącznym i z anty-cheatem |
| Kodowanie sprzętowe H.264 | Ścieżki NVENC (NVIDIA) i AMD VCN przez Media Foundation | Para AMD→AMD nie jest kwalifikowana do automatycznego wyboru; część scenariuszy ma zachowany wynik FAIL |
| Odtwarzanie i miksowanie | Dekodowanie sprzętowe H.264, dokładne przewijanie, miksowanie 1–8 ścieżek | Bez okna odtwarzacza i bez urządzenia audio w tym PoC; HEVC nieobsługiwane przez ten backend na testowej maszynie; test cyklu życia L38-B ma zachowany wynik FAIL |
| Interfejs i wirtualizacja listy | Okno egui/eframe, lista do 50 000 **syntetycznych** wpisów, miniaturki | To nie jest biblioteka na prawdziwych plikach; zużycie pamięci 400–660 MiB jest znanym ryzykiem |
| Biblioteka klipów (Phase 02-A) | Foldery → indeks SQLite → metadane → lista/siatka, sortowanie, filtry, miniatury, odtwarzanie H.264 bez dźwięku; 50 000 rekordów w SQLite i 1000 rzeczywistych plików testowych | **Opublikowana jako checkpoint rozwojowy — nie ukończony ani zweryfikowany fundament produkcyjny.** Dwa wyniki FAIL (pamięć: LIB-12, LIB-14), pierwszy ekran bez miniatur nie zmierzony, brak oceny wizualnej, brak dźwięku, HEVC, edytora i eksportu — [raport](docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md) |

### Planowane (jeszcze nieimplementowane)

Dopracowanie biblioteki (proces pomocniczy dla miniatur, natywny wybór folderu, watcher), odtwarzacz w oknie z dźwiękiem, edytor wielofragmentowy, silnik eksportu, produkcyjny moduł nagrywania, Instant Replay, instalator i aktualizacje. Szczegóły i zależności: [ROADMAP](docs/ROADMAP.md).

## Roadmapa

| Faza | Zakres | Status |
|---|---|---|
| 00 | Fundament projektu | Zamknięta |
| 01 | Prototypy techniczne (przechwytywanie, kodowanie, odtwarzanie, UI) | W toku, nieukończona |
| 02 | Rdzeń multimediów i biblioteka | Faza 02-A opublikowana jako checkpoint rozwojowy; nieukończona (kryteria pamięci LIB-12 i LIB-14: FAIL) |
| 03 | Odtwarzacz | Planowana |
| 04 | Edytor klipów | Planowana |
| 05 | Silnik eksportu | Planowana |
| 06 | Silnik nagrywania | Planowana |
| 07 | Instant Replay | Planowana |
| 08 | Wydajność i niezawodność | Planowana |
| 09 | Wydanie i integracje | Planowana |

Kolejna faza zaczyna się dopiero na osobne zadanie zatwierdzone przez właściciela.

## Wybrane potwierdzone wyniki pomiarów (z ograniczeniami)

Wszystkie liczby pochodzą z rzeczywistych uruchomień na jednym laptopie (Ryzen 5 5600H, RTX 3060 Laptop + iGPU AMD, Windows 11), na materiałach **syntetycznych**, z zamrożonym buildem i manifestem plików. Surowe wyniki leżą lokalnie, poza repozytorium. Nie są to benchmarki gotowego produktu ani porównanie z innymi programami.

| Co | Wynik | Ograniczenia metodologii |
|---|---|---|
| Przechwytywanie okna 1080p60, 10 min | 99,994% unikalnych klatek | Własne okno testowe, jedno urządzenie |
| Dekodowanie 1080p60 H.264, 300 s | 0 klatek spóźnionych, dekodowanie sprzętowe potwierdzone licznikami silników GPU | „Prezentacja” = konwersja do powierzchni poza ekranem, bez fizycznego wyświetlenia |
| Dokładne przewijanie (seek) | p95 = 114 ms, 0 błędnych klatek | Pliki syntetyczne o znanej strukturze |
| Lista 50 000 syntetycznych wpisów | p99 interwału klatki 7,8 ms przy 144 Hz, 28 narysowanych kart | Dane sztuczne w pamięci, nie prawdziwa biblioteka; podgląd wideo skalowany do 960×540 |

Biblioteka (Phase 02-A, checkpoint rozwojowy): 1000 rzeczywistych plików testowych — pierwsza strona 757 ms, przewijanie z medianą odstępu klatek 6,9 ms (monitor 144 Hz); 50 000 rekordów w SQLite — zapytania P95 ≈ 80 ms; **ale** dekodowanie miniatur w procesie okna podnosi pamięć prywatną z ≈ 470 MiB do ≈ 1,1 GiB (dwa kryteria pamięci mają status FAIL). Szczegóły i ograniczenia: [raport fazy](docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md).

Nie deklarujemy, że MomentForge jest szybszy lub lżejszy od jakiegokolwiek innego programu. Takie twierdzenie wymaga osobnego benchmarku porównawczego.

## Wymagania środowiskowe (dla deweloperów)

- Windows 11 (rozwój i pomiary na Windows 11), karta graficzna z obsługą Direct3D 11.
- Rust w dokładnie przypiętej wersji (`rust-toolchain.toml`), narzędzia budowania MSVC.
- PowerShell 7 (`pwsh`) do skryptów.
- Opcjonalnie lokalnie: `cargo-audit`, `cargo-deny` (bramka pełna) oraz FFmpeg wyłącznie do generowania plików testowych. **Żadne biblioteki FFmpeg nie są dołączone do repozytorium.**

## Uruchomienie bramek jakości

Kompletna i zweryfikowana jest uruchamialna lokalnie kontrola jakości. Prototypy mają własne, bardziej złożone procedury pomiarowe (wymagają sprzętu, materiałów testowych i czasu), dlatego nie podajemy tu uproszczonej instrukcji ich uruchamiania; opisują je raporty w [docs/phases/](docs/phases/).

```powershell
. .\scripts\env.ps1                                  # tylko bieżąca sesja: dodaje Rust do PATH
pwsh -File scripts/quality.ps1                       # szybka bramka kodu i dokumentacji (tryb quick)
pwsh -File scripts/quality.ps1 -Mode full -Strict    # pełna bramka (build/testy release, audyt zależności i licencji)
pwsh -File scripts/check-docs.ps1 -Mode All          # kontrola dokumentacji
pwsh -File scripts/check-no-workflows.ps1            # kontrola braku zdalnego CI w drzewie
```

Wszystkie kompilacje, testy i pomiary wykonywane są **lokalnie**; projekt nie używa GitHub Actions ani innego zdalnego CI/CD. Szczegóły: [QUALITY_GATES](docs/QUALITY_GATES.md).

## Dokumentacja

| Chcę… | Dokument |
|---|---|
| zrozumieć cel i zasady | [PROJECT_VISION](docs/PROJECT_VISION.md) |
| zobaczyć wymagania | [REQUIREMENTS](docs/REQUIREMENTS.md), [FEATURE_BACKLOG](docs/FEATURE_BACKLOG.md) |
| poznać architekturę (koncepcja) | [ARCHITECTURE](docs/ARCHITECTURE.md) |
| zobaczyć plan i stan | [ROADMAP](docs/ROADMAP.md), [PROJECT_STATE](docs/PROJECT_STATE.md) |
| ryzyka i ograniczenia | [KNOWN_ISSUES](docs/KNOWN_ISSUES.md) |
| wyniki pomiarów i metodologia | [PERFORMANCE](docs/PERFORMANCE.md), [TESTING](docs/TESTING.md) |
| decyzje | [DECISIONS](docs/DECISIONS.md), [ADR](docs/adr/README.md) |
| zasady pracy | [CLAUDE.md](CLAUDE.md), [AGENTS.md](AGENTS.md) |

Logo: `assets/branding/Logo MomentForge.png` (przezroczyste tło, biały napis „Moment”, poprawnie wyświetla się na ciemnym tle, zob. [BRANDING](docs/BRANDING.md)).

## Licencja

**Licencja projektu nie została jeszcze wybrana** (decyzja właściciela, [D-011](docs/DECISIONS.md)). Kod jest widoczny publicznie, ale **publiczne repozytorium nie jest tym samym co projekt open source**: bez licencji obowiązują wszystkie prawa zastrzeżone i nie udzielono prawa do używania, kopiowania ani modyfikowania kodu. MomentForge **nie jest** obecnie projektem open source. Zależności zewnętrzne zachowują własne licencje (wykaz: [DEPENDENCIES](docs/DEPENDENCIES.md)).
