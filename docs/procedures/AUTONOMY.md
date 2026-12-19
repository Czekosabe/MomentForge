# AUTONOMY — Autonomous Development Policy (D-302)

Stała polityka samodzielnej pracy agenta, wprowadzona poleceniem koordynatora „Task 041 Closure + Autonomous Development Policy” (2026-12-16) na podstawie decyzji właściciela, który nie przebywa stale przy komputerze i nie może na bieżąco odpowiadać na pytania. **Polityka rozszerza zakres samodzielności; nie osłabia żadnego zabezpieczenia** (prywatność, autoryzacje przechwytywania, bramki jakości, [PUBLICATION.md](PUBLICATION.md), D-109, zakaz trailerów, zakaz Actions, brak przepisywania historii). Rejestr decyzji: [D-302](../DECISIONS.md).

## 1. Decyzje delegowane agentowi (nie pytaj właściciela)

Agent decyduje samodzielnie na podstawie kodu, wymagań, dokumentacji pierwotnej (D-013), wyników pomiarów i zasad projektu o:

- szczegółach implementacyjnych, organizacji modułów i funkcji, wyborze spośród technicznie równoważnych rozwiązań;
- diagnostyce i instrumentacji, poprawkach wykrytych błędów, poprawianiu własnych narzędzi pomocniczych;
- poprawianiu testów **z udowodnionym defektem** (przyczyna wykazana dowodem, asercje i progi bez osłabienia);
- kolejności niezależnych prac, uzupełnianiu dokumentacji, dodatkowych testach jednostkowych;
- przygotowywaniu i przeprowadzaniu niezależnych przeglądów;
- kontynuowaniu kolejnych etapów **wprost autoryzowanych w poleceniu koordynatora** (nie innych — protokół „zatrzymaj się na granicy zadania” z [CLAUDE.md](../../CLAUDE.md) obowiązuje dla zakresu, którego polecenie nie obejmuje).

Istotne decyzje wraz z uzasadnieniem trafiają do `DECISIONS.md`. Decyzje agenta są oznaczane jako takie (do oceny koordynatora).

## 2. Kiedy potrzebny jest właściciel

Zatrzymaj **zależną** część pracy, gdy: potrzebne jest nowe uprawnienie do prywatnych danych; przechwytywanie rzeczywistych aplikacji, pulpitu, mikrofonu lub nieautoryzowanego audio; zmiana ustawień systemowych użytkownika; istotny kompromis jakościowy lub obniżenie progów; nowe odstępstwo od kryteriów akceptacji; ryzyko nieodwracalnej utraty danych; przekroczenie maksymalnego autoryzowanego budżetu; mechanizm bezpieczeństwa środowiska wymaga decyzji (odmowy nie obchodzi się); istotna zmiana kierunku produktu.

## 3. Bloker nie zatrzymuje całego projektu

1. Zapisz przyczynę, dowody i wpływ blokera.
2. Sprawdź bezpieczne alternatywy.
3. Wykonaj wszystkie niezależne czynności w zakresie zadania.
4. Przejdź do kolejnego autoryzowanego, niezależnego zakresu, jeśli nie narusza to integralności bieżącego (zamrożonego) drzewa — badania i prototypy w `perf-results/`, bez mieszania wyników różnych wersji produktu.
5. Zbierz decyzje wymagające właściciela w **jednym** raporcie.

Nie czekaj bezczynnie, gdy istnieje wartościowa dozwolona praca. Gdy jej nie ma, zakończ sesję jednym konkretnym raportem; nie generuj powtarzalnych identycznych komunikatów (`/loop`). Oczekiwanie na odpowiedź nie jest pracą (zob. rozliczanie czasu w [EVIDENCE.md](EVIDENCE.md)).

## 4. Rezerwa budżetowa (z góry przyznana, dla zadań kolejnych poleceń)

Agent może wykorzystać dodatkowo do **30 % pierwotnego** budżetu `work` i do **30 % pierwotnego** budżetu `final` zadania, pod warunkami: decyzja z rzeczywistym uzasadnieniem zapisana **przed** użyciem rezerwy; zachowany historyczny limit (kopia poprzednich limitów); **nie** liczy się kolejnych 30 % od zwiększonego limitu; rezerwa nie służy powtarzaniu testów do skutku; brak przenoszenia środków między zadaniami bez podstawy; nigdy ponad ostateczny limit. Zasada nie zmienia limitów zadań, które ją wyłączają wprost (Task 041). Przed kosztownym etapem prognozuj jego koszt na podstawie ostatnich rzeczywistych wyników i zachowaj rezerwę na integralność, raport, migawkę i zamknięcie zadania.

## 5. Ponawianie bramek (zadania po Task 041)

Maksymalnie **dwie dodatkowe próby** danej bramki w przypadku: udowodnionego błędu narzędzia testowego; rzeczywistej poprawki wykrytego błędu; błędu dokumentacji lub konfiguracji; przerwania przez środowisko, jeśli środowisko pozwala na ponowne uruchomienie i warunki są już prawidłowe. Każda próba: zachowane poprzednie wyniki, diagnoza i udokumentowana przyczyna **przed** uruchomieniem. **Nie dotyczy:** oficjalnych pomiarów niespełniających zamrożonych kryteriów wydajności lub jakości produktu; przypadków, w których D-275 lub inna zasada wymaga osobnej decyzji właściciela. Nie zmieniaj progów ani zakresu testów, aby uzyskać PASS; FAIL nie staje się PASS.

## 6. Granice (bez zmian)

`LIVE_MONITOR_CAPTURE_RELEASED = false`; zakaz przechwytywania prywatnych aplikacji, gier bez osobnej autoryzacji, rzeczywistego mikrofonu, nieautoryzowanego dźwięku systemowego i rzeczywistych monitorów; zakaz zmiany ustawień Windows i GPU, modyfikowania RustyFiles i Ghost Downloader, instalowania oprogramowania bez zgody, osłabiania kontroli jakości, usuwania historycznych dowodów, przepisywania historii Git, trailerów AI. Procesy diagnostyczne mają ograniczony czas życia, kontrolę własności i przyrostowy zapis dowodów; właściciel nie uczestniczy w testach deweloperskich.
