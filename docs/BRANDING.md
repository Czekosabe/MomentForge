# BRANDING — identyfikacja wizualna

Źródło prawdy dla wyglądu marki. Gotowy interfejs **nie** jest projektowany w Phase 00; to kierunek i zasady. Wymagania UI: [REQUIREMENTS.md](REQUIREMENTS.md) (REQ-NFR-06), wizja: [PROJECT_VISION.md](PROJECT_VISION.md).

## 1. Oficjalne logo

| Pole | Wartość (zweryfikowane 2026-11-30, bez modyfikacji pliku) |
|---|---|
| Ścieżka | `assets/branding/Logo MomentForge.png` (spacja w nazwie — cytować ścieżkę w poleceniach) |
| Format | PNG (sygnatura `89 50 4E 47 0D 0A 1A 0A`), 32-bit ARGB |
| Wymiary | 1254 × 1254 px, 96 DPI (metadane) |
| Rozmiar pliku | 450 786 B |
| SHA-256 | `DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9` |
| Tło | **przezroczyste** (próbki narożników: alfa = 0) |
| Zawartość | pomarańczowy młot i kowadło z symbolem odtwarzania (play) na korpusie kowadła, iskry; napis „MomentForge” — „Moment” w kolorze prawie białym, „Forge” w pomarańczowym |

Hash jest kontrolowany przez `scripts/check-docs.ps1` (bramka G0-04). **Plik jest tylko do odczytu dla agentów:** nie nadpisywać, nie przycinać, nie przekodowywać, nie zmieniać nazwy. Jeśli właściciel zmieni logo świadomie, zaktualizować hash w tym pliku i w `scripts/check-docs.ps1` w tym samym zadaniu.

**Uwaga o kontraście:** biała część napisu („Moment”) jest niewidoczna na jasnym tle — logo przeznaczone jest na **ciemne tło** (zgodnie z kierunkiem ciemnego UI). Na jasnych tłach (np. README w jasnym motywie GitHub) użyć wersji dedykowanej, jeśli właściciel ją dostarczy; **nie generujemy** wariantów samodzielnie bez zgody.

### 1a. Oficjalna ikona aplikacji (symbol bez napisu; Task 019, decyzja właściciela 2026-12-07)

| Pole | Wartość |
|---|---|
| Ścieżka | `assets/branding/ikona momentforge.png` (spacje w nazwie — cytować ścieżkę) |
| Format | PNG, RGBA 8 bit, **1254 × 1254 px**, tło przezroczyste |
| SHA-256 | `6C3D3FBF2EEB7FD6337CBFD931293F911D2E83C8072E6D86AD280939D530D19B` |
| Zawartość | sam symbol (młot, kowadło, znak odtwarzania, iskry) bez napisu — czytelny przy małych rozmiarach |
| Rola | **podstawowe źródło ikony aplikacji** (okno, pasek zadań, `.exe`, przyszły zasobnik systemowy, skróty, instalator). Pełne logo (§1) zostaje do większych elementów interfejsu, sekcji „O aplikacji”, dokumentacji i materiałów promocyjnych. |

Oba pliki są **tylko do odczytu** (nie modyfikować, nie przycinać, nie przekodowywać). Oba skróty są kontrolowane: `check-docs.ps1` (DOC-04), `quality.ps1` (Q-03), `make-branding-icons.ps1` (przed i po), `task018-verify-branding.ps1` (przed i po); test negatywny `test-gates.ps1` N7/N7b. Plik źródłowy ma półprzezroczystą obwódkę o czerwonawo-żółtych śladach na krawędziach alfa — jest to cecha materiału właściciela, **nie jest retuszowana**.

## 2. Paleta (wstępna — próbki z logo)

| Rola | Kolor (HEX, próbka z logo) | Uwagi |
|---|---|---|
| Akcent główny (pomarańcz) | `#FD941F` … `#FDA325` | obrys kowadła, litery „Forge” (zakres przejścia gradientu w logo) |
| Ciemny korpus | `#2C2421` | korpus młota/kowadła (ciepły grafit) |
| Tekst jasny („Moment”) | `#FDFCFC` | na ciemnym tle |

