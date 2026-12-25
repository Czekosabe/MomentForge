# MomentForge

![MomentForge](assets/branding/Logo%20MomentForge.png)

**MomentForge** to projektowana, lekka, lokalna aplikacja dla Windows 11 (pisana w Rust) do zarządzania nagraniami wideo: przeglądania biblioteki klipów, odtwarzania, edycji i eksportu, z opcjonalnym modułem nagrywania gier. Działa w całości na Twoim komputerze: bez konta, bez telemetrii, bez chmury.

> **Stan: wczesny etap badawczy. To nie jest jeszcze aplikacja, którą można zainstalować i używać.** Repozytorium zawiera dokumentację, decyzje projektowe i kod eksperymentalny (prototypy), które mierzą, co jest technicznie możliwe. Nie ma instalatora ani wydania (Releases).

## Do czego MomentForge ma służyć

- Szybka biblioteka klipów, która nie zacina się przy dużej liczbie plików.
- Odtwarzacz z wieloma ścieżkami dźwięku (bez ograniczenia ich liczby) i niezależnym miksowaniem.
- Edycja niedestrukcyjna: oryginalne nagrania nigdy nie są nadpisywane.
- Eksport z kontrolą rozmiaru pliku (np. pod limit wysyłania w komunikatorach).
- Opcjonalne nagrywanie i Instant Replay. Aplikacja ma być w pełni użyteczna **bez** modułu nagrywania.
- Niezależność od innych programów: bez kodu i zasobów SteelSeries GG, bez zależności od SteelSeries Sonar.

Zasady, które obowiązują cały projekt (stabilność przed liczbą funkcji, wydajność tylko z pomiarów, brak nieograniczonych kolejek i cache), opisuje [PROJECT_VISION](docs/PROJECT_VISION.md).

## Aktualny stan rozwoju

Stan na **2026-12-25** (checkpoint rozwojowy: commit 49 `feat(app): redesign the views, keep every function and protect the first fresh frame` — nowy wygląd Startu, Biblioteki, odtwarzacza, edytora i Nagrywania po polsku i angielsku; [galeria widoków](docs/ui-review/README.md) na danych demonstracyjnych. **Instant Replay i nagrywanie monitora nie są dostępne w tej wersji.** To zapis stanu prac, a nie wydanie do codziennego używania: miniatury i odtwarzanie plików MKV zostawiają w programie uchwyty systemowe, które znikają dopiero po jego zamknięciu ([L-383](docs/KNOWN_ISSUES.md)). Bieżący stan: [PROJECT_STATE](docs/PROJECT_STATE.md)).

Wcześniejsze checkpointy — stan na **2026-12-08** (checkpoint rozwojowy: commit 23 `feat(discovery): add evidence-based game discovery engine` — Task 025: **silnik wykrywania gier** (patrz sekcja „Wykrywanie gier” poniżej) — to wykrywanie, nie nagrywanie; poprzedni: commit 22 `fix(gates): finalize Task 024 verification and harden publication evidence` — domknięcie Task 024 i dowodów publikacji; poprzedni: commit 21 `feat(media): extend HEVC source compatibility and harden publication evidence` — Task 024: źródła HEVC (Main, 8 bitów, SDR, 4:2:0; MP4 i MKV) w zapisie szybkim i eksporcie, zweryfikowane na materiale syntetycznym z kontrolą zawartości klatek i dźwięku; odtwarzanie HEVC w oknie pozostaje eksperymentalne i w tym zadaniu niezmierzone, zapis dokładny z HEVC niedostępny; naprawione wiązanie dowodu publikacji z drzewem; [raport](docs/phases/EXTENDED_MEDIA_COMPATIBILITY.md)); poprzedni: commit 20 `feat(library): add smart collections, tags and advanced clip organization` — Task 023: tagi, notatki, kolekcje ręczne i inteligentne (typowane reguły bez surowego SQL), filtrowanie AND/OR/NOT, grupowanie, operacje zbiorcze na jednej bazie SQLite; dane organizacji po tożsamości klipu, nigdy w plikach nagrań; edytor reguł nie był jeszcze sprawdzony w prawdziwym oknie; [raport](docs/phases/ADVANCED_LIBRARY_ORGANIZATION.md)); poprzedni: commit 19 `fix(media): harden exact seeking and smart render verification` — Task 022: bezpieczniejszy dokładny seek (materiał z odświeżaniem stopniowym: dokładnie do 30 s, dalej jawna odmowa), mocniejszy walidator i kontrakt publikacji **eksperymentalnego** narzędzia smart renderingu; ocena końcowa: poprawne, ale zbyt kosztowne czasowo — **nie funkcja programu**; [raport](docs/phases/SMART_EVALUATION_SAFE_PLAYBACK.md)); poprzedni: commit 18 `feat(media): add verified experimental smart rendering and safe GOP access` — Task 021: wspólny dowód bezpiecznych punktów dostępu (szybszy dokładny seek tam, gdzie jest dowód), walidator i **eksperymentalne** narzędzie wiersza poleceń do badań nad smart renderingiem (**nie funkcja programu**; [raport](docs/phases/SAFE_SMART_RENDERING.md)); poprzedni: commit 17 `feat: improve playback responsiveness and desktop workflow` — Task 020: lepsza responsywność seeku (podgląd podczas przeciągania, dokładny seek przy puszczeniu), nowy układ biblioteki i edytora, okno „O MomentForge”, badanie wykonalności smart renderingu (**laboratorium — nie funkcja programu**; [raport](docs/phases/SEEK_SMART_UX.md)); poprzedni: commit 16 `feat: refine media editing, application styling and development workflow` — Task 018 (praktyczna walidacja na prawdziwych nagraniach, oficjalna ikona) i Task 019 (poprawki edytora, motyw interfejsu, mniejsze zużycie pamięci eksportu, delegowana kontrola publikacji; [raport 019](docs/phases/PRACTICAL_REFINEMENT.md)); poprzedni: `0b20bed`, commit 15: `feat(ux): add timeline previews, edit recovery and reliable library watching`; wcześniejszy: `e90a2f9`, commit 14). Projekt jest w fazie 01 („Technical Proof of Concept”), która **nie jest ukończona**; równolegle trwa faza 02 (biblioteka), też **nieukończona**. Źródło prawdy: [PROJECT_STATE](docs/PROJECT_STATE.md). Fazy 03-A (odtwarzacz wielościeżkowy), 04-A/04-B (edytor, zapis) i 05-A (eksport) są wykonane jako checkpointy rozwojowe i także **nieukończone** (zob. niżej).

