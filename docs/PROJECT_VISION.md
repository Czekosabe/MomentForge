# PROJECT_VISION — cel i zasady nadrzędne

Źródło prawdy dla: celu projektu, genezy, zasad nienaruszalnych, zakresu „nie robimy”.
Wymagania szczegółowe: [REQUIREMENTS.md](REQUIREMENTS.md). Architektura: [ARCHITECTURE.md](ARCHITECTURE.md).

## 1. Cel

**MomentForge** to niezależna, lokalna aplikacja desktopowa dla Windows (docelowo Windows 11) napisana w Rust, służąca do:

- nagrywania gier i aplikacji z **wielościeżkowym, w pełni konfigurowalnym dźwiękiem**,
- zapisywania ostatnich sekund/minut rozgrywki (Instant Replay),
- zarządzania biblioteką nagrań (bez kopiowania plików),
- odtwarzania z **jednoczesnym miksowaniem wielu ścieżek audio**,
- **niedestrukcyjnej** edycji klipów,
- eksportu ze **świadomą i weryfikowaną kontrolą rozmiaru** pliku.

Aplikacja ma działać również jako samodzielny odtwarzacz/edytor bez uruchamiania silnika nagrywania.

## 2. Geneza

MomentForge jest własną implementacją inspirowaną funkcjonalnością i wygodą SteelSeries GG Moments („GG”). Nie dysponujemy kodem GG i nie zamierzamy go pozyskiwać ani kopiować. Powody powstania — problemy doświadczane przez właściciela z GG (opis użytkownika, niezweryfikowany przez nas analizą kodu GG):

- wycieki RAM podczas nagrywania,
- crashe podczas przeglądania i przycinania klipów,
- brak kontroli nad źródłami dźwięku; wielościeżkowość uzależniona od SteelSeries Sonar; limit trzech ścieżek,
- nieprzewidywalne rozmiary nagrań (np. ~2 GB vs ~300 MB dla 4 min przy tych samych ustawieniach — przyczyna nieustalona),
- zbyt mało ustawień jakości,
- długie oczekiwanie na poprawki i brak pewności co do regresji w aktualizacjach.

Cel: wyeliminować te klasy problemów przez świadomą architekturę, kontrolę zasobów, testowanie i przewidywalność — a nie przez deklaracje.

## 3. Pozycjonowanie i zakres „nie”

Nie robimy: kopii kodu/UI GG; obchodzenia anti-cheat ani ochrony treści; obowiązkowego konta, subskrypcji, telemetrii, chmury; zależności od SteelSeries Sonar; automatycznego usuwania klipów bez jawnej zgody; przepisywania sprawdzonych kodeków wyłącznie dla „100% Rust”.

## 4. Zasady nienaruszalne (nadrzędne wobec tempa implementacji)

| # | Zasada |
|---|---|
| P1 | Stabilność ponad liczbą funkcjonalności |
| P2 | Wydajność potwierdzana pomiarami, nie deklaracjami |
| P3 | Przewidywalne zużycie RAM, VRAM, CPU, GPU i dysku |
| P4 | Brak nieograniczonych kolejek, buforów i cache |
| P5 | Brak blokowania interfejsu przez ciężkie operacje |
| P6 | Odporność na błędy i możliwość odzyskiwania danych |
| P7 | Niedestrukcyjna edycja multimediów |
| P8 | Zachowanie oryginalnych nagrań |
| P9 | Brak sztucznego ograniczenia do trzech ścieżek audio |
| P10 | Brak zależności od SteelSeries Sonar |
| P11 | Brak obowiązkowego konta, subskrypcji, telemetrii i chmury |
| P12 | Pełna kontrola użytkownika nad źródłami nagrywania |
| P13 | Brak nieuzasadnionych zależności technologicznych |
| P14 | Brak ukrywania błędów i obchodzenia testów |
| P15 | Dokumentowanie istotnych decyzji architektonicznych (ADR) |
| P16 | Rozwój etapami z obowiązkowymi bramkami jakości |
| P17 | Prywatność i lokalne przechowywanie danych jako domyślne |
| P18 | Brak automatycznego usuwania klipów bez jawnie skonfigurowanej zgody |

Konsekwencja praktyczna: **Rust nie jest gwarancją** braku wycieków ani błędów bibliotek natywnych (FFmpeg, sterowniki, COM). Każde `unsafe`/FFI/biblioteka natywna/proces zewnętrzny wymaga uzasadnienia (ADR) i zabezpieczeń (limity zasobów, izolacja, testy długotrwałe).

## 5. Kierunek wizualny

Skrót: ciemny grafit, pomarańczowe akcenty, minimalizm, brak zbędnych animacji, czytelne konsekwencje ustawień, mysz+klawiatura, High-DPI. Szczegóły: [BRANDING.md](BRANDING.md). Gotowy UI **nie** jest projektowany w Phase 00.

## 6. Sposób rozwoju

Fazy 00–09 z bramkami jakości ([ROADMAP.md](ROADMAP.md), [QUALITY_GATES.md](QUALITY_GATES.md)). Testy wydajności i odporności od Phase 01. Kolejna faza startuje wyłącznie na osobne zadanie właściciela/koordynatora.