Proponowane (do potwierdzenia przy projektowaniu UI): tło główne ciemny grafit zbliżony do `#2C2421`–`#1E1B19` (ciepły odcień z logo) lub neutralny `#1E1F22`; powierzchnie o 1–3 stopnie jaśniejsze; tekst `#EDEBE9`; akcent `#FD941F`; kolory stanu (sukces/ostrzeżenie/błąd) o kontraście spełniającym WCAG AA względem tła. Wartości to **propozycje wizualne**, nie specyfikacja.

## 3. Kierunek stylistyczny

- Ciemny, grafitowy interfejs z pomarańczowymi akcentami; minimalistyczna, nowoczesna stylistyka; nacisk na funkcjonalność.
- Czytelna typografia (bezszeryfowa, dobre cyfry tabelaryczne dla czasów/rozmiarów; krój do ustalenia, licencja otwarta lub systemowa).
- **Brak zbędnych animacji** wpływających na wydajność (animacje tylko tam, gdzie niosą informację; wyłączalne; zgodnie z P2/P3).
- Przejrzyste przedstawianie ustawień i ich **rzeczywistych konsekwencji** (np. szacowany rozmiar MB/min, GB/h, liczba ścieżek, obciążenie) — z jednoznacznymi jednostkami (MB/MiB/Mb/s…, REQ-SIZE-03).
- Nawigacja myszą i klawiaturą (skróty, fokus widoczny); obsługa **High-DPI** (skalowanie 100–250%).
- Akcent pomarańczowy rezerwowany dla elementów głównych/aktywnych; stan błędu nie może polegać wyłącznie na kolorze.

## 4. Zasady wykorzystania logo

1. Używać oryginału z `assets/branding/`; nie edytować (kolory, proporcje, rozmycie, efekty).
2. Zachować margines ochronny ≥ wysokość litery „M” napisu (propozycja) i minimalny rozmiar czytelności (do ustalenia przy projektowaniu ikon).
3. Ikona aplikacji: **od Task 019 aplikacja używa oficjalnego symbolu `ikona momentforge.png`** (§1a) jako ikony okna, paska zadań i pliku wykonywalnego (§6); w Task 018 używano pełnego logo, którego napis jest nieczytelny przy małych rozmiarach. Pełne logo służy do większych elementów, sekcji „O aplikacji”, dokumentacji i materiałów promocyjnych. Własnych wariantów ikony nie tworzymy.
4. Nie używać logo SteelSeries ani sugerować powiązania z GG/SteelSeries; MomentForge jest niezależnym projektem.
5. Eksporty marketingowe/instalator (Phase 09) — dopiero po zatwierdzeniu wariantów.

## 5. Otwarte

Wariant logo na jasne tło; wybór kroju pisma; finalna paleta UI. (Uproszczony wariant ikony czytelny przy 16–24 px dostarczył właściciel — §1a.)

## 6. Oficjalna ikona aplikacji (REQ-BRAND-01, Task 018; źródło zmienione w Task 019 — trwały element projektu)

Właściciel zdecydował (2026-12-07), że aplikacja używa oficjalnej ikony **już teraz** i zezwolił na utworzenie **pochodnych plików ikon wyłącznie przez skalowanie i konwersję formatu**. W Task 018 źródłem było pełne logo; **od Task 019 źródłem jest `ikona momentforge.png` (§1a)**, bo napis pełnego logo jest nieczytelny przy małych rozmiarach. Pochodne pliki (ICO, RGBA, SOURCE.txt) wygenerowano ponownie z nowego PNG. To **nie** jest zgoda na przeprojektowanie marki: bez nowego logo, bez zmian kolorów, kadrowania ani uproszczeń.