### Ukończone

- Fundament projektu: dokumentacja, wymagania, architektura wstępna, plan faz, bramki jakości (faza 00, zamknięta i zatwierdzona).
- Lokalne bramki jakości (formatowanie, lint, testy, audyt zależności i licencji, kontrola unsafe) uruchamiane na komputerze autora, **bez zdalnego CI**.

### Eksperymentalne (prototypy z pomiarami, nie funkcje produktu)

| Obszar | Co sprawdzono | Ważne ograniczenia |
|---|---|---|
| Przechwytywanie obrazu (Windows Graphics Capture, DXGI) | Własne okno testowe i jeden monitor; izolacja w osobnym procesie roboczym | Brak testów na grach, w pełnym ekranie wyłącznym i z anty-cheatem |
| Kodowanie sprzętowe H.264 | Ścieżki NVENC (NVIDIA) i AMD VCN przez Media Foundation | Para AMD→AMD nie jest kwalifikowana do automatycznego wyboru; część scenariuszy ma zachowany wynik FAIL |
| Odtwarzanie i miksowanie | Dekodowanie sprzętowe H.264, dokładne przewijanie, miksowanie 1–8 ścieżek | Bez okna odtwarzacza i bez urządzenia audio w tym PoC; HEVC nieobsługiwane przez ten backend na testowej maszynie; test cyklu życia L38-B ma zachowany wynik FAIL |
| Interfejs i wirtualizacja listy | Okno egui/eframe, lista do 50 000 **syntetycznych** wpisów, miniaturki | To nie jest biblioteka na prawdziwych plikach; zużycie pamięci 400–660 MiB jest znanym ryzykiem |
| Biblioteka klipów (Phase 02-A/02-B) | Foldery → indeks SQLite → metadane → lista/siatka, sortowanie, filtry, miniatury (cache dyskowy 256 MiB z czyszczeniem), natywne okno „Dodaj folder”, dane aplikacji w `%LOCALAPPDATA%\MomentForge`, odtwarzanie H.264 w oknie (zob. wiersz „Odtwarzacz” poniżej); **dane użytkownika (ulubione, gra) przeżywają usunięcie i ponowne dodanie folderu** (tożsamość klipu = odcisk treści, schemat v2 z migracją); 50 000 rekordów w SQLite i 1000 plików testowych | **Checkpoint rozwojowy, nie gotowy produkt.** Okno jako całość przekracza próg pamięci 800 MiB (LIB-14R: FAIL; sam renderer ≈ 452 MiB); historyczne LIB-12 i LIB-14 zachowują FAIL; wygląd interfejsu i ręczny wybór folderu nie były oceniane przez człowieka; odcisk klipu to dowód pośredni, nie gwarancja identyczności pliku |
| Odtwarzacz wielościeżkowy (Phase 03-A) | Panel odtwarzacza w oknie biblioteki: odtwarzanie, pauza, wznowienie, stop, dokładny seek na materiale syntetycznym, głośność główna i wyciszenie, **lista ścieżek audio z niezależną głośnością i wyciszeniem każdej** (zmierzone 1, 2, 4 i 8 ścieżek), wyjście audio przez WASAPI w trybie współdzielonym (bez trybu wyłącznego, bez zmiany ustawień Windows), jasne komunikaty o błędach i formatach; pięć rzeczywistych klipów z własnej biblioteki SteelSeries GG Moments otwiera się i odtwarza | **Checkpoint rozwojowy, nie gotowy produkt.** Zmierzona synchronizacja audio–wideo dotyczy **etapu prezentera** (model zegara urządzenia), a **nie** fizycznej synchronizacji głośników i monitora. Na rzeczywistych klipach: **dokładność seek (PLY-13) i obecność dźwięku na części ścieżek są nierozstrzygnięte** (FAIL; nie ustalono, czy to cisza w nagraniu, czy błąd). **HEVC nie jest obsługiwane w oknie** (Media Foundation na testowej maszynie nie dekoduje HEVC; w oknie otwiera się tylko H.264). Eksperymentalny backend FFmpeg (HEVC 8/10-bit, 4K, D3D11VA; **tylko przez narzędzie `mf-playtool`**, biblioteki FFmpeg lokalnie, nie dołączone do repozytorium) i diagnoza dźwięku z klipów GG: dźwięk jest wykazany w 90 z 90 zbadanych okien, a cisza części ścieżek jest zapisana w plikach; dokładność seeku PLY-13R-V nadal FAIL. Pamięć okna przy generowaniu miniatur nadal przekracza próg 800 MiB (LIB-14R2: FAIL, maks. 826,6 MiB); kontrolę wyglądu wykonano na zrzutach deweloperskich, nie przez człowieka |

### Checkpoint edytora, zapisu i eksportu (Phase 04-A, 04-B, 05-A; rozwojowy, nie produkt)

