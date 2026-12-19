# EVIDENCE — migawki, budżet, pomiary i zamrożone artefakty (procedura obowiązkowa)

**Obowiązkowy odczyt w całości:** na początku każdego zadania (migawka startowa i budżet) oraz przed każdym pomiarem, zamrożeniem generacji, scenariuszem z kryteriami, kompilacją lub bramką uruchamianą w budżecie ([AGENTS.md §2a](../../AGENTS.md#2a-obowiązkowy-odczyt-przed-operacją)). Sekcje poniżej przeniesiono **dosłownie** z `AGENTS.md` (checkpoint Documentation Consolidation, 2026-12-11; pełna kopia sprzed przeniesienia: [archiwum](../archive/2026-12-11/AGENTS-to-2026-12-11.md)); numeracja sekcji zachowana, odnośniki względne poprawiono do nowego położenia.

## 4c. Migawka stanu na granicy zadania i budżet (od Task 016)

- Na początku zadania (przed zmianami funkcjonalnymi) i na jego końcu: dokładna migawka `scripts/mf-store.ps1 -Action Create -Id chk-<zadanie>-<etap>-<data>` + `-Action Verify`; id jest unikalny, migawki się nie nadpisuje i nie usuwa. Zamrożone generacje pomiarowe mają migawki `gen-<id>` (źródła, skrypty, ewaluatory, binaria, biblioteki natywne — `freeze-measurement.ps1` robi to sam).
- Budżet czasu zadania: `scripts/budget-ledger.ps1` (kategorie i limity z zadania; polecenia przez `-Action Run`; wywołanie z `pwsh -File` — ścieżka w `-ArgumentList` **bez dwukropka** (względna), bo `pwsh` traktuje token `-X ... D:` jak parametr z wartością). Przekroczenie kategorii wymaga zgody; próby deweloperskie wchodzą do tego samego budżetu.

## 4b. Identyfikowalność pomiarów (po Task 004: wynik pomiaru nie dał się przypisać do źródeł i binariów)

1. Kolejność końcowych pomiarów: zakończ implementację → `cargo fmt` → `quality.ps1 -Mode full -Strict` + testy negatywne → **zamroź** kod i konfigurację → build release → **manifest** (`scripts/measure-manifest.ps1 -Action Create`) → pomiary → **weryfikacja manifestu po pomiarach** (`-Action Verify`, w trybie `measure` kontrola Q-18).
2. Manifest zawiera: Git HEAD i stan niezacommitowany, SHA-256 każdego pliku źródłowego (`poc/**/*.rs`, `Cargo.toml`) i ich zbioru, `Cargo.lock`, konfigurację Cargo/toolchaina/lintów, wersję rustc/cargo, profil, target i features, SHA-256 **każdego** uruchamianego binarium (harness, target, generator obrazu, capture, worker, supervisor), skrypty pomiarowe (zawierają kryteria akceptacji), identyfikator przebiegu i opis środowiska.
3. Po rozpoczęciu benchmarków: bez ponownego formatowania i bez przebudowy binariów. Zmiana kodu/konfiguracji/kryteriów = nowa generacja builda i nowy manifest; wcześniejsze wyniki nie dotyczą nowej generacji, chyba że istnieje **dowód** równoważności. Aktualizacja raportów Markdown nie unieważnia pomiarów.
4. Brak możliwości ustalenia pochodzenia wyniku = brak podstaw do PASS aktualnej implementacji. Historycznych pomiarów się nie zmienia.

## 4d. Zamrożone artefakty — jedna generacja, jeden katalog (od Task 014)

1. Każda oficjalna generacja pomiarowa ma **własny, niepowtarzalny** katalog zamrożonych artefaktów `perf-results/<task>/frozen-<generacja>/` i własny `manifest-<generacja>.json`.
2. **Zabronione:** nadpisywanie, zastępowanie, przebudowa „w miejscu” i ponowne używanie artefaktów (binariów, manifestów, bibliotek natywnych) poprzedniej oficjalnej generacji; kasowanie katalogów zamrożonych.
3. Zamrażanie i kontrolę wykonuje wyłącznie `scripts/freeze-measurement.ps1` (`-Action Freeze` odmawia, gdy generacja, katalog lub manifest już istnieją; `-Action Check` porównuje sumy SHA-256 wszystkich zarejestrowanych generacji). `measure-manifest.ps1 -Action Create` odmawia nadpisania istniejącego manifestu.
4. Weryfikacja manifestu zawsze względem zamrożonego katalogu (`-BinDir`), nie względem `target/` przebudowywanego przez bramki.
5. Utrata artefaktu historycznej generacji = ograniczenie identyfikowalności zapisane w `KNOWN_ISSUES.md`; nie podstawia się nowo zbudowanego pliku jako oryginału, historycznego manifestu się nie zmienia.

## 4e. Kryteria przed pomiarem, własne skrypty oceniające i kontrola publikacji (od Task 014)

1. **Kryteria zapisuje się w nagłówku skryptu PRZED pierwszym pomiarem** i nie zmienia po zobaczeniu wyników; zmiana kryterium = nowy, osobno nazwany scenariusz. Scenariusz, który nie wykonał kroku (brak pliku wyjściowego, brak procesu), nie może przejść (`FAIL`/`BLOCKED`), a każda kontrola ma kontrolę negatywną (musi umieć zawieść).
2. **Skrypt oceniający też jest kodem, który może się mylić.** Gdy błąd oceny wyjdzie na jaw (Task 014: L-90), zapisz go z historią (żaden wynik nie jest zmieniany ani przemilczany), popraw ocenę, powtórz i odnotuj powtórzenie. Kontrole „brak pozostałości” ograniczaj do bieżącego przebiegu (czas utworzenia ≥ start).
3. **Budżet pomiarów** liczy się z czasów w logach i raportuje jawnie, także gdy kategoria została przekroczona (Task 014: bramki ≈ 15 z 10 min).
4. **Przed commitem i pushem:** `scripts/check-publication.ps1` (PUB-R01, ADR 0029) dla zatwierdzonego zakresu; zgoda właściciela jest warunkowa i wiąże się ze skrótem zakresu; niczego nie wypycha. **Od D-109 zgoda interaktywna właściciela (`-Action Approve`, fraza `PUBLIKUJ …`) nie jest już wymagana dla zakresów zaakceptowanych przez koordynatora — P15 przyjmuje rekord `delegated` z `-Action Authorize` (D-112, ADR 0052); wszystkie pozostałe kontrole zakresu zostają.**

## 4f. Zasoby i skrypty pomiarowe (od Task 015)

1. **Strażnik zasobów (RES-01, [ADR 0038](../adr/0038-resource-guard-res01.md)):** kosztowne operacje przez `scripts/resource-guard.ps1` lub `quality.ps1`/`test-gates.ps1`; sekwencyjnie; zatrzymywane jest wyłącznie własne drzewo procesów (PID + czas utworzenia); nigdy nie zamykaj gier/aplikacji użytkownika, nie zmieniaj pliku stronicowania ani ustawień Windows; po przerwaniu nie ponawiaj automatycznie.
2. **Zmiana skryptu pomiarowego po oficjalnym przebiegu = nowa generacja** (manifest wykrywa zmianę skryptu, ale rejestr zamrożonych artefaktów nie przechowuje skryptów — L-94, L-96): zamroź nową generację i powtórz grupy, których wynik ma być przypisywalny. Identyfikator generacji: 3–61 znaków `[A-Za-z0-9._-]`; natywne katalogi podawaj **względem repozytorium**.
3. **Tabela możliwości eksportu** zmienia stan na `Verified` tylko razem ze scenariuszem dowodowym (ADR 0036) i **nową generacją** (zmiana kodu).

## Lista kontrolna wiarygodności pomiaru (uzupełnienie 2026-12-11, inspiracja: pstack `benchmark-checklist`, opis własnymi słowami)

Przed raportem liczby wydajnościowej lub decyzją na jej podstawie odpowiedz na podstawie danych z przebiegu (nie z lektury kodu):

1. **Ograniczenie:** co limituje wynik (CPU jednego wątku, GPU, dysk, koder, generator obciążenia)? Bez nazwanego ograniczenia różnicę raportuj jako nierozstrzygniętą.
2. **Porównywalność:** obie strony w tej samej konfiguracji (release, te same flagi, ta sama generacja i manifest, ten sam materiał).
3. **Granice fizyczne:** wynik nie przekracza przepustowości dysku/sieci/rdzeni ani udziału zmienionego elementu w całości (usunięcie elementu zajmującego 10 % czasu daje najwyżej ~11 % przyspieszenia).
4. **Błędy:** zliczone niepowodzenia i poprawność wyniku (nie tylko obecność pliku).
5. **Powtarzalność:** kilka przebiegów na stronę, naprzemiennie; mediana i rozrzut; różnica mniejsza od rozrzutu = brak mierzalnej różnicy.
6. **Znaczenie:** wynik mikro odniesiony do ścieżki, na którą czeka użytkownik.
7. **Czy praca się wydarzyła:** w mierzonym oknie rzeczywiście zapisano/zdekodowano/wysłano dane.

## Przyszła metodologia optymalizacji (zapis kierunku, bez wdrożenia; inspiracja: karpathy/autoresearch)

Przyszłe zadania optymalizacyjne — wyłącznie na osobne polecenie — mają: jeden mierzalny cel z ustaloną metryką; punkt odniesienia zmierzony na zamrożonej generacji; stały budżet na eksperyment i łączny budżet serii; porównywalne warunki (te same dane, ta sama maszyna, ta sama metoda); zapis **każdego** wyniku, także odrzuconego i nieudanego, w rejestrze przebiegów; odrzucanie zmian, które nie poprawiają celu lub naruszają wymagania (jakość, stabilność, zasoby), oraz preferencję prostszego rozwiązania przy równym wyniku. Bez autonomicznej pętli bez końca, bez commitów eksperymentów do `main` i bez zmiany ewaluatora w trakcie serii (§4e). **Bramka eksperymentalna (D-275, od 2026-12-15):** niespełnione obowiązkowe kryterium prototypu (zapisane przed pomiarem) zatrzymuje pracę agenta — przejście do kolejnego etapu (implementacja w drzewie produktu, pomiary rzeczywiste) wymaga osobnej, jawnej decyzji koordynatora, a nie własnej oceny agenta; kandydata niezaakceptowanego nie zostawia się w produkcie (kod, flagi, zależności), tylko zachowuje jako odtwarzalny eksperyment w migawce `mf-store` z łatką, kryteriami, wynikami, skrótami binariów i instrukcją odtworzenia.
## 4d. Rozliczanie czasu budżetu (D-303)

Czas liczy się z **przedziałów**, nie z sum sekund. Narzędzie: `scripts/budget-sync.ps1` (biblioteka `scripts/mf-budget-time.ps1`), testy: `scripts/test-budget-sync.ps1` (dane syntetyczne; uruchamiaj po każdej zmianie narzędzia).

- Raz na księgę: `-Action SyncStart -Task <id> -Category <kat> -Dir <katalog księgi>`; identyfikator `-Task` musi zgadzać się z `limits.json` księgi (niezgodność = `BUDGET-UNCERTAIN`, nic nie jest zapisywane).
- **Oczekiwanie na właściciela/koordynatora nie jest pracą:** przed pytaniem `-Action WaitBegin`, po odpowiedzi `-Action WaitEnd` (albo po fakcie `-Action WaitAdd -From -To` z czasów transkrypcji). Oznaczonego oczekiwania `Sync` nie księguje.
- `-Action Sync -Label <opis>` księguje niezaksięgowany czas od ostatniej synchronizacji w JEDNYM wpisie z `from`/`to`/`task`: okno minus unia już pokrytych przedziałów (bez podwójnego liczenia) minus oznaczone oczekiwania; linie `correction` nie są czasem; powtórzenie na tych samych danych niczego nie dodaje. Ponad 1 800 s nieoznaczonego czasu: `BUDGET-UNCERTAIN` (exit 3) — oznacz oczekiwanie albo przekaż `-AcceptUnmarked <sekundy>`.
- Przed kosztownym etapem: `-Action Check -NeedSeconds <prognoza z ostatnich rzeczywistych wyników> -ReserveSeconds <integralność + raport + migawka>`.
- Błędy nie są ignorowane: nieparsowalna linia księgi, brak znacznika startu, niesparowane znaczniki oczekiwania, niezgodny identyfikator = exit 2 z komunikatem. Księgi historyczne nie są migrowane ani edytowane.
