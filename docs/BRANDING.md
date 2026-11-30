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
3. Ikona aplikacji/favicon: wymaga osobnego, zatwierdzonego przez właściciela wariantu (np. sam symbol młota i kowadła) — **nie tworzymy go w Phase 00**.
4. Nie używać logo SteelSeries ani sugerować powiązania z GG/SteelSeries; MomentForge jest niezależnym projektem.
5. Eksporty marketingowe/instalator (Phase 09) — dopiero po zatwierdzeniu wariantów.

## 5. Otwarte

Wariant logo na jasne tło; ikona aplikacji (`.ico` wielorozmiarowe); wybór kroju pisma; finalna paleta UI.