W oknie biblioteki działa **edytor wielu zakresów** (podgląd połączony, edycja niedestrukcyjna — oryginał nigdy nie jest nadpisywany), **zapis szybki** bez ponownego kodowania i **zapis dokładny do klatki** (ponowne kodowanie H.264 + AAC, kodowanie sprzętowe NVENC lub Media Foundation), odzyskiwanie niedokończonych zapisów po awarii oraz **eksport z kontrolą rozmiaru pliku** (twardy limit w bajtach, do 3 prób; jeśli limit jest nieosiągalny, nic nie jest publikowane). Skan pliku i zapis szybki działają w osobnym procesie pomocniczym (`mf-mediahelper`), a ładowanie bibliotek FFmpeg jest utwardzone (ścieżki bezwzględne, weryfikacja skrótów). Doświadczalnie dostępny jest też backend FFmpeg (HEVC) w oknie.

**Opublikowany checkpoint `e90a2f9`** zawiera także: domknięcie eksportu (MP4/MKV × H.264/HEVC + AAC, tryby audio, ograniczona kolejka), widoki folderów i zapisane widoki, **dokładną liczbę obrazów wyniku** (L-105 naprawione), MP4 bez ukrytego ostatniego obrazu (L-108 naprawione), **walidację pliku wynikowego przez pełne dekodowanie** (równość liczby obrazów, start audio, limit rozmiaru), bezpieczną nawigację („Otwórz klip”, „Otwórz wynik”, pytanie o niezapisane zmiany). Pierwszy checkpoint z tymi funkcjami (`a1f76a6`) miał jeszcze defekty L-105/L-108/L-109; w `e90a2f9` są naprawione i sprawdzone w oknie na danych syntetycznych. Walidator nie wykrywa każdego przesunięcia sygnału audio przy poprawnych czasach pakietów (L-118) — nie należy traktować go jako dowodu synchronizacji.

**Opublikowane w `0b20bed` (Task 017-T B/C, 017-U i 017-V):** miniatury i przebiegi fali na osi czasu, **autosave opisu edycji i odzyskiwanie po restarcie lub awarii procesu** (najdłuższy czas niezapisanej zmiany ≈ 3 s; bez twierdzenia o odporności na utratę zasilania), **watcher folderów** (nowy plik pojawia się w bibliotece po ≈ 3–4 s bez skanowania; skanowanie uzgadniające po utraconych zdarzeniach). Wyniki na materiale syntetycznym: EDT-PROJECT-01 8/8, LIB-WATCH-01 14/14, scenariusz UX-FINAL-01 17/17 w prawdziwym oknie; kryterium pamięci UX-RES-01 nadal **FAIL** (+34,7 MiB wobec 20 MiB). W Task 017-V poprawiono przyczynę zawodności watchera (L-129; folder jest „uzbrojony” przed powrotem z `start`, po uzbrojeniu następuje skan uzgadniający): WATCH-R00…R06 i LIB-WATCH-01 przechodzą na lokalnym NTFS i danych syntetycznych, ale **L-129 pozostaje otwarte** (zasoby sieciowe i bez powiadomień niesprawdzone, brak okresowego skanowania zapasowego — nie twierdzimy, że żaden plik nie może zostać pominięty). Diagnostyka pamięci w oknie 10 cykli nie wykazała nieograniczonego wzrostu (L-130 otwarte). Prawdziwe nagrania, pełna obsługa HEVC/VFR/HDR, godzinne źródła i ręczna ocena interakcji nie były sprawdzane; to nie jest ukończony produkt.

**Ważne ograniczenia:** to checkpoint **rozwojowy**, nie ukończony produkt. Nie ma instalatora; biblioteki FFmpeg (zbudowane lokalnie z wydania LGPL) **nie są w repozytorium** — okno z nimi uruchamia się tylko u autora/dewelopera. Część kryteriów ma zachowany wynik FAIL w historii (m.in. cykle otwarcia/zamknięcia H.264, EXP-14 z pierwszej generacji pomiarowej), a pełna ręczna ocena interakcji w oknie, pamięć okna i zachowanie na prawdziwych nagraniach **nie zostały ocenione**. Funkcje oznaczone wyżej jako lokalne nie są częścią opublikowanego checkpointu.
### Wykrywanie gier (Game Discovery; Task 025, checkpoint rozwojowy — **tylko wykrywanie, bez nagrywania**)

Crate `game-discovery` z narzędziem wiersza poleceń `mf-gamedisc` rozpoznaje na komputerze użytkownika, który uruchomiony program wygląda na grę — na podstawie dowodów (reguła użytkownika, zainstalowana gra ze Steam lub Epic, układ biblioteki sklepu z prawdziwym oknem, szczególny przypadek Minecrafta), a nie samej nazwy pliku — i odróżnia grę od launchera, procesu pomocniczego, przeglądarki, odtwarzacza i nakładki. Tożsamość procesu to PID wraz z czasem utworzenia (odporna na ponowne użycie PID); reguła `block` jest bezwzględna. To **silnik decyzyjny**: nie przechwytuje obrazu ani dźwięku, niczego nie nagrywa, nie ingeruje w procesy gier (tylko odczyt), nie jest zintegrowany z oknem aplikacji.

| Co sprawdzono | Stan |
|---|---|
| Testy jednostkowe i kontraktowe na scenariuszach syntetycznych; testy na prawdziwym Windows z kontrolowanymi oknami testowymi; pomiar kosztu własnego procesu (CPU poniżej 3% jednego rdzenia, pamięć stabilna) | zaliczone |
| Odczyt zainstalowanych gier Steam i Epic na rzeczywistej instalacji autora | zaliczone (to identyfikacja instalacji, nie dowód wykrycia uruchomionej gry) |
| Inne launchery (GOG, EA, Ubisoft, Battle.net, Xbox/Microsoft Store …), Minecraft Bedrock | **nieobsługiwane lub niezweryfikowane** |
| Wykrywanie podczas prawdziwej rozgrywki, rzeczywisty fokus i przełączanie okien, wiele monitorów i DPI, pełny ekran wyłączny, wpływ na liczbę klatek gry | **nie wykonano** — [opis testu](docs/MANUAL_GAME_DETECTION_TEST.md); planowany jako samodzielny etap projektu — właściciel nie wykonuje testów deweloperskich (D-150); jego wynik nadal jest warunkiem przed integracją z nagrywaniem |

