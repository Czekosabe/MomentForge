# ADR 0063 — Docelowy model zaufania do źródeł audio i zgody użytkownika (L-234; D-224)

Status: **PROPONOWANY** (agent wykonawczy, 2026-12-11, Task 031 §6). **Koordynator (2026-12-11, D-230): kierunek przyjęty; decyzje 1–7 pozostają proponowane** do implementacji i weryfikacji eksperymentalnej — nic w tym dokumencie nie jest jeszcze zaimplementowane ani zweryfikowane. Wyłącznie projekt: **brak implementacji** dla dowolnych aplikacji, **brak przechwytywania** rzeczywistych aplikacji. **L-234 pozostaje otwarte** — samo przyjęcie tego ADR go nie rozlicza; rozliczenie wymaga implementacji i weryfikacji eksperymentalnej (§6) w osobnym, zatwierdzonym zadaniu. Uzupełnia [ADR 0061](0061-process-loopback-audio-capture.md) i [ADR 0062](0062-audio-drift-correction-and-source-resilience.md); granice L-238 (cykl życia pracownika i COM, D-207/D-217) obowiązują bez zmian.

## Kontekst

Dzisiejsza tożsamość źródła (Task 029/030) jest bezpieczna **dla własnych procesów testowych** dzięki ich pochodzeniu: wyłącznie `mf-audiogen.exe` o znanym skrócie, uruchomiony przez proces kontrolujący, tworzący najwyżej jedną kopię siebie. Dla dowolnych aplikacji te przesłanki nie zachodzą. Ograniczenia, których nie da się obejść (stan wiedzy z Task 029/030; pozycje oznaczone *(niezweryfikowane)* wymagają eksperymentu):

- **WASAPI process loopback** ma tylko dwa tryby: INCLUDE i EXCLUDE drzewa procesu wskazanego **samym PID**. Nie ma trybu „tylko ten proces”, nie ma uchwytu, czasu utworzenia ani filtru pliku wykonywalnego. EXCLUDE (cały dźwięk poza drzewem) jest bliski dźwiękowi całego systemu — **wykluczony bezwarunkowo**.
- Semantyka „drzewa” w silniku audio nie jest udokumentowana. Może opierać się na PID rodzica z chwili utworzenia procesu *(niezweryfikowane)*. Windows nie zmienia rodzica sieroty, ale PID rodzica może zostać ponownie użyty, a rodzic może być wskazany jawnie (`PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`).
- Klient process loopback nie udostępnia zegara (`E_NOINTERFACE`, D-209). Strumienie w trybie wyłącznym i ścieżki omijające silnik audio prawdopodobnie nie są przechwytywane *(niezweryfikowane)* — to fałszywie negatywny wynik, nie ryzyko prywatności.
- **Odpytywanie nie izoluje dynamicznego drzewa.** Kontrola co 100 ms nie widzi procesu, który powstał i zakończył się między kontrolami (L-234). Reguła „pakiet tylko po późniejszej udanej kontroli” chroni przed procesem, który **trwa** w chwili kontroli, a nie przed krótkotrwałym.

## Decyzje (proponowane)

1. **Jawny obiekt zgody o jednym z trzech zakresów.** Zgoda zawsze wskazuje konkretną tożsamość; nigdy samą nazwę procesu ani okna.
   - **Z1 — jeden proces:** wybrany uruchomiony proces (PID + czas utworzenia + ścieżka obrazu + SHA-256 lub podpis wydawcy). Nagrywanie trwa wyłącznie wtedy, gdy drzewo silnika zawiera tylko ten proces. Pojawienie się dowolnego potomka kończy źródło trwałą utratą (D-206), bo API nie potrafi wyłączyć potomków ze strumienia.
   - **Z2 — proces i jego zmieniające się drzewo:** zgoda obejmuje cel i wszystko, co on (pośrednio) uruchomi w czasie sesji. Krótkotrwały potomek jest objęty zgodą, więc luka odpytywania nie narusza zakresu. Pozostaje ryzyko procesów, które silnik uzna za członków drzewa, choć cel ich nie uruchomił (R2, R3).
   - **Z3 — plik wykonywalny w kolejnych uruchomieniach** (np. „zawsze ta gra”): dopasowanie ścieżki i skrótu lub podpisu **przed** aktywacją każdej nowej instancji, potem zachowanie jak Z1 albo Z2 (wybór użytkownika). Aktualizacja pliku zmienia skrót i wymaga ponownej zgody, chyba że zgodę związano z podpisem wydawcy.

   Zgoda jest lokalna, ograniczona do sesji lub jawnie trwała, odwoływalna w każdej chwili. Przed startem interfejs pokazuje bieżące drzewo i wybrany zakres.
