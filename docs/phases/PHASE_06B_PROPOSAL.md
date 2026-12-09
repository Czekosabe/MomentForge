# Phase 06-B — propozycja: pierwsze rzeczywiste przechwycenie obrazu własnego okna testowego (Recording Core jako jedyne ujście)

Status: **PROPOZYCJA do decyzji koordynatora — nie rozpoczęta, nie zatwierdzona** (Task 026, weryfikacja końcowa, 2026-12-09). Nie jest Task 027. Żadne przechwytywanie nie zostało uruchomione. Podstawy: [RECORDING_CORE_FOUNDATION](RECORDING_CORE_FOUNDATION.md) §11, [ADR 0007](../adr/0007-capture-lifecycle-scheduling-time.md), [ADR 0008](../adr/0008-capture-process-isolation.md) (kierunek PoC), [PHASE_01_CAPTURE_FINAL_ACCEPTANCE](PHASE_01_CAPTURE_FINAL_ACCEPTANCE.md), D-151.

## 1. Cel i granice

**Cel:** wykazać, że prawdziwy obraz jednego okna (okna testowego utworzonego przez własny proces testowy MomentForge) przechodzi przez **istniejący** `recording-core` (kolejka → stała liczba klatek → helper → zwykły MP4 → niezależna weryfikacja) bez zmiany jego gwarancji. Nie powstaje druga, równoległa implementacja nagrywania.

**Poza zakresem (osobne zadania):** audio w dowolnej postaci (06-C), bufor Instant Replay (06-D), integracja z Game Discovery i z oknem aplikacji (po D-149), UI, skróty, zasobnik, ścieżka zero-copy GPU, przechwytywanie pulpitu/monitora/cudzych okien/gier, fallback DXGI Desktop Duplication, rozstrzygnięcia Q-ARCH-04 i Q-ARCH-06.

## 2. Technologia przechwytywania (na podstawie wcześniejszych PoC)

**Windows.Graphics.Capture (WGC), wyłącznie `CreateForWindow`**, jak w `poc/capture-poc` (`wgc.rs`, `texpool.rs`, `scheduler.rs` — harmonogram CFR, `lifecycle.rs`, `identity.rs`). Dowody z Phase 01 (raport końcowy capture, A04R3 statyczny obraz/oś czasu, H10R, A07R2 uchwyty/porty ALPC) są punktem wyjścia, **nie** dowodem dla kodu produktowego: 06-B ma je powtórzyć na nowym kodzie. Zakaz w tej ścieżce kodu: `CreateForMonitor`, `IDXGIOutputDuplication`, pobieranie pulpitu w jakiejkolwiek formie (kontrola statyczna w bramce, §9).

Konsekwencje znane z PoC, które trzeba uwzględnić w projekcie testów: WGC dostarcza klatki tylko przy zmianie zawartości (okno testowe musi się animować w każdej klatce; statyczna zawartość jest osobnym scenariuszem harmonogramu CFR); każdy `GraphicsCaptureItem` zostawia port ALPC do końca życia MTA procesu (L-18) — stąd izolacja procesowa workera (ADR 0008).

## 3. Wybór i walidacja źródła

Źródłem może być **wyłącznie okno utworzone przez proces testowy `mf-capwin`** (nowe narzędzie testowe w stylu `mf-fakewin`: małe okno niewymagające fokusu — `SW_SHOWNOACTIVATE`, `WS_EX_NOACTIVATE`, narożnik ekranu, kończy się samo po `--seconds`, nie czyta wejścia; rysuje wzorzec Task 026 — 32-bitowy indeks klatki w blokach z wierszem kontrolnym — z licznikiem odświeżanym co klatkę). Walidacja przed pierwszą klatką (każdy warunek niespełniony = odmowa, `BLOCKED`, **bez** powrotu do innego źródła):

1. proces testowy deklaruje na stdout `READY pid=… hwnd=… nonce=…`; nonce (losowy token) jest też w tytule okna i przekazany jako argument — chroni przed dopasowaniem cudzego okna o podobnym tytule;
2. `HWND` istnieje, jest oknem najwyższego poziomu, widocznym i należy do **tego** PID; czas utworzenia procesu odczytany przez uchwyt z minimalnymi prawami (jak Game Discovery) → `SourceBinding { pid, created, hwnd }` z `recording_core::session` (częściowa tożsamość jest odrzucana);
3. dokładnie jedno okno pasuje do nonce; dwa lub zero = odmowa;
4. po starcie tożsamość jest sprawdzana okresowo (co 50 ms jak w PoC) — zmiana PID/czasu/HWND = `SourceLost`, nigdy adopcja.

## 4. Przepływ klatek do Recording Core (bez równoległej implementacji)

