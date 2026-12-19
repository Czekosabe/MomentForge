# Task 044 — Window Preview v1 (raport fazy)

Data: 2026-12-16. Język: dokumentacja po polsku. Statusy: PASS / FAIL / BLOCKED / NOT RUN / N/A. Zlecenie: polecenie koordynatora (sekcja 8), budżet `work` 8 000 s, `final` 5 500 s (księga `perf-results/task044/budget`, rozliczanie D-303). Decyzja: D-306, [ADR 0073](../adr/0073-window-preview-dwm-thumbnail.md) (PROPONOWANY), rejestr L-310, L-311. Testy wyłącznie na **własnych, kontrolowanych oknach** (okna testowe tworzone przez testy i fixture `mf-capwin`); żadne okno, monitor, mikrofon, dźwięk ani gra użytkownika nie były dotknięte; nic nie zostało przechwycone ani odczytane z ekranu.

## 1. Dostarczono
* Crate `crates/window-preview` (22 testy jednostkowe + 1 scenariusz na prawdziwym DWM): model, kontroler jednej miniatury, cienka warstwa Win32 z udokumentowanym `unsafe`.
* Panel podglądu 320×180 pt w selektorze okna (`recorder_ui.rs`), id `mf.rec.preview`, 8 kluczy `rec.preview.*` w PL i EN, zdarzenie `preview` w dzienniku, przekazanie uchwytu okna głównego z `eframe::Frame`.
* **Nie dostarczono:** podglądu po najechaniu (REQ-PRV-03) — świadomie, koszt niezmierzony (ADR 0073 pkt 5).

## 2. Wyniki
| Kontrola | Status | Dowód |
|---|---|---|
| Jedna aktywna miniatura; zwolnienie przed nową rejestracją | **PASS** | 1000 zmian wyboru na atrapie (`max_live` = 1); 200 cykli na prawdziwym DWM (szczyt 1) |
| Zwolnienie przy zamknięciu panelu, zmianie trybu i `Drop` | **PASS** | testy kontrolera i DWM |
| Zmiana wyboru, zamknięte źródło, nieaktualny uchwyt, uchwyt użyty przez inny proces | **PASS** | testy jednostkowe; DWM: `E_INVALIDARG` ⇒ „zamknięte”, uchwyt 0xDEADBEEF odrzucony |
| Zminimalizowane / chronione przed przechwyceniem | **PASS** (stan API) | prawdziwy DWM: `IsIconic` ⇒ „zminimalizowane”, `WDA_EXCLUDEFROMCAPTURE` ⇒ „chronione”, brak rejestracji |
| Rozmiar = obszar klienta; proporcje ±1 px | **PASS** | DWM zwraca rozmiar klienta okna; 6 rozmiarów źródła × 4 panele (test jednostkowy) |
| Wycieki (uchwyty procesu, obiekty GDI, USER) | **PASS** | 200 cykli: bez przyrostu > 2 |
| Przeliczenie DPI 100/125/150/200 % | **PASS** (arytmetyka), **NOT RUN** (rzeczywista zmiana skali systemu) | test `the_panel_scales…` |
| Selektor w aplikacji (PL / EN), 260 sprawdzeń każdy | **PASS / PASS** | `measure-ui-picker.ps1 -Part picker`, generacja `dev` (nie oficjalna), 260/260; powtórzone po poprawkach z przeglądu (patrz 3a) |
| Stany w prawdziwej aplikacji | **PASS** | dziennik zdarzeń: `idle → showing` po wyborze; `showing → closed` po zamknięciu źródła (STALE-CLOSE, CLOSE); 63/63 sprawdzeń wybranych scenariuszy |
| Brak zapisu podglądu na dysk, brak audio, brak wpływu na wybór źródła | **PASS** (konstrukcja i kontrola prywatności scenariuszy: 0 plików z tytułem okna) | DWM nie zwraca pikseli; crate nie ma ścieżki odczytu |
| Poprawność wizualna miniatury, kolejność Z względem wgpu/egui, konflikty z menu | **NOT RUN** | odczyt ekranu = przechwycenie pulpitu (brak autoryzacji); zabezpieczenia: ukrywanie przy popupie i zakryciu panelu |
| Koszt CPU/GPU/RAM `dwm.exe` i aplikacji | **NOT RUN** | brak walidowanych liczników i animowanego źródła; lekcja W6 |
| Podgląd po najechaniu (400 ms) | **NOT RUN** (nie wdrożony) | decyzja ADR 0073 pkt 5 |
| Regresja REG-34-I, audio, skróty, negatywy workera | **NOT RUN** | zmiana nie dotyka potoku nagrywania; do pełnego łańcucha bramek |

## 3. Odstępstwa i uczciwe uwagi
* Regresja selektora uruchomiona jako generacja `dev` (nie oficjalna) — kryteria skryptu niezmienione.
* Pierwszy filtrowany przebieg regresji dał 0 sprawdzeń (argument `-Only` przekazany jako jeden napis przez `-File`); wynik zachowany (`preview-events-empty-filter-run.json`), poprawny przebieg przez `-Command`.
* Pierwsza wersja kontrolera ufała samemu HWND; dodano sprawdzenie PID właściciela po zauważeniu ryzyka ponownego użycia uchwytu (prywatność).

## 3a. Niezależny przegląd kodu (skill `code-review`, poziom medium; 6 uwag)
* **Naprawione (3 ważne):** (1) ukryta chwilowo miniatura (popup, zakrycie panelu) pokazywała „wybierz okno” i zapisywała `idle` — dodano stan „wstrzymany” (klucz `rec.preview.paused`, zdarzenie `paused`); (2) brak odświeżenia po powrocie okna z minimalizacji bez ruchu myszy — sprawdzanie co 500 ms, dopóki okno jest wybrane i nie zostało zamknięte; (3) sprawdzenie ochrony przed przechwyceniem otwierało się przy błędzie zapytania — teraz zamyka się (okno istnieje, a ochrona nieznana ⇒ „chronione”). Po poprawkach: clippy `-D warnings` 0, 22 + 1 + 20 testów PASS, selektor PL 260/260.
* **Przyjęte bez zmiany (nity):** ponawianie nieudanej rejestracji przy każdej klatce — ograniczone do 2 Hz przez harmonogram odświeżeń (bez ciągłej animacji nie ma pętli); zwolnienie po zamknięciu okna przyciskiem X następuje w następnej klatce; opóźnienie jednej klatki miniatury przy przeciąganiu okna (DWM vs układ egui) — ograniczenie opisane w L-310. Zamknięcie przy błędzie zapytania o ochronę nie ma testu (nie da się wywołać błędu na własnym oknie); NOT RUN.

## 4. Retrospektywa (≤ 10 linii)
* Dobrze: kontroler jako automat na atrapie + cienka warstwa `unsafe`; scenariusz na prawdziwym DWM przeszedł bez poprawek; stan aplikacji sprawdzony przez dziennik zdarzeń, nie przez zrzut ekranu.
* Do poprawy: koszt i wygląd nadal niezmierzone — kolejne zadanie powinno przygotować animowane źródło i licznik `dwm.exe` zweryfikowany przed użyciem.