Szczegóły i ograniczenia: [raport Task 025](docs/phases/GAME_DISCOVERY.md), [ADR 0057](docs/adr/0057-game-discovery-engine.md). Automatyczne nagrywanie (Recording Engine) **nie istnieje** — jest planowane w kolejnej fazie.

### Fundament silnika nagrywania (Task 026, Phase 06-A; kandydat rozwojowy — **to jeszcze nie jest nagrywarka**)

Crate `recording-core` zawiera rdzeń przyszłego silnika nagrywania i potok zapisu sprawdzony wyłącznie na **wygenerowanych** źródłach (obraz z indeksem klatki, tony z kliknięciami): automat sesji z utratą i powrotem źródła (inne okno nigdy nie jest przyjmowane), ograniczoną kolejkę klatek z liczonym gubieniem, stałą liczbę klatek na wyjściu, zapis wideo przez helper FFmpeg (kodowanie sprzętowe NVENC) do fragmentowanego pliku odpornego na awarię, wiele niezależnych ścieżek dźwięku, odzyskiwanie po przerwaniu procesu, księgę segmentów z przypinaniem (model bufora Instant Replay — to model, nie bufor) oraz politykę miejsca i rozmiaru. Odzyskiwanie po awarii dotyczy **zabicia procesu** (traci się ostatni niedokończony ≈ 1 s; nagranie krótsze niż ok. 1,5–2 s nie jest odzyskiwalne; odporności na awarię zasilania lub dysku nie deklarujemy), a błąd zapisu i brak miejsca są obsługiwane kontrolowanym zatrzymaniem (zweryfikowane **symulacją**, rzeczywisty pełny dysk: NOT RUN). Wynik każdego scenariusza jest weryfikowany niezależnie (ponowne zdekodowanie pliku). **Nie istnieje:** przechwytywanie ekranu, mikrofonu i dźwięku aplikacji, integracja z oknem i z wykrywaniem gier, Instant Replay, skróty klawiszowe. Format zapisu (fragmentowany MP4 + surowe PCM) i FFmpeg/NVENC to **backend testowy**, nie decyzja produktowa. Szczegóły i ograniczenia: [raport Task 026](docs/phases/RECORDING_CORE_FOUNDATION.md), [ADR 0058](docs/adr/0058-recording-core-foundation.md); następny etap to wyłącznie propozycja: [Phase 06-B](docs/phases/PHASE_06B_PROPOSAL.md).

### Przechwytywanie okna testowego (Task 027, Phase 06-B; kandydat rozwojowy — **to nadal nie jest nagrywarka gier**)

Silnik nagrywania potrafi teraz nagrać **jedno okno utworzone przez własny proces testowy** przez Windows Graphics Capture (okno → przechwycenie → Recording Core → koder sprzętowy → MP4), z dowodem tożsamości okna i sprawdzeniem wyniku obraz po obrazie. MomentForge rzeczywiście nagrywa kontrolowane okno testowe Windows, ale zmierzono to tylko na oknie własnego procesu testowego, na jednej maszynie i z koderem NVENC: 720p30, 1080p30 i 720p60 bez brakujących obrazów okna, 300 s 720p30 bez strat; **1080p60 było w Task 027 niestabilne (L-205, wynik historyczny)** — w Task 028 ustabilizowane wyłącznie dla kontrolowanego źródła D3D (patrz niżej). **Nie zbadano:** gier (rzeczywiste gry nie były nagrywane), wpływu na liczbę klatek gier, pełnego ekranu, HDR, DRM, innych aplikacji, innych kart graficznych, rozdzielczości powyżej 1080p, opóźnienia szkło→plik; **nie wykonano rzeczywistego przechwytywania dźwięku**. Brak interfejsu użytkownika, brak nagrywania pulpitu i cudzych okien.
### Stabilizacja 1080p60 (Task 028; checkpoint rozwojowy z udokumentowanymi ograniczeniami)

Nagrywarka okna testowego 1080p60 jest stabilna **wyłącznie na kontrolowanym źródle D3D** (własne okno testowe, jedna maszyna, NVENC): 3 × 30 s — 0,056 / 0 / 0 % utraty od źródła do pliku, 300 s — 0 %. Dla okien GDI obowiązuje ograniczony zakres gwarancji od chwili dostarczenia obrazu (L-221); jeden historyczny FAIL pomiaru przyjęty przez koordynatora jako jawne odstępstwo (D-187). Brak testów gier i pomiaru „szkło → plik”. Szczegóły: [raport Task 028](docs/phases/CAPTURE_FINAL_FIXES_R4.md), [ADR 0060](docs/adr/0060-capture-slot-smoothing-and-trace.md).

### Przechwytywanie dźwięku własnych procesów testowych (Task 029, Phase 06-C; kandydat rozwojowy — **to nie jest przechwytywanie dźwięku gier**)

