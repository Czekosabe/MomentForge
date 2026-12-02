# ADR 0014 — Podział na procesy: biblioteka / odtwarzacz / edytor / worker nagrywania (D-049)

Status: **Proposed** — rekomendacja architektoniczna; **nie zaimplementowano** pełnego procesu tła ani zasobnika (tray). Zatwierdzenie: koordynator/właściciel. Data: 2026-12-02 (Task 009, §28).

## Kontekst

[ADR 0012](0012-ui-framework-egui.md) odnotował ≈ 400 MiB pamięci prywatnej zaraz po starcie okna egui/wgpu (runtime DX12/wgpu i D3D11/MF). Nagrywanie (ADR 0008) wymaga izolacji procesowej Supervisor + Capture Worker. Użytkownik, który tylko nagrywa/ma włączony Instant Replay, nie powinien płacić pamięcią okna biblioteki ani edytora. Jednocześnie Task 009 zabrania budowy pełnego zasobnika w tej fazie.

## Opcje

1. **Jeden proces** (UI + biblioteka + odtwarzacz + nagrywanie) — najprostszy; awaria dekodera lub parsera ubija wszystko; koszt pamięci okna ponoszony zawsze.
2. **Okno na żądanie + lekki proces tła** — proces tła (bez grafiki, bez egui/wgpu) utrzymuje tylko to, co musi działać stale (docelowo: nagrywanie/Instant Replay, ikona zasobnika, skróty), okna biblioteki/odtwarzacza/edytora są osobnymi procesami uruchamianymi na żądanie.
3. **Osobny proces na każdy moduł zawsze** — maksymalna izolacja, najwyższy narzut stały.

## Rekomendacja

Opcja 2, wprowadzana stopniowo:

| Komponent | Proces | Kiedy żyje |
|---|---|---|
| Biblioteka (indeks, skaner, miniatury) + UI | `mf-library` (okno) | tylko gdy okno otwarte; stan trwały w SQLite ([ADR 0013](0013-library-storage-sqlite.md)), więc zamknięcie okna nie gubi nic |
| Odtwarzacz klipu | w tej fazie wątek procesu okna; docelowo osobny proces lub okno | tylko podczas odtwarzania; po zamknięciu wątek/urządzenia zwalniane |
| Edytor | osobny proces/okno (faza przyszła) | tylko podczas edycji |
| Worker przechwytywania + koder | `mf-capture`/`mf-worker` pod Supervisorem (ADR 0008) | tylko podczas nagrywania lub Instant Replay |
| Proces tła / zasobnik | **nie budowany w Task 009** | stały; docelowo najmniejszy możliwy, bez zależności graficznych |

Zasady: (a) żaden moduł nie zakłada obecności innego; (b) komunikacja przez bazę SQLite (WAL pozwala na równoległy odczyt) i ograniczone kolejki komunikatów — bez współdzielonej pamięci w pierwszej wersji; (c) parsowanie wejścia z dysku (kontenery) pozostaje w procesie okna dopóki parser jest `forbid(unsafe_code)` i ograniczony budżetowo ([ADR 0015](0015-container-probe-hardening.md)); dekodowanie przez Media Foundation (natywny kod) jest kandydatem do wydzielenia w pierwszej kolejności; (d) pamięć wszystkich procesów ma być raportowana osobno (private / working set / uchwyty / VRAM).

## Konsekwencje

- Pełna ocena opcji 2 wymaga pomiaru pamięci procesu tła bez grafiki — **nie wykonano** (brak takiego procesu); liczby okna biblioteki są w [raporcie fazy](../phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md).
- Zasobnik, autostart i skróty globalne to zmiany ustawień systemu/uprawnień — wymagają osobnej zgody właściciela.

## Weryfikacja / warunki ponownej oceny

Przed implementacją procesu tła: pomiar jego pamięci i bezczynności na tej samej metodologii; ponowna ocena podziału odtwarzacza po wynikach LIB-12 (wzrost uchwytów/pamięci po cyklach otwierania).