| Element | Rozwiązanie |
|---|---|
| Pochodne pliki | `assets/branding/derived/MomentForge.ico` (kontener ICO, wpisy PNG 16/24/32/48/64/128/256 px, kwadratowe, kanał alfa zachowany), `assets/branding/derived/window-icon-256.rgba` (surowy RGBA 256×256), `assets/branding/derived/SOURCE.txt` (skrót SHA-256 źródła). Generator: `scripts/make-branding-icons.ps1` (System.Drawing, interpolacja dwusześcienna; odmawia pracy, gdy skrót logo różni się od §1; sprawdza skrót przed i po). |
| Ikona okna i paska zadań | `egui::ViewportBuilder::with_icon` w `crates/library-app/src/main.rs` (`include_bytes!` z `window-icon-256.rgba`); system używa jej jako dużej i małej ikony okna (pasek zadań, Alt-Tab, pasek tytułu). |
| Ikona pliku `.exe` | `crates/library-app/build.rs` zapisuje minimalny plik zasobów `.res` z bajtów ICO (bez nowych pakietów i bez kompilatora zasobów) i przekazuje go konsolidatorowi; brak ICO = błąd budowania (brak cichego powrotu do ikony domyślnej). |
| Tytuł okna | „MomentForge — Biblioteka i edytor” (bez oznaczeń faz). |
| Kontrola | `scripts/task018-verify-branding.ps1` (BRAND-ICON-01): skrót oryginału przed i po, rozmiary i przezroczystość ICO, bajty ikony w pliku `.exe`, ikona powłoki pliku, `WM_GETICON` (duża/mała) w prawdziwym oknie oraz tytuł. |
| Granice | Nie zmieniamy przypiętych aplikacji ani ustawień Windows; kopia ikony zapisana w skrócie przypiętym przez użytkownika może być odświeżona przez system dopiero po ponownym przypięciu (zachowanie Windows, nie modyfikowane przez projekt). Każdy nowy program okienkowy MomentForge musi używać tej samej ikony. |

Oba oryginały — `assets/branding/Logo MomentForge.png` (§1) i `assets/branding/ikona momentforge.png` (§1a) — pozostają bajt w bajt identyczne (skróty zweryfikowane przed i po pracach Task 019; kontrole: DOC-04, Q-03, N7/N7b, `make-branding-icons.ps1`, `task018-verify-branding.ps1`).

**Przyszłe miejsca użycia (wymóg, bez implementacji w Task 019):** ikona w zasobniku systemowym, skróty (pulpit/menu Start) i instalator używają tych samych pochodnych plików (`MomentForge.ico`); każdy nowy program okienkowy lub skrót MomentForge — tej samej ikony. Pełne logo: sekcja „O aplikacji”, README, materiały promocyjne i duże elementy interfejsu (jeszcze nie wdrożone w oknie — backlog).

## 7. Wdrożony motyw interfejsu (Task 019, D-115, REQ-UX-THEME-01)

**Task 055 (D-314, ADR 0078): paleta zimnego grafitu z polecenia właściciela** — źródło prawdy: `crates/library-app/src/theme.rs` (stałe + testy kontrastu): tło `#101115`, panele `#15161B`, karty `#1A1B21`, pola `#0B0C0F`, widżety `#23242B` / `#2E2F37` / `#3A3C45`, obrys `#3A3B43`, tekst `#F7F7FA`, tekst wtórny `#BFC0C6`, **akcent `#FFA332`** (kolor logo w pliku pozostaje `#FD941F`…`#FDA325`), wypełnienie zaznaczenia `#4D3414`, sukces `#77E9BE`; poniżej wartości poprzedniej palety (historyczne): Tło aplikacji `#1E1B19`, panele `#25211F`, karty `#2E2926`, pola `#171413`, widżety `#38322E` / `#463E39` / `#554A43`, obrys `#4A413C`, tekst `#EDEBE9`, tekst wtórny `#A9A29D`, akcent `#FD941F` (logo), wypełnienie zaznaczenia `#5A3A14`, sukces `#7BC87B`, ostrzeżenie `#F2E05A`, błąd `#F0705F`, informacja `#8CBEEB`, wskaźnik odtwarzania `#FF5A5A`, fala `#6EBE96`. Akcent oznacza zaznaczenie, fokus i główną akcję — nie jest używany do wszystkich elementów. Typografia: czcionka systemowa (bez dołączanych krojów), skala zbliżona do domyślnej egui (L-140). Kolory nie są kopiowane z żadnych zewnętrznych materiałów.

## 8. Pochodna do okna „O MomentForge” (Task 020, REQ-UX-ABOUT-01)

`assets/branding/derived/logo-about-384.rgba` — pełne oficjalne logo (`Logo MomentForge.png`) przeskalowane do 384×384 (surowe RGBA, alfa prosta; wyłącznie skalowanie z zachowaniem proporcji i kolorów), generowane przez `scripts/make-branding-icons.ps1`, opisane w `assets/branding/derived/SOURCE.txt`; osadzane w programie przez `include_bytes!` (bez dekodera obrazów). Oryginalne pliki w `assets/branding/` nie zostały zmienione (hasze w §1).
