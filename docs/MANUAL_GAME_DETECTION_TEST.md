# Ręczny test Game Discovery na prawdziwej grze (pasywna obserwacja)

Status: **test NIE został wykonany; od 2026-12-08 (D-150) właściciel nie wykonuje testów deweloperskich — ten dokument opisuje procedurę, którą wykona samodzielnie agent wykonawczy w odpowiednim etapie (plan: [RECORDING_CORE_FOUNDATION §12](phases/RECORDING_CORE_FOUNDATION.md)); dawniej: instrukcja dla właściciela** (Task 025 nie uruchamia gier użytkownika — [GAME_DISCOVERY.md §9](phases/GAME_DISCOVERY.md)). Wynik testu jest warunkiem wejściowym przed integracją Game Discovery z automatycznym nagrywaniem (D-149).

## Co to jest, a czego nie robi

Istniejące CLI `mf-gamedisc` co sekundę **odczytuje** listę procesów i okien (czas utworzenia i ścieżka obrazu procesu, atrybuty okien) i drukuje zdarzenia. Nie startuje gry, nie aktywuje jej okna, nie wysyła zdarzeń wejścia, nie przechwytuje obrazu ani dźwięku, nie czyta pamięci ani modułów procesu, nie wstrzykuje kodu i nie wymaga administratora. Tytuły okien nie są drukowane (bez `--titles`). Nie nagrywa niczego. Samo rozpoznanie, że gra jest *zainstalowana* (`installed`), **nie jest** dowodem poprawnego wykrycia *uruchomionej* gry — dlatego test wymaga uruchomienia gry.

## Przygotowanie (raz)

Plik wykonywalny (zbudowany z tych samych źródeł, których dotyczy zamrożona generacja `disc-r2`): `D:\Miki\Programowanie\MomentForge\target\release\mf-gamedisc.exe`. Jeśli go nie ma: `cargo build --release -p game-discovery --locked` w katalogu projektu.

```powershell
$exe = 'D:\Miki\Programowanie\MomentForge\target\release\mf-gamedisc.exe'
(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash          # zapisz do wyniku
& $exe installed                                                  # opcjonalnie: czy gra jest na liście zainstalowanych (Steam/Epic)
```

## Obserwacja (przed uruchomieniem gry)

Okno PowerShell nr 1 (nie musi mieć fokusu podczas gry):

```powershell
$exe = 'D:\Miki\Programowanie\MomentForge\target\release\mf-gamedisc.exe'
$out = Join-Path $env:TEMP 'mf-gamedisc-observation.txt'
& $exe watch --interval-ms 1000 --seconds 1800 | Tee-Object -FilePath $out
```

Obserwacja kończy się sama po 30 min (`--seconds 1800`); wcześniej: `Ctrl+C` (zdarzenia zapisane do tej chwili zostają w pliku). Dopiero teraz uruchom grę normalnie (np. przez launcher), pograj chwilę, potem wykonaj kroki z tabeli. Na koniec zamknij grę normalnie.

Okno PowerShell nr 2 — migawka stanu, gdy gra jest zminimalizowana oraz gdy działa w trybie okna/pełnego ekranu:

```powershell
& 'D:\Miki\Programowanie\MomentForge\target\release\mf-gamedisc.exe' snapshot
```

(Wiersz gry ma mieć rodzaj `game` i oznaczenie `AUTO`; launcher ma rodzaj `launcher`, bez `AUTO`.)

## Oczekiwane zdarzenia

| Krok | Oczekiwane w pliku obserwacji |
|---|---|
| Uruchomienie launchera (Epic/Steam), zanim jest gra | brak `started` dla launchera (launcher nie jest źródłem) |
| Gra pokazuje okno (≥ ~2 s) | `started … kind=game auto_eligible=true` dla procesu gry (pid@czas) oraz `selection idle -> active … via OnlyCandidate`; procesy pomocnicze (anti-cheat, crash handler, launcher gry) nie mają własnego `started` jako gra automatyczna |
| Zminimalizowanie gry | **brak** `ended`, brak `reclassified`, brak `selection … -> idle`; `snapshot` nadal pokazuje grę jako `AUTO` |
| Przywrócenie gry | brak nowych zdarzeń |
| Przełączenie na inną aplikację (Alt+Tab) i z powrotem | brak `ended`; wybór pozostaje przy grze (zmiana sposobu wyboru `Held`/`Foreground` nie generuje zdarzenia) |
| Zamknięcie gry | w ciągu ~1–3 s `ended … reason=ProcessExited` dla procesu gry i `selection active … -> idle` |

## Kryteria

**PASS:** (1) dokładnie jedna sesja gry dla jednej uruchomionej gry (grupa procesów) z `auto_eligible=true`; (2) brak `ended` podczas minimalizacji/przywracania/Alt+Tab; (3) `ended … ProcessExited` po zamknięciu gry; (4) żaden launcher, przeglądarka, komunikator, nakładka ani proces systemowy nie ma `started … kind=game auto_eligible=true`; (5) proces `mf-gamedisc` kończy się kodem 0 i nie zakłóca działania gry (brak zauważalnego spadku płynności — to jest obserwacja subiektywna, **nie pomiar**; pomiar klatek: L-185).

**FAIL:** brak `started` dla gry mimo widocznego okna po 10 s; `auto_eligible=false` dla gry (możliwa przyczyna: proces chroniony przez anti-cheat nie udostępnia czasu utworzenia → tożsamość częściowa, nigdy automatyczna, L-187 — to jest wynik testu, nie błąd obsługi); `ended` podczas działania gry; dwie różne gry zgłoszone dla jednej; `AMBIGUOUS` przy jednej uruchomionej grze; fałszywy `started … kind=game` dla programu niebędącego grą; awaria CLI.

**BLOCKED:** gra nie startuje, brak okna lub test przerwany z przyczyn niezależnych od Game Discovery — opisz przyczynę.

## Wynik dla koordynatora

Prześlij: (1) zawartość pliku `%TEMP%\mf-gamedisc-observation.txt` (zawiera nazwy procesów, PID-y, czasy utworzenia i nazwę gry — bez tytułów okien); (2) wynik `snapshot` z momentu zminimalizowania gry (wiersze gry i jej helperów); (3) skrót SHA-256 pliku `mf-gamedisc.exe`; (4) tryb gry (okno / pełny ekran okienkowy / pełny ekran), liczba monitorów, skala DPI; (5) werdykt PASS / FAIL / BLOCKED z krótkim opisem. Jeśli wynik jest FAIL z powodu anti-cheat, dołącz `& $exe explain --pid <PID gry>` (pokazuje, czy tożsamość jest pełna).