* Nowy, mały szew w `recording-core` (**bez zmiany gwarancji**, testy Task 026 pozostają zielone): cecha `FrameSource` (następna klatka lub zdarzenie źródła: `Frame`, `Lost`, `Returned(binding)`), z dotychczasowym generatorem syntetycznym jako jedną implementacją; `pipeline` korzysta z cechy zamiast z wbudowanego wątku producenta. Zdarzenia sterujące i kolejka pozostają tym samym kodem (D-152).
* Nowy crate `crates/capture-win` — **jedyne miejsce z `unsafe`** (WGC, D3D11, odczyt tekstury do pamięci), z `#![deny(unsafe_code)]` poza zinwentaryzowanymi modułami, ADR dla każdego użycia FFI (CLAUDE.md), implementuje `FrameSource` dla jednego HWND.
* Proces: **Capture Worker** (`mf-rec-worker`) hostuje `capture-win` + `recording-core` + helper FFmpeg (jak w ADR 0008: klatki wideo nie przechodzą przez IPC; kanał sterujący to krótkie linie tekstowe `START/STOP/HB/ENDED`). Cienki supervisor w narzędziu testowym (proc-job) uruchamia workera w Job Object `KILL_ON_JOB_CLOSE`.

## 5. Unikanie zbędnych kopii

W 06-B jedna kopia GPU→CPU (tekstura pośrednia `STAGING` + `Map`) do bufora z **ograniczonej puli zwrotnej** (ponowne użycie `Vec<u8>` zamiast alokacji na klatkę — dziś syntetyczny producent alokuje `vec![0u8; w*h*4]` na każdą klatkę); w kolejce klatki są przenoszone, nie kopiowane. Konwersja BGRA→YUV pozostaje w helperze (L-190) — jest to **świadomie niedocelowa** ścieżka; jej koszt jest mierzony i raportowany jako baza. Ścieżka docelowa (tekstura GPU → NV12 na GPU → NVENC, jak `nv12.rs`/`encode_pipeline.rs` w PoC) to osobny krok po 06-B.

## 6. Izolacja procesu i kontrola zasobów

Job Object workera z `KILL_ON_JOB_CLOSE` (helper jest jego potomkiem; test twardego zabicia z Task 026 powtórzony dla workera); supervisor kończy wyłącznie job workera; brak restartów bez nowej autoryzacji (ADR 0008); limit pamięci zadania (Job Object) do ustalenia po pomiarze bazowym; kolejka ≤ 8 klatek i ≤ 1 GiB (istniejące limity); pula tekstur ≤ 4 (PoC). Kompilacje i pomiary przez `scripts/resource-guard.ps1` (RES-01) i rejestr `scripts/budget-ledger.ps1`, sekwencyjnie, nigdy nie zamykać gier ani aplikacji użytkownika.

## 7. Zachowanie przy utracie okna (scenariusze testowe)

| Scenariusz | Oczekiwanie |
|---|---|
| fixture zamyka okno w trakcie | `SourceLost` → okres łaski → `SourceGone`; plik sfinalizowany ze wszystkim, co było przed utratą; nic nie wymyślone |
| po utracie pojawia się **inne** okno (inny PID, ten sam tytuł bez nonce) lub **ten sam tytuł z nowym PID** | odrzucone (`rejected_rebinds`), brak adopcji |
| ten sam proces, to samo okno wraca w okresie łaski (np. po minimalizacji) | wznowienie, luka wypełniona powtórzeniem |
| okno zminimalizowane / przesłonięte innym oknem | zachowanie zmierzone i opisane (WGC przechwytuje zawartość okna niezależnie od przesłonięcia; minimalizacja = brak klatek); żaden obraz spoza okna nie może trafić do pliku |
| zabicie workera (`TerminateProcess`) | helper znika ≤ 10 s, `.part` odzyskiwalny (granice: [RECORDING_CORE_FOUNDATION §6a](RECORDING_CORE_FOUNDATION.md)) |

## 8. Kryteria akceptacji (do zarejestrowania w nagłówku skryptu **przed** oficjalnym przebiegiem; progi poniżej to propozycje)

* **REC-WGC-01** 720p30, 30 s: exit 0, sfinalizowane; wszystkie klatki pliku czytelne (indeks z wiersza kontrolnego), 0 cofnięć; rozliczenie `written − duplicated = offered − dropped`; porzucone ≤ 1 %; liczba **różnych** klatek źródła w pliku raportowana (nie utożsamiana z liczbą klatek wyjścia).
* **REC-WGC-02** 1080p60, 30 s: jak wyżej, porzucenia raportowane i rozliczone, bez progu.
* **REC-WGC-03** zawartość: 100 % klatek pliku niesie poprawny wiersz kontrolny okna testowego (żadnych obcych pikseli); kontrola negatywna (plik z wstrzykniętą obcą klatką → FAIL).
* **REC-WGC-04** utrata okna / obce okno / zabicie workera: wg tabeli §7.
* **REC-WGC-05** zasoby: 25 cykli start/stop w jednym supervisorze — uchwyty, wątki, porty ALPC workera, pamięć prywatna w limitach jak REC-SYN-03; po zakończeniu 0 procesów potomnych; 300 s — nachylenie pamięci ≤ limity jak REC-SYN-04.
* **REC-WGC-06** bezpieczeństwo: wszystkie testy z §9 PASS.
* Mierzone i raportowane bez progu: czas uzbrajania (od startu do pierwszej klatki w pliku — L-197), CPU i pamięć workera i helpera osobno oraz łącznie, GPU (silniki, pamięć dedykowana), przepustowość zapisu na dysk (suma największych rozmiarów plików), liczba klatek źródła dostarczonych/zakodowanych/porzuconych/powielonych/rzeczywiście utraconych.