Silnik nagrywania potrafi przechwycić dźwięk **wybranych, zweryfikowanych procesów testowych** (WASAPI process loopback w trybie drzewa procesu docelowego, każdy proces na osobnej ścieżce) razem z obrazem, na wspólnej osi czasu. Tożsamość źródła (PID, czas utworzenia, pełna ścieżka i SHA-256 pliku z listy dozwolonych, proces uruchomiony przez sterownik testu, całe drzewo procesów) jest sprawdzana przed aktywacją, po niej, przed pierwszymi próbkami i co 100 ms w trakcie (odpytywanie nie jest gwarancją izolacji dowolnego drzewa procesów — dlatego zakres ogranicza się do własnych procesów testowych, L-234). **Nie ma** mikrofonu, dźwięku całego systemu, loopbacku urządzenia, trybu wykluczania ani dźwięku gier i innych aplikacji. Wyniki i ograniczenia: [raport Task 029](docs/phases/PROCESS_AUDIO_CAPTURE.md), [ADR 0061](docs/adr/0061-process-loopback-audio-capture.md).

### Zegar dźwięku i korekcja dryfu (Task 030, Phase 06-D; kandydat rozwojowy — **sprawdzone wyłącznie na zegarach symulowanych**)

Każda ścieżka dźwięku śledzi tempo swojego źródła i — gdy zegar źródła odbiega od zegara nagrywania o co najmniej 20 ppm — koryguje je ograniczonym resamplingiem (±1000 ppm), bez skoków przebiegu i z rozliczeniem każdej dodanej lub usuniętej ramki; bez dryfu dźwięk przechodzi bez zmian. Przechwytywanie process loopback nie udostępnia zegara urządzenia (`IAudioClock`: brak interfejsu), dlatego korekcję sprawdzono na deterministycznych źródłach symulowanych (±50…±250 ppm, także 280 s przy 1080p60: znaczniki ≤ 0,5 ms od zegara, 0 skoków); rzeczywisty niezależny zegar (np. mikrofon) nie był mierzony. Utrata źródła, nieciągłości, błędne znaczniki i przeciążenie kończą się jawnie i są liczone; dźwięk nigdy nie przechodzi na inne źródło.

### Ciągłość dźwięku na nieciągłościach zegara (Task 031; kandydat rozwojowy — **sprawdzone wyłącznie na źródłach symulowanych**)

Gdy dźwięk źródła musi zostać dopasowany do osi czasu (luka — wstawiona cisza, nakładanie — odrzucone ramki, utrata źródła), krawędzie są łagodzone krótkimi rampami 10 ms zbudowanymi wyłącznie z próbek tej samej ścieżki: cisza luki pozostaje ciszą, utrata danych jest nadal liczona i zapisywana, po utracie źródła nic nie trafia do nagrania, a bez takich zdarzeń dźwięk przechodzi bit w bit. Na pliku AAC 128 kb/s pozostaje artefakt kodeka przy lukach (≈ 50 dB poniżej sygnału; udokumentowane ograniczenie L-242); próg izolacji niezależnych źródeł pozostaje 60 dB.

### Wspólny model źródła przechwytywania (Task 033, Phase 06-F; commit 31 — **model, nie wybór okien użytkownika**)

Gra, wybrane okno i wybrany monitor korzystają z jednego opisu źródła i jednego silnika nagrywania: wykrycie, świadomy wybór, zgoda (domyślnie odmowa), start, utrata i zakończenie są rozdzielonymi krokami, a utracone źródło nigdy nie jest zastępowane innym oknem ani monitorem. W tym etapie nagrywać można **wyłącznie okna własnych procesów testowych**; monitor i gra mają tylko kontrakt (bez przechwytywania), listy okien użytkownika jeszcze nie ma. Wybór właściwego okna potwierdzono na zdekodowanych plikach (generacja `src-g2`: 130 PASS / 0 FAIL, w tym regresja 1080p60); regresję dźwięku potwierdzono tylko częściowo, przebiegiem deweloperskim (D-242). Szczegóły: [raport Task 033](docs/phases/COMMON_SOURCE_MODEL.md), [ADR 0065](docs/adr/0065-common-capture-source-model.md).

### Wybór okna i ręczne nagrywanie (Task 034, Phase 06-G; commit 32 — **sprawdzone wyłącznie na własnych oknach testowych**)

W `mf-library` przycisk „Nagrywanie okna” otwiera listę okien (ikona, tytuł, aplikacja i rozróżnienie okien jednej aplikacji). Zaznaczenie okna niczego nie nagrywa; nagranie zaczyna dopiero „Rozpocznij nagrywanie”, a stan „Nagrywanie” pojawia się po otrzymaniu pierwszego obrazu. Nagrywany jest wyłącznie obraz wybranego okna (bez dźwięku), także gdy jest zasłonięte; po zamknięciu, ponownym utworzeniu lub długiej minimalizacji okna nagranie kończy się i nie przechodzi na inne okno ani monitor. Okno jest rozpoznawane po procesie, czasie jego uruchomienia, uchwycie, klasie i pliku programu — nie po tytule. Ograniczenia tego etapu: jedno nagranie naraz, do 300 s, plik nie trafia automatycznie do biblioteki; pełna lista okien sesji nie była jeszcze testowana na rzeczywistych aplikacjach. Szczegóły: [raport](docs/phases/WINDOW_PICKER.md).

### Konfigurowalne skróty globalne (Task 035, Phase 06-I; commit 33 — **bez dowodu fizycznego naciśnięcia i bez testu w grach**)

Panel „Skróty klawiszowe” w `mf-library`: główny przełącznik (domyślnie wyłączony — skróty trzeba świadomie włączyć), zmiana kombinacji, wyłączenie pojedynczej akcji, przywrócenie domyślnych przypisań i czytelny stan rejestracji (także konflikt z inną aplikacją — bez zastępowania cudzych skrótów). Na razie jedna akcja: rozpoczęcie i zatrzymanie nagrywania wybranego okna — skrót przechodzi przez te same kontrole co przycisk (bez wybranego okna nagranie się nie zaczyna). Rejestracja przez standardowy mechanizm Windows, bez odczytu innych klawiszy. Sprawdzono rzeczywistą rejestrację, konflikty i zwolnienie między własnymi procesami oraz obsługę skrótu przy zminimalizowanym oknie; fizycznego naciśnięcia podczas gry nie testowano. Szczegóły: [raport](docs/phases/GLOBAL_HOTKEYS.md).

