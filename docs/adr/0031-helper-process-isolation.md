# ADR 0031 — Proces pomocniczy dla zapisu dokładnego i izolacja pozostałych operacji FFmpeg (D-076)

Status: **REKOMENDOWANY — realizacja Task 014 (lokalna, do przeglądu koordynatora)**. Data: 2026-12-03. Dotyczy `crates/proc-job` (nowy crate, `unsafe` udokumentowane), `crates/editor/src/exact.rs`. Uzupełnia ADR 0020 (izolacja dekodowania).

## Kontekst

Kodowanie dokładne jest długie, obciąża CPU/GPU i uruchamia złożony kod natywny nad danymi z pliku. Awaria w procesie okna zamknęłaby aplikację i mogłaby zostawić niedokończony plik. ADR 0020 postanowił zrezygnować z procesu pomocniczego dla dekodowania odtwarzacza; dla kodowania koszt jest inny (czas rzędu minut, długie życie, potrzeba anulowania).

## Decyzja

1. **Enkoder = osobny proces** (zweryfikowany `ffmpeg.exe`, przypięty SHA-256; ADR 0030). Aplikacja nie ładuje kodeków zapisu do własnego procesu.
2. **`proc-job`:** proces uruchamiany **wstrzymany**, przypisany do **Job Object** z `KILL_ON_JOB_CLOSE` i dopiero wznawiany — nie ma okna, w którym potomek żyje poza zadaniem; śmierć aplikacji zabija całe drzewo (EDIT-22: sprawdzone zabiciem aplikacji). Bez powłoki (argumenty jako lista), bez protokołów sieciowych (`-protocol_whitelist file`).
3. **Ograniczenia:** limit długości linii (4 KiB), stdout (16 MiB), stderr (16 KiB, zachowany ogon), czas bez postępu (timeout zawieszenia), jednoczesność ograniczona (jeden zapis; kolejne pliki po kolei), anulowanie przez `CancelToken` zabija drzewo i czeka na jego zniknięcie. Postęp z `-progress` (jedna linia/próbka, ograniczony kanał).
4. **Awaria:** kod wyjścia, zabicie z zewnątrz (EDIT-23a), przekroczenie limitów → kontrolowany błąd; plik tymczasowy usuwany, nic nie publikowane. Komunikat po zabiciu z zewnątrz jest ubogi („code -1: no message”) — ograniczenie.
5. **Folder roboczy** `mf-exact-<pid>-<czas>` w TEMP (plik `graph.txt`, ~1 KB) usuwany po zakończeniu (po sprawdzeniu ścieżki i nazwy). **Po twardym zabiciu samej aplikacji zostaje** (nic nie może się wykonać) — nieszkodliwe, zapisane jako L-89.

## Skan i remux (badanie wymagane w Task 014)

* **Skan kontenera** (`open_for_edit`) i **remux** (zapis szybki) pozostają w procesie okna: ograniczone otwarcie (`protocol_whitelist=file`, `format_whitelist` MP4/MKV), przypięte DLL, własne limity (ADR 0028). Ich izolacja w procesie pomocniczym jest **możliwa tą samą infrastrukturą** `proc-job`, ale wymaga protokołu wymiany danych (indeks pakietów ma rząd megabajtów) — **nie wdrożona w Task 014**.
* **Minimalny projekt izolacji odtwarzacza FFmpeg (HEVC, domyślnie WYŁĄCZONY, eksperymentalny):** proces `mf-decode` uruchamiany w Job Object z limitem pamięci; wymiana: wspólna pamięć `D3D11` (uchwyt udostępnionej tekstury NT) dla klatek + kanał nazwany dla poleceń/zdarzeń; zegar audio w procesie okna; awaria dekodera = komunikat i zamknięcie sesji, nie aplikacji. Szacowany koszt: duży (nowy protokół, synchronizacja A/V przez granicę procesu). Rekomendacja: wykonać dopiero, gdy HEVC przestanie być eksperymentalny, osobnym zadaniem.

## Ograniczenia

Job Object nie chroni przed samym kodem w procesie okna (skan, remux, odtwarzacz); proces pomocniczy zwiększa powierzchnię (8 przypiętych plików, ich folder jest zapisywalny dla grupy Użytkownicy — ostrzeżenie FFI-R01.3b).