2. **Launchery i pośrednicy.** Zgoda na launcher nie obejmuje gry, chyba że gra jest jego potomkiem, a zgoda ma zakres Z2. Gra uruchomiona przez brokera lub usługę (spoza drzewa) wymaga własnej zgody Z1 albo Z3. Nie ma heurystycznego „podążania” za procesami powiązanymi nazwą, oknem ani czasem.
3. **Śledzenie drzewa zdarzeniami, gdzie to możliwe.** Proces uruchamiany przez MomentForge, albo przypisany przez niego do monitorującego Job Object (bez limitów, wyłącznie powiadomienia `JOB_OBJECT_MSG_NEW_PROCESS`/`EXIT_PROCESS`), daje ciągły zapis potomków bez luk odpytywania *(niezweryfikowane: zagnieżdżanie, breakaway, procesy chronione)*. Gdy przypisanie się nie uda, zostaje odpytywanie z regułą „po późniejszej udanej kontroli”, a ryzyko R1 jest jawnie raportowane w sesji. Dla Z1 brak śledzenia zdarzeniami oznacza deklarowane, a nie wykluczone, ryzyko R1. **Odpytywanie okresowe w żadnym zakresie nie gwarantuje pełnej izolacji dynamicznego drzewa procesów** (D-230): jest środkiem ograniczającym, a nie dowodem.
4. **Uchwyty przeciw ponownemu użyciu PID.** Pracownik trzyma otwarty uchwyt (`SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`) celu i każdego znanego członka drzewa przez cały czas nagrania. Dopóki uchwyt jest otwarty, system nie użyje PID ponownie. Zbiór jest ograniczony (4096, jak D-208); przekroczenie odmawia źródła, zamiast obcinać. Zakończenie celu (zdarzenie na uchwycie) natychmiast kończy źródło jako `Lost`; nic, co strumień aktywowany po PID dostarczy później, nie jest umieszczane (zachowanie samego strumienia po zakończeniu celu *(niezweryfikowane)* — §Weryfikacja).
5. **Nakładające się źródła.** Proces należący do drzew dwóch źródeł oznacza zdublowany dźwięk, nie naruszenie zgody (oba są autoryzowane). Konfigurację nakładającą się w chwili startu odrzuca się. Nakładanie powstałe w trakcie jest raportowane i liczone, bez automatycznego mieszania ani przełączania ścieżek.
6. **Utrata i odwołanie zgody.** Od chwili odwołania albo wykrycia utraty żadna próbka zarejestrowana później nie trafia do nagrania. Próbki zarejestrowane wcześniej i potwierdzone późniejszą udaną kontrolą są dopuszczone w granicach modelu i mogą zostać zapisane z wygaszeniem (L-240, `source_lost`); przy samym odpytywaniu potwierdzenie nie wyklucza krótkotrwałego obcego członka drzewa między kontrolami (R1) i nie jest dowodem braku obcego dźwięku. Próbki niepotwierdzone są odrzucane i liczone (D-206). Do rozstrzygnięcia przez właściciela: czy odwołanie przez użytkownika ma dodatkowo odrzucać potwierdzone próbki z bufora (≤ 500 ms).
7. **Granice bezwarunkowe.** Wyłącznie INCLUDE dla zweryfikowanego PID. Nigdy EXCLUDE, loopback urządzenia, mikrofon ani powrót do dźwięku systemu: przy każdej porażce ścieżka staje się liczoną ciszą. Proces pracownika obsługuje jedno nagranie, a granice L-238 obowiązują (jeden porzucony zestaw aktywacji na pracownika, brak `CoUninitialize` po porzuceniu). Kolejki, zbiory członków i bufory są ograniczone.

## Model zagrożeń i ryzyka resztkowe

Chronimy przed **przypadkowym** nagraniem aplikacji, na które użytkownik się nie zgodził. **Poza modelem:** złośliwy kod działający z uprawnieniami tego samego użytkownika (może wstrzyknąć kod do celu albo odtwarzać dźwięk w jego imieniu — żadne API przechwytywania tego nie odróżni).

- **R1:** krótkotrwały obcy potomek w zakresie Z1 przy samym odpytywaniu. Łagodzenie: śledzenie zdarzeniami (decyzja 3).
- **R2:** proces z prawem `PROCESS_CREATE_PROCESS` do celu może utworzyć „dziecko” celu ze wskazanym rodzicem. W Z2 zostanie potraktowane jak potomek; w Z1 kończy źródło.
- **R3:** semantyka drzewa silnika może się różnić od zapisu Job Object w obie strony.
- **R4:** przypisanie do Job Object może się nie udać (procesy chronione, ograniczenia zagnieżdżania).
- **R5:** dźwięk w trybie wyłącznym lub poza silnikiem nie jest nagrywany (funkcjonalne).
- **R6:** błędne zrozumienie zakresu przez użytkownika (np. czat głosowy w launcherze). Łagodzenie: podgląd drzewa i nazwane zakresy.

## Weryfikacja wymagana przed implementacją (osobne zadanie)

Eksperymenty wyłącznie na własnych procesach testowych:

- potomek, wnuk i sierota;
- dziecko ze wskazanym rodzicem (R2);
- potomek żyjący < 100 ms, z dźwiękiem i bez;
- kompletność i opóźnienie powiadomień Job Object, zachowanie przy breakaway;
- strumień po zakończeniu celu;
- trzymanie uchwytów a ponowne użycie PID;
- przypadki nakładania.

Dla każdej granicy: test negatywny i kryterium PASS/FAIL/BLOCKED/NOT RUN zarejestrowane przed przebiegiem oficjalnym.

## Odrzucone alternatywy

- **Dopasowanie po nazwie procesu lub tytule okna** — podszywanie się i ponowne użycie nazw.
- **Samo częstsze odpytywanie** — zmniejsza okno R1, ale go nie zamyka i kosztuje CPU.
- **EXCLUDE z listą wykluczeń** — w praktyce dźwięk całego systemu.
- **Loopback urządzenia z filtrowaniem** — nieautoryzowany i nierozdzielny.
- **Sterownik lub urządzenie wirtualne** — zakaz instalacji (Task 031 §8) i zbędne ryzyko.

## Konsekwencje

- L-234 otwarte. Przed rzeczywistymi aplikacjami wymagane są implementacja decyzji 1–7 i weryfikacja z sekcji powyżej. D-149 (rzeczywisty test gry) obowiązuje niezależnie.
- Brak zmian w kodzie w Task 031; obecna ścieżka testowa (Task 029/030) bez zmian.
- Przyszłe `unsafe` (Job Object, uchwyty procesów) — tylko w `audio-capture-win`/`proc-job` z wpisem w `docs/UNSAFE_INVENTORY.md`.