### Wybór monitora (Task 036, Phase 06-H — **nagrywanie monitora zablokowane do weryfikacji na rzeczywistym sprzęcie**)

Okno „Nagrywanie” w `mf-library` ma przełącznik „Okno / Monitor”. W trybie monitora lista pokazuje podłączone monitory (nazwa, oznaczenie głównego, rozdzielczość, częstotliwość, orientacja, pozycja i dostępność) — odczytywane są wyłącznie metadane konfiguracji ekranów, bez obrazu i bez miniatur. Wybór monitora niczego nie uruchamia, a nieaktualny wybór (odłączenie, zmiana konfiguracji ekranów) jest odrzucany, nigdy zastępowany innym monitorem. **Samo nagrywanie monitora jest w tej wersji zablokowane w kodzie:** przycisk i skrót klawiszowy odmawiają z widocznym powodem, a moduł nagrywania odmawia, zanim cokolwiek utworzy. Kod ścieżki przechwytywania istnieje, ale nigdy nie był uruchomiony — zostanie zwolniony dopiero po weryfikacji na rzeczywistym sprzęcie za osobną zgodą. Sprawdzono model wyboru, politykę i blokady testami na syntetycznych konfiguracjach monitorów oraz zachowanie interfejsu na własnej instancji aplikacji. Szczegóły: [raport](docs/phases/MONITOR_CAPTURE.md).

### Lokalizacja: polski i angielski (Task 037, LOC-1 — **fundament, nie pełne tłumaczenie aplikacji**)

Interfejs `mf-library` wybiera język automatycznie według języka interfejsu użytkownika Windows (polski → polski; każdy angielski, każdy inny i niewykrywalny → angielski), a w ustawieniach można wybrać „Automatyczny / Polski / English”; wybór jest zapamiętywany, zmienia się bez restartu (także podczas nagrywania) i nie zmienia ustawień Windows. Teksty są w osobnych zasobach (angielski jest bazowy i zapasowy), a kolejne języki można dodać bez zmiany logiki. **Przetłumaczone są na razie** nawigacja, okno języka, nagrywanie (wybór okna i monitora) i skróty klawiszowe; biblioteka, odtwarzacz, edytor, eksport i pozostałe ekrany pozostają po polsku (kolejny etap). Znane ograniczenie jakości nagrywania: 1080p60 bywa niestabilne w zmiennych warunkach dostarczania klatek (nieobecne obrazy i powtórzenia ponad limitem 0,5 % w części nagrań; przyczyna nie jest ustalona, a wpływ tego etapu w ciężkim reżimie nie jest rozstrzygnięty) — publikacja tego etapu następuje na podstawie udokumentowanego odstępstwa koordynatora, bez deklaracji stabilności 1080p60 (szczegóły: [raport](docs/phases/LOCALIZATION_FOUNDATION.md), [KNOWN_ISSUES](docs/KNOWN_ISSUES.md)).

### Planowane (jeszcze nieimplementowane)

Pełna obsługa języka polskiego i angielskiego (wybór według języka Windows i ręcznie w ustawieniach; dziś interfejs jest tylko po polsku), nagrywanie wybranego monitora (po weryfikacji na rzeczywistym sprzęcie), dopracowanie biblioteki (koszt renderera, uchwyty, watcher systemu plików, tagi), dokładny seek na rzeczywistych klipach i weryfikacja ich dźwięku, pełna obsługa HEVC, domknięcie silnika eksportu (formaty, presety, kolejka), produkcyjny moduł nagrywania, Instant Replay, instalator i aktualizacje. Szczegóły i kolejność: [ROADMAP](docs/ROADMAP.md).

## Roadmapa

| Faza | Zakres | Status |
|---|---|---|
| 00 | Fundament projektu | Zamknięta |
| 01 | Prototypy techniczne (przechwytywanie, kodowanie, odtwarzanie, UI) | W toku, nieukończona |
| 02 | Rdzeń multimediów i biblioteka | Fazy 02-A i 02-B opublikowane jako checkpointy rozwojowe; nieukończona (LIB-12 i LIB-14: FAIL historycznie, LIB-14R: FAIL) |
| 03 | Odtwarzacz | Faza 03-A i 03-A2/B wykonane jako checkpointy rozwojowe; nieukończona (PLY-13R-V FAIL, LIB-14R2 FAIL; HEVC tylko przez `mf-playtool`, eksperymentalnie) |
| 04 | Edytor klipów | Fazy 04-A i 04-B wykonane jako checkpointy rozwojowe; nieukończona (EDIT-14: FAIL w historii) |
| 05 | Silnik eksportu | Faza 05-A wykonana jako checkpoint rozwojowy (limit rozmiaru pliku); nieukończona |
| 06 | Silnik nagrywania | W toku: kroki 06-A…06-D, Task 031, 06-F (model źródła), 06-G (wybór okna), 06-I (skróty globalne) jako kandydaci rozwojowi (źródła syntetyczne, własne okna i procesy testowe); 06-H (wybór monitora) z nagrywaniem monitora zablokowanym do rzeczywistej weryfikacji; bez gier, przechwytywania monitora i mikrofonu |
| 07 | Instant Replay | Planowana |
| 08 | Wydajność i niezawodność | Planowana |
| 09 | Wydanie i integracje | Planowana |

