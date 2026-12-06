# ADR 0035 — Model eksportu i kontrola rozmiaru pliku (D-080)

Status: **REKOMENDOWANY — realizacja Task 015 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-05. Dotyczy `crates/export-core`, `crates/editor/src/export.rs`, `mf-edittool export`, `library-app/src/export_ui.rs`.

## Kontekst

Zapis dokładny (Task 014) umie wyciąć klatki i zakodować H.264+AAC, ale bez wyboru formatu, rozmiaru obrazu, FPS ani rozmiaru pliku. Właściciel potrzebuje eksportu z limitem rozmiaru (np. „max 25 MB”) bez pośredniego zapisu przyciętego klipu.

## Decyzja

1. **Rozszerzamy, nie powielamy:** eksport używa tego samego potoku co zapis dokładny (`edit_core::plan_exact_save` → filtr trim/interleave/concat → proces pomocniczy w Job Object → `run_save`: plik tymczasowy → weryfikacja → publikacja bez nadpisywania → rejestr odzyskiwania). Dochodzą wyłącznie: filtr `scale`/`fps`, sterowanie przepływnością, pomiar, pętla poprawek.
2. **Model w osobnym, czystym crate (`export-core`, `forbid(unsafe_code)`, bez zależności):** żądanie, tabela możliwości, geometria, budżet, kontroler, plan. Testowalny bez okna, FFmpeg i GPU.
3. **Trzy różne obietnice jakości:** *preferowana jakość* (brak obietnicy rozmiaru), *docelowy bitrate* (cel, nie limit), *maksymalny rozmiar* (twardy limit). Panel i CLI nigdy ich nie mieszają; plan pokazuje „ESTYMACJA” osobno od „GWARANCJI” (gwarancja tylko dla pliku zaakceptowanego po pomiarze).
4. **Limit = liczba całkowita bajtów (`u64`), jednostka jest częścią limitu** (MB 10^6, MiB 2^20, GB, GiB); liczba bez jednostki odrzucana; zaokrąglenie zawsze w dół; zakres 64 KiB…1 TiB.
5. **Budżet:** `limit × 8 / rzeczywisty czas wyjścia` − audio wszystkich wybranych ścieżek − narzut kontenera (stały + na klatkę + na pakiet audio; stałe modelu do kalibracji pomiarem) − rezerwa (3 %). Liczony **osobno dla każdego pliku wyjściowego**.
6. **Pętla poprawek:** koduj do własnego pliku tymczasowego → proces kończy się → **zmierz rzeczywiste bajty zamkniętego pliku i ładunek obrazu/dźwięku** → zaakceptuj (≤ limit) albo oblicz nowy bitrate obrazu (jedyny zmieniany parametr, ściśle malejący, margines 2 %/5 %). **Maksymalnie 3 próby.** Brak obcinania pliku. Plik większy od limitu (choćby o 1 bajt) nie jest publikowany; weryfikacja przed publikacją sprawdza limit jeszcze raz (druga niezależna bramka).
7. **Wczesne odmowy:** WebM/AV1/Opus (brak kodera w buildzie LGPL), kombinacje niezweryfikowane, limit bez jednostki, limit niemożliwy do osiągnięcia (wymagany bitrate poniżej minimum), źródło o nieparzystych wymiarach, żądanie powiększenia — **przed** utworzeniem pliku i uruchomieniem kodera.
8. **Geometria:** rozdzielczość nigdy nie rośnie, proporcje zachowane, wymiary parzyste (arytmetyka całkowita); FPS nigdy nie rośnie, konwersja na stałe FPS (CFR) tylko jawna; źródło VFR bez wyboru pozostaje VFR.

## Konsekwencje

* Dokładność kontroli wymaga prawdziwego pomiaru — stałe narzutu i rezerwy są hipotezą do czasu scenariuszy EXP-05…07 (wyniki: PHASE_05_A §8).
* Zmiana kodeka/kontenera na „zweryfikowane” wymaga scenariusza z dowodem (ADR 0036).