## 9. Testy bezpieczeństwa

(a) kontrola statyczna w bramce: brak `CreateForMonitor`, `DuplicateOutput`, `GetDC(NULL)`, `BitBlt` z pulpitu i innych źródeł niż `CreateForWindow` w `crates/capture-win`; (b) próba startu na HWND **innego** procesu testowego niż zadeklarowany → odmowa i brak plików; (c) start bez nonce / z częściową tożsamością → odmowa; (d) minimalizacja i przesłonięcie → brak obcych pikseli (REC-WGC-03); (e) brak zapisu poza katalogiem zadania (porównanie listy plików przed/po); (f) brak połączeń sieciowych (jak w Task 026: argumenty helpera bez adresów); (g) fixture nie zabiera fokusu i nie zasłania pracy użytkownika (narożnik, `NOACTIVATE`, ≤ 120 s); (h) po zakończeniu 0 procesów potomnych, brak otwartych uchwytów do plików.

## 10. Plan samodzielnych pomiarów (D-150: wykonuje agent)

Zamrożone binaria i skrypt (`scripts/freeze-measurement.ps1`, generacja `cap-g1`…, każda w osobnym katalogu), manifest po zamrożeniu i weryfikacja po pomiarach; ewaluator sprawdzony kontrolami negatywnymi **przed** oficjalnym przebiegiem (lekcja rec-g1: puste kontrole); przebiegi rozwojowe nieoficjalne i jawnie oznaczone; oficjalne: 720p30/30 s, 1080p60/30 s, 25 cykli, 300 s, scenariusze §7. Nie zakładać tożsamości binariów po późniejszych zmianach źródeł (lekcja L-200).

## 11. Proponowany budżet (do zatwierdzenia przez koordynatora; nie przyznawany samodzielnie)

Łącznie **7200 s** aktywnych kosztownych operacji, w tym **≥ 1800 s zapasu** na końcowy Strict, niezależną weryfikację i publikację: kompilacje i testy deweloperskie 1800 s; pomiary (dwie oficjalne generacje po ≈ 700 s) 1400 s; bramki 1500 s (pełny Strict ≈ 440 s + `test-gates` ≈ 1090 s wg Task 026); przegląd niezależny 400 s; niespodziewane 100 s. Rejestr osobny dla zadania, limity zapisane przez koordynatora.

## 12. Proponowana autoryzacja rzeczywistego przechwytywania (tekst do zatwierdzenia)

> Autoryzuję, w zakresie Phase 06-B, rzeczywiste przechwytywanie obrazu **wyłącznie okna utworzonego przez własny proces testowy MomentForge** (`mf-capwin`, zweryfikowanego nonce, PID i czasem utworzenia procesu), za pomocą Windows.Graphics.Capture `CreateForWindow`, do plików w katalogu zadania (`perf-results/…`). **Nie** autoryzuję: przechwytywania pulpitu ani monitora, okien jakichkolwiek innych aplikacji, rzeczywistych gier, mikrofonu, dźwięku systemowego ani dźwięku innych aplikacji, ani żadnego fallbacku do innego źródła — w razie niemożności zweryfikowania źródła wynik to `BLOCKED`. Okno testowe nie przejmuje fokusu, leży w narożniku ekranu, pokazuje wyłącznie wzorzec testowy bez danych użytkownika i kończy się samo (≤ 120 s). Każde uruchomienie ≤ 300 s; łącznie w ramach budżetu zadania. Nagrania powstają tylko w katalogu zadania, nie są wysyłane poza komputer, a usuwanie ogranicza się do katalogu tymczasowego utworzonego przez zadanie po sprawdzeniu ścieżki. Zasady D-150/D-151, RES-01 i budżetu obowiązują bez zmian; D-149 (rzeczywisty test gry) pozostaje warunkiem integracji wykrywania z nagrywaniem.

## 13. Otwarte pytania do koordynatora

1. Czy dopuścić w 06-B ścieżkę niedocelową (kopia GPU→CPU, konwersja w helperze), a zero-copy odłożyć do 06-D (propozycja), czy wymagać zero-copy od razu?
2. Gdzie ma mieszkać worker: osobny plik binarny w nowym crate `capture-win` (propozycja) czy w `recording-core` (wymagałoby zdjęcia `forbid(unsafe_code)`, nie rekomenduję)?
3. Czy `IsBorderRequired` (żółta ramka WGC) pozostaje domyślne (propozycja: tak, bez zmiany ustawień systemu).
4. Czy budżet §11 jest akceptowalny.