Kolejna faza zaczyna się dopiero na osobne zadanie zatwierdzone przez właściciela.

## Wybrane potwierdzone wyniki pomiarów (z ograniczeniami)

Wszystkie liczby pochodzą z rzeczywistych uruchomień na jednym laptopie (Ryzen 5 5600H, RTX 3060 Laptop + iGPU AMD, Windows 11), na materiałach **syntetycznych**, z zamrożonym buildem i manifestem plików. Surowe wyniki leżą lokalnie, poza repozytorium. Nie są to benchmarki gotowego produktu ani porównanie z innymi programami.

| Co | Wynik | Ograniczenia metodologii |
|---|---|---|
| Przechwytywanie okna 1080p60, 10 min (Phase 01, PoC samego przechwytywania) | 99,994% unikalnych klatek | Własne okno testowe, jedno urządzenie; to wynik PoC samego przechwytywania, **nie nagrywarki**. Nagrywarka: w Task 027 1080p60 było niestabilne (wynik historyczny, L-205); w Task 028 ustabilizowano 1080p60 **wyłącznie na kontrolowanym źródle D3D** (własne okno testowe, NVENC: 3 × 30 s — 0,056 / 0 / 0 % utraty od źródła do pliku, 300 s — 0 %); dla okna GDI obowiązuje ograniczony zakres gwarancji od chwili dostarczenia obrazu (L-221); brak testów gier |
| Dekodowanie 1080p60 H.264, 300 s | 0 klatek spóźnionych, dekodowanie sprzętowe potwierdzone licznikami silników GPU | „Prezentacja” = konwersja do powierzchni poza ekranem, bez fizycznego wyświetlenia |
| Dokładne przewijanie (seek) | p95 = 114 ms, 0 błędnych klatek | Pliki syntetyczne o znanej strukturze |
| Dźwięk dwóch własnych procesów testowych + obraz 1080p60, 280 s (Task 029) | 2 ścieżki o długości wideo, 0 luk; synchronizacja ścieżek −7,5 ms, A/V +9,0 ms (maks. 10,5 ms); przesłuch ≥ 72 dB poniżej sygnału | Tylko własne generatory (process loopback INCLUDE); 280 s, nie 300 s; rozdzielczość A/V = 1 klatka; fizyczny dryf zegara urządzenia nieobserwowalny (L-230); poziom w pliku ≈ 13 dB niższy (silnik Windows, L-232) |
| Korekcja dryfu zegara dźwięku (Task 030; źródło symulowane +250 ppm + rzeczywisty generator + obraz 1080p60, 280 s) | 3357 z 3360 ramek skorygowanych płynnie, 0 skoków, znaczniki 0,14 ms od zegara (rozrzut 0,5 ms), koszt 0,25 % rdzenia na ścieżkę | Zegar **symulowany**; process loopback nie udostępnia zegara urządzenia; brak pomiaru mikrofonu |
| Wygładzanie zdarzeń umieszczenia dźwięku (Task 031; źródło symulowane ±2500 ppm, 36 zdarzeń / 30 s, plik AAC 128k) | nakładania: 43 → 85–90 dB poniżej sygnału; luki: 38–40 → 50–52 dB (przed kodekiem 86–88 dB); koszt +0,004 % rdzenia, 0 opóźnienia | Źródło symulowane, jedna maszyna; artefakt kodeka przy lukach (L-242); bez rzeczywistych aplikacji |
| Lista 50 000 syntetycznych wpisów | p99 interwału klatki 7,8 ms przy 144 Hz, 28 narysowanych kart | Dane sztuczne w pamięci, nie prawdziwa biblioteka; podgląd wideo skalowany do 960×540 |

Biblioteka (Phase 02-A, checkpoint rozwojowy): 1000 rzeczywistych plików testowych — pierwsza strona 757 ms, przewijanie z medianą odstępu klatek 6,9 ms (monitor 144 Hz); 50 000 rekordów w SQLite — zapytania P95 ≈ 80 ms; **ale** dekodowanie miniatur w procesie okna kosztowało ≈ +580 MiB i dwa scenariusze pamięci (LIB-12, LIB-14) mają wynik FAIL, który pozostaje w rejestrze.

Biblioteka (Phase 02-B, checkpoint rozwojowy; osobno **generator miniatur** i **całe okno**): generator miniatur — szczyt pamięci prywatnej drzewa procesów 595–604 MiB dla 562 miniatur (1 worker, zwalnianie dekodera po 3 s bezczynności; wcześniej 855 MiB dla 400 miniatur przy 2 workerach) i powrót do ≈ 10 MiB po 10 s; przyczyna: stały koszt dekodera na workera (≈ +228 MiB dla 1080p), nie wyciek (110 cykli otwarcia klipu: +11,7 MiB). **Całe okno:** maksimum 958,6 MiB (zimny cache) i 903,0 MiB (ciepły) wobec progu < 800 MiB — **LIB-14R: FAIL**; sam renderer (egui + wgpu) zajmuje ≈ 452 MiB zaraz po starcie. Dane użytkownika (ulubione, gra) przeżywają usunięcie folderu (testy automatyczne), a cache miniatur ma limit 256 MiB. Czas do ustalenia widocznych miniatur (syntetyczna biblioteka): 0,575 s zimny, 0,022 s ciepły. Nie oceniano wzrokowo interfejsu, nie sprawdzono ręcznie okna wyboru folderu, nie mierzono wykorzystania GPU. Szczegóły: [raport Phase 02-B](docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md).

