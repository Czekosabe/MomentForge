# ADR 0005 — Kontrola drzewa procesów testowych i metryka liczby wątków (P01-0R)

Status: **Accepted dla `poc/measurement-harness`** (zmiana wykonana w ramach Task 003 zatwierdzonego przez koordynatora); **nie jest** decyzją architektury produktu.
Data: 2026-11-30 · Podstawa: dokumentacja pierwotna odczytana 2026-11-30 ([RESEARCH.md](../RESEARCH.md#rejestr-dokumentacji-pierwotnej-przed-poc))

## Kontekst
Raport P01-0 wskazał ryzyko: dziecko procesu mogło powstać **przed** przypisaniem procesu głównego do Job Object. Ponadto `NtQuerySystemInformation` — użyte do zliczania wątków — jest według Microsoftu API, które „may be altered or unavailable in future versions of Windows”, a strony Microsoftu nie wskazują udokumentowanej alternatywy dla enumeracji procesów/wątków.

## Fakty z dokumentacji pierwotnej (`[PRZECZYTANE-PIERWOTNE]`)
- Zagnieżdżanie jobów jest dostępne od Windows 8. Po powiązaniu procesu z jobem powiązania nie można zerwać; dzieci utworzone **po** powiązaniu dziedziczą job (o ile nie ma breakaway).
- `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: zamknięcie ostatniego uchwytu jobu kończy wszystkie jego procesy.
- `PROC_THREAD_ATTRIBUTE_JOB_LIST` (Windows 10+) pozwala przypisać job w chwili tworzenia procesu (`STARTUPINFOEX` + `EXTENDED_STARTUPINFO_PRESENT`); strona nie zawiera przykładu dla tego atrybutu.
- `CREATE_SUSPENDED`: wątek główny „does not run until the ResumeThread function is called”.
- `NtQuerySystemInformation`: zalecane dynamiczne ładowanie; strona **nie podaje** udokumentowanej alternatywy dla `SystemProcessInformation`.

## Opcje
1. `PROC_THREAD_ATTRIBUTE_JOB_LIST` przez własne `CreateProcessW`: najczystsze (proces od początku w jobie), ale wymaga ręcznego cytowania argumentów, środowiska, dziedziczenia uchwytów i kodów wyjścia (więcej `unsafe`, większe ryzyko błędów) oraz Windows 10+.
2. **`CREATE_SUSPENDED` → `AssignProcessToJobObject` → `ResumeThread` na `std::process::Command`** — proces nie wykonuje ani jednej instrukcji przed przypisaniem; zachowujemy poprawną obsługę argumentów/Unicode/środowiska/uchwytów/kodów z biblioteki standardowej. Wymaga zlokalizowania wątku głównego (Toolhelp `TH32CS_SNAPTHREAD`) i `OpenThread`/`ResumeThread`.
3. Zostawić wyścig (odrzucone — brak gwarancji).

## Decyzja
**Opcja 2** (zalecana przez zadanie jako wariant alternatywny). Każda ścieżka błędu (spawn, przypisanie, wznowienie) kończy i odbiera proces **bez jego uruchomienia**. Tryb `monitor --pid` nigdy nie kończy monitorowanego procesu. Dla dowodu skuteczności testów istnieją **testowe** przełączniki: `--spawn-mode legacy` (zachowanie z P01-0) i `--inject-fault assign|resume|delay-assign`.

Metryka wątków: osobny interwał (domyślnie 5 s, `0` = wyłączona), `NtQuerySystemInformation` ładowane **dynamicznie** (`GetProcAddress`), używane dopiero po **walidacji** względem Toolhelp (własny proces ±3 wątki i ≥80% procesów zgodnych), porzucane po 3 kolejnych błędach lub przy niezgodności struktury; zapasowo udokumentowane API Toolhelp. Wartości nie są powielane: tick bez odczytu ma `NA`, a kolumna `threads_t_ms` zawiera czas rzeczywistego odczytu.

## Konsekwencje
Więcej `unsafe` w `win.rs` (wpisane do [UNSAFE_INVENTORY.md](../UNSAFE_INVENTORY.md)); gwarancja „brak potomka poza jobem” udowodniona testami PC1–PC8 ([raport P01-0R](../phases/PHASE_01_P01_0R_HARNESS_HARDENING.md)); koszt odczytu wątków ponoszony tylko w ticku odczytu.

## Warunek ponownej oceny
Jeśli przyszła aplikacja będzie uruchamiać procesy pomocnicze (P01-F), zbadać `PROC_THREAD_ATTRIBUTE_JOB_LIST` jako docelowy mechanizm; ten ADR dotyczy wyłącznie narzędzi testowych.