Odczyt metadanych 5 klipów z własnej biblioteki SteelSeries GG Moments (zanonimizowany, tylko nagłówki kontenera, **bez** dekodowania i odtwarzania): MP4, `moov` na końcu pliku, jedna ścieżka H.264 1920×1080, trzy nazwane ścieżki AAC stereo 48 kHz, brak daty nagrania w kontenerze, dodatkowe klucze `STEELSERIES_META*` o nieznanym znaczeniu. **To nie jest potwierdzenie, że takie klipy odtwarzają się w MomentForge** — odtwarzanie nie było sprawdzane (zob. [RESEARCH](docs/RESEARCH.md)). W kolejnym kroku (Task 011) te same pięć klipów zostało otwartych w odtwarzaczu (dekodowanie obrazu i ścieżek audio do pamięci, bez słyszalnego dźwięku, nic nie zapisano): wszystkie się otwierają, odtwarzają i zamykają bez błędów, a wyciszenie ścieżek działa; **seek na 75 % długości nie spełnia zarejestrowanego kryterium dokładności (FAIL), a na części ścieżek (najczęściej drugiej) nie wykazano dźwięku w badanym oknie 1,5 s — przyczyny (cisza zapisana w nagraniu czy błąd) nie ustalono**.

Odtwarzacz wielościeżkowy (Phase 03-A, materiał syntetyczny, zamrożony build, manifest plików; jedno urządzenie): 1080p60 — 99,5 % oczekiwanej liczby klatek, 0 klatek spóźnionych; seek dokładny co do klatki (identyfikator klatki = cel), pierwsza klatka ≤ 143 ms; miksowanie 1–8 ścieżek z kodem pozycji w 100 % badanych okien i 0 niedomiarów; po 10 cyklach otwórz/zamknij brak wzrostu uchwytów i pamięci. Synchronizacja zmierzona na etapie prezentera względem modelu zegara urządzenia: p95 2,4 ms (symulowane urządzenie) i 8,1 ms (rzeczywisty punkt końcowy audio, cyfrowa cisza) — **to nie jest pomiar fizycznego opóźnienia głośnik/monitor**. Szczegóły i historyczne FAIL: [raport Phase 03-A](docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md).

Nie deklarujemy, że MomentForge jest szybszy lub lżejszy od jakiegokolwiek innego programu. Takie twierdzenie wymaga osobnego benchmarku porównawczego.

## Wymagania środowiskowe (dla deweloperów)

- Windows 11 (rozwój i pomiary na Windows 11), karta graficzna z obsługą Direct3D 11.
- Rust w dokładnie przypiętej wersji (`rust-toolchain.toml`), narzędzia budowania MSVC.
- PowerShell 7 (`pwsh`) do skryptów.
- Opcjonalnie lokalnie: `cargo-audit`, `cargo-deny` (bramka pełna) oraz FFmpeg wyłącznie do generowania plików testowych. **Żadne biblioteki FFmpeg nie są dołączone do repozytorium.**

## Uruchomienie bramek jakości

Kompletna i zweryfikowana jest uruchamialna lokalnie kontrola jakości. Prototypy mają własne, bardziej złożone procedury pomiarowe (wymagają sprzętu, materiałów testowych i czasu), dlatego nie podajemy tu uproszczonej instrukcji ich uruchamiania; opisują je raporty w [docs/phases/](docs/phases/).

```powershell
. .\scripts\env.ps1                                  # tylko bieżąca sesja: dodaje Rust do PATH
pwsh -File scripts/quality.ps1                       # szybka bramka kodu i dokumentacji (tryb quick)
pwsh -File scripts/quality.ps1 -Mode full -Strict    # pełna bramka (build/testy release, audyt zależności i licencji)
pwsh -File scripts/check-docs.ps1 -Mode All          # kontrola dokumentacji
pwsh -File scripts/check-no-workflows.ps1            # kontrola braku zdalnego CI w drzewie
```

Wszystkie kompilacje, testy i pomiary wykonywane są **lokalnie**; projekt nie używa GitHub Actions ani innego zdalnego CI/CD. Szczegóły: [QUALITY_GATES](docs/QUALITY_GATES.md).

## Dokumentacja

| Chcę… | Dokument |
|---|---|
| zrozumieć cel i zasady | [PROJECT_VISION](docs/PROJECT_VISION.md) |
| zobaczyć wymagania | [REQUIREMENTS](docs/REQUIREMENTS.md), [FEATURE_BACKLOG](docs/FEATURE_BACKLOG.md) |
| poznać architekturę (koncepcja) | [ARCHITECTURE](docs/ARCHITECTURE.md) |
| zobaczyć plan i stan | [ROADMAP](docs/ROADMAP.md), [PROJECT_STATE](docs/PROJECT_STATE.md) |
| ryzyka i ograniczenia | [KNOWN_ISSUES](docs/KNOWN_ISSUES.md) |
| wyniki pomiarów i metodologia | [PERFORMANCE](docs/PERFORMANCE.md), [TESTING](docs/TESTING.md) |
| decyzje | [DECISIONS](docs/DECISIONS.md), [ADR](docs/adr/README.md) |
| zasady pracy | [CLAUDE.md](CLAUDE.md), [AGENTS.md](AGENTS.md) |

Logo: `assets/branding/Logo MomentForge.png` (przezroczyste tło, biały napis „Moment”, poprawnie wyświetla się na ciemnym tle, zob. [BRANDING](docs/BRANDING.md)).

## Licencja

**Licencja projektu nie została jeszcze wybrana** (decyzja właściciela, [D-011](docs/DECISIONS.md)). Kod jest widoczny publicznie, ale **publiczne repozytorium nie jest tym samym co projekt open source**: bez licencji obowiązują wszystkie prawa zastrzeżone i nie udzielono prawa do używania, kopiowania ani modyfikowania kodu. MomentForge **nie jest** obecnie projektem open source. Zależności zewnętrzne zachowują własne licencje (wykaz: [DEPENDENCIES](docs/DEPENDENCIES.md)).
