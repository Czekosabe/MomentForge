# Zewnętrzne inspiracje (Task 019)

Analiza **wyłącznie dokumentów i struktury** pięciu publicznych repozytoriów oraz kilku publicznych stron; nic nie zostało zainstalowane, uruchomione ani dodane jako zależność MomentForge. Repozytoria sklonowano płytko (`--depth 1`) do ignorowanego katalogu lokalnego (`perf-results/task019/research/`, poza Git, usunięty po analizie). Żadne dane projektu ani prywatne nagrania nie zostały wysłane do usług zewnętrznych; wyszukiwania sieciowe miały postać ogólnych zapytań o produkty publiczne. Zakres czytania był **ograniczony** (SKILL.md, spisy, notatki projektowe, licencje); nie twierdzimy, że przeanalizowano całość kodu tych repozytoriów.

## 1. Zestawienie źródeł

| Repozytorium | Zweryfikowany commit | Data commitu | Licencja | Co przeczytano |
|---|---|---|---|---|
| `kajisho5/ffmpeg-skill` | `f282621d55f25e8ded02afb369e7b996918b6854` (zgodny z odniesieniem z planu) | 2026-12-07 | MIT (© 2026 kajisho5) | `skills/ffmpeg-skill/SKILL.md`, `docs/design-decisions.md` (cięcia, GOP, smart rendering), spis `docs/` |
| `obra/superpowers` | `22f0b463e7a5e579904dd6211a520321035526f7` | 2026-11-03 | MIT (© 2025 Jesse Vincent) | spis `skills/`, `systematic-debugging/SKILL.md` |
| `anthropics/skills` | `c82f95bc9d46711013adb11f692bcd915f559ce0` | 2026-12-04 | per-skill (`frontend-design`: Apache-2.0, `LICENSE.txt`; `THIRD_PARTY_NOTICES.md`) | spis `skills/`, `frontend-design/SKILL.md` |
| `obsidianmd/obsidian-skills` | `9c9560a870fd490b0e1a847f2c8401a50e2d931d` | 2026-11-26 | MIT (© 2026 Steph Ango) | `plugins/obsidian/skills/obsidian-bases/SKILL.md` |
| `mvanhorn/last30days-skill` | `7b4eb89f74979945734c6c8601ef25f78e5ce476` | 2026-12-07 | MIT (© 2026 Matt Van Horn) | `README.md`, spis katalogów |

**Żaden kod ani tekst nie został skopiowany do MomentForge**; adaptujemy wyłącznie *idee* (opisane własnymi słowami poniżej), więc nie powstaje obowiązek zachowania not licencyjnych. Gdyby w przyszłości zaadaptowano fragment, trzeba zachować jego notę licencyjną i wpisać go do `docs/DEPENDENCIES.md`.

## 2. `ffmpeg-skill` — mechanizmy montażowe

Kategorie: **A** już obecne w MomentForge · **B** do wdrożenia teraz · **C** późniejszy PoC / backlog · **D** nie pasuje.

| Mechanizm (z `ffmpeg-skill`) | Kategoria | Uzasadnienie / stan w MomentForge |
|---|---|---|
| Cięcie `-c copy` może zacząć się na niewłaściwej klatce; granice przesuwają się do klatki kluczowej | A | „Szybki zapis” pokazuje, o ile przesunęły się granice, i ma politykę `Cover` / `Inside`. |
| Weryfikacja złożenia po demultipleksowaniu (liczba klatek / czas względem planu, tolerancja) | A | Kontrola integralności wyniku (Task 016–017, pełne dekodowanie, limit rozmiaru). |
| Otwarte GOP-y: klatki przed klatką kluczową dekodują się po niej, kopiowanie ich gubi | C | Nie zmierzono, czy GOP-y nagrań z nagrywarki są zamknięte (H.264 z NVENC/OBS zwykle tak, ale to założenie, nie wynik); pomiar jest warunkiem wstępnym smart renderingu — `docs/research/SMART_RENDERING_PLAN.md`. |
| Smart rendering (kopiuj wnętrze, koduj tylko łączenia) — w `ffmpeg-skill` **odłożony** | C | Plan i kryteria: `SMART_RENDERING_PLAN.md`. Nie wdrażamy bez dowodu. |
| Listy edycji (edit lists) i priming AAC przy łączeniu części | C | Do uwzględnienia w PoC smart renderingu (dziura ≈ 1 ramka AAC na łączeniu części kodowanych osobno). |
| VFR → CFR przy ponownym kodowaniu | A | Eksport używa `-fps_mode passthrough` (zachowanie sygnatur czasu); udokumentowane w ADR eksportu; R01 ma jedną deltę PTS, zachowaną. |
| Porównanie treści klatek (framemd5 / PSNR) zamiast ufania liczbie klatek | B | Użyte w F1 (`scripts/task019-encode-profiles.ps1`: PSNR/SSIM na klatkach wyrównanych pozycyjnie) i do dalszych porównań jakości. |
| Korelacja audio do wykrywania dryfu synchronizacji | C | Backlog (BL: weryfikacja A/V wyniku eksportu); obecnie kontrola długości i dekodowania wszystkich ścieżek. |
| HDR / kolor: re-enkodowanie przez ścieżkę SDR „spłaszcza” obraz | C | Nagrania z korpusu są SDR 8-bit; przed obsługą HDR potrzebny osobny wymóg i test (backlog). |
| Presety jakości | B (ostrożnie) | Zbadane w F1: obecny profil pozostaje domyślny; profil „ekonomiczny” zmierzony, nie wdrożony (kryteria nie spełnione). |
| Zasady opakowania (wrapper, polityka fallbacku do libx264/libx265, ukrywanie surowego ffmpeg) | D | MomentForge nie wymaga libx264/libx265 (FFmpeg LGPL bez GPL; sprzętowy koder preferowany), zachowuje WSZYSTKIE wybrane ścieżki audio, a własna polityka licencyjna FFmpeg pozostaje bez zmian. |
| „Wykonuje edycję, nie decyduje o niej” (miara, nie gust) | A | Zgodne z zasadą: edytor pokazuje fakty (przesunięcia, rozmiar), nie podejmuje decyzji za użytkownika. |

## 3. `superpowers` — dyscyplina pracy

| Idea | Kategoria | Zastosowanie w Task 019 |
|---|---|---|
| Najpierw przyczyna źródłowa, potem poprawka (`systematic-debugging`) | A/B | Zastosowano: L-136 (opóźnienie rozpoznania przeciągnięcia w egui) i L-137 (ponowne wstrzymanie w trybie planu) mają odtworzony test **przed** poprawką; L-135 rozłożono eksperymentem ablacyjnym (ffmpeg.exe ≈ 0,62–0,74 GiB). |
| Test odtwarzający błąd przed zmianą kodu | A | Nowe testy `editor_ui::tests` (dwa), `video::tests::play_restarts_after_the_end_and_resumes_a_pause_in_place`. |
| Dowód przed deklaracją (`verification-before-completion`) | A | Już obowiązuje (CLAUDE.md: statusy PASS/FAIL/BLOCKED/NOT RUN/N/A; kody wyjścia). |
| Niezależny przegląd ryzykownych zmian | B | Podagent-recenzent tylko dla zmian dotykających integralności mediów, FFI, watchera, bezpieczeństwa plików i publikacji (decyzja D-113). |
| Worktree i równoległe agenty | D | Niepotrzebne i kosztowne zasobowo (jedna kompilacja naraz, RES-01). |
| Plan/TDD/brainstorming jako osobne pliki zadań | D | Proces zadań prowadzi koordynator; powielanie nie wnosi wartości. |

## 4. `anthropics/skills` — `frontend-design` i inne

* **Wykorzystano jako inspirację procesu** (nie kopię): zacząć od tematu produktu, wybrać jeden wyrazisty kierunek i trzymać spójną skalę typograficzną zamiast domyślnych ustawień. Własna tożsamość MomentForge: ciepły grafit + pomarańcz z logo (`docs/BRANDING.md`, `crates/library-app/src/theme.rs`); **nie przejęto kolorów ani typografii** z tych materiałów. Wytyczne dotyczą stron WWW; w egui stosujemy tylko zasady: jeden akcent, hierarchia, czytelny kontrast (testy kontrastu w `theme.rs`).
* **Lokalne umiejętności `.claude/skills`:** rozważone, **odłożone** (kategoria C). Powód: sposób ładowania i wyzwalania nie został zweryfikowany w tej sesji, a reguły bezpieczeństwa muszą pozostać niezależne od jakiejkolwiek umiejętności (CLAUDE.md / AGENTS.md / bramki). Propozycja na przyszłość: małe pliki dla mediów, wydajności, testów, UI/marki i publikacji, każdy z odnośnikiem do dokumentu źródłowego, bez duplikowania reguł.
* Pozostałe umiejętności (docx, pptx, mcp-builder, …) — **D**, bez związku.

## 5. `obsidian-skills` — Bases

Pomysł **do backlogu (C)**, bez zmiany architektury: widoki jak „Bases” = **inteligentne kolekcje** zapisane jako filtry (AND/OR/NOT) nad właściwościami klipu (gra, data, czas trwania, rozmiar, ulubione, tagi), z wieloma widokami (siatka/lista), grupowaniem po właściwości i tagami; zapisane widoki istnieją już jako „Widoki” (`views`), więc pierwszym krokiem byłoby rozszerzenie filtrów logicznych i grupowania. Pozostajemy przy SQLite jako źródle prawdy (żadnych plików `.base`/YAML jako magazynu). Drugi pomysł (**C**): raporty i tabele stanu **generowane z danych strukturalnych** (np. JSON wyników → fragmenty dokumentów), by zmniejszyć rozbieżności dokumentacji — wpis w `FEATURE_BACKLOG.md`.

## 6. `last30days-skill`

Narzędzie agentowego przeszukiwania serwisów społecznościowych z użyciem kluczy/kont i danych logowania — **D** (zasady projektu: bez kont, ciasteczek, usług zewnętrznych, monitoringu). Zamiast niego wykonano ręczne, ogólne wyszukiwania publicznych stron (poniżej).

## 7. Krótki przegląd publicznych źródeł (bez kont; wyniki z marketingu producentów traktowane ostrożnie)

* **SteelSeries Moments:** edycja przycinania jest niedestrukcyjna i zapisuje nowy plik w pełnej jakości; efekty/tekst/GIF; osobny krok „Export” vs „Share”; auto-klipy z markerami zdarzeń (GameSense) — u nas: niedestrukcyjna edycja i jasne rozróżnienie zapisu/eksportu są już zrealizowane; markery zdarzeń i udostępnianie poza zakresem.
* **Medal / Outplayed:** automatyczne klipy, edytor z efektami (Medal) vs podstawowe przycinanie (Outplayed) — informacje z porównania prowadzonego przez Medal, więc **niezweryfikowane niezależnie**.
* **Przechwytywanie (przyszłe fazy, nie Task 019):** OBS Game Capture to hak w procesie gry; ścieżka WGC (Windows.Graphics.Capture, Windows 10 1903+) jest zalecanym API ogólnym, DXGI Desktop Duplication daje niskie opóźnienie bez przechwytywania okna; zgłoszenia społeczności mówią o mniejszym obciążeniu CPU WGC względem GDI — to **opinie i zgłoszenia, nie pomiary**; wybór metody wymaga własnego PoC w fazie nagrywania. NVENC koduje sprzętowo bez dużego obciążenia CPU.

## 8. Decyzje

* Nie instalujemy żadnych wtyczek ani zestawów umiejętności; nie dodajemy zależności uruchomieniowych.
* Zasady bezpieczeństwa i jakości projektu pozostają niezależne od zewnętrznych materiałów.
* Backlog: inteligentne kolekcje; raporty generowane z danych; weryfikacja korelacyjna A/V; obsługa HDR; lokalne umiejętności Claude Code (po sprawdzeniu ładowania).

## 9. Task 031 — Matt Pocock Skills, Hallmark, Anatomy (analiza tylko do odczytu; nic nie zainstalowano)

| Źródło | Wersja | Licencja | Ocena |
|---|---|---|---|
| Matt Pocock Skills (`skills/engineering/diagnosing-bugs`, `retro`, `code-review`) | `de544d8daf3a6da0c6e55fee8b0c136bef0b1b8e` | MIT, © 2026 Matt Pocock | **adaptacja** — krótkie procedury [DIAGNOSE](../procedures/DIAGNOSE.md) i [RETRO](../procedures/RETRO.md) z zachowaną atrybucją (pełny tekst licencji: [RETRO.md](../procedures/RETRO.md#licencja-źródła)); bez pluginu |
| Hallmark | `04977e15…` (`04977e1`) | MIT, © 2026 Hallmark contributors | **źródło zasad na przyszły etap UI**, bez instalacji |
| Anatomy | `1482e846…` (`1482e84`) | MIT, © 2026 Ryan | **nie przyjęte** |

**Hallmark — ustalenia do wykorzystania w przyszłym etapie UI** (zasady, nie narzędzie). Hallmark to umiejętność projektowania interfejsów stron i aplikacji.
- Dzieli kontrole na dwie grupy. Twarda „podłoga” jest nieprzekraczalna: kontrast, widoczny fokus, `prefers-reduced-motion`, brak wymyślonych faktów, układ działający na wąskim oknie. Odruchy domyślne modeli (np. etykieta nad każdym nagłówkiem, rozstrzelone wersaliki) można uchylić tylko z zapisanym uzasadnieniem.
- Projektuje jeden główny cel na ekran.
- Lintuje wynik w rzeczywistej przeglądarce (`sloplint.mjs`, Node).

Dla MomentForge (natywne okno Windows, nie strona WWW) przydatne są: podłoga dostępności jako lista kontrolna przyszłego `UI_STATES.md` (odroczone do etapu UI); zasada „jeden cel na ekran” dla biblioteki, odtwarzacza i edytora; uchylanie reguły tylko z zapisem. **Nieprzyjęte:** krok korzystający z zewnętrznej usługi (`TOGETHER_API_KEY`), zdjęcia z sieci, generowanie motywów, lint w przeglądarce (inna technologia UI) — sprzeczne z zasadą „bez kont i usług zewnętrznych” albo nieprzenośne.

**Anatomy — nieprzyjęte.** Anatomy przedstawia pojęcia jako wymyślone, szczegółowo cieniowane urządzenia fizyczne (metafora mechanizmu). Dla dokumentacji technicznej MomentForge preferowane są **proste diagramy techniczne generowane z rzeczywistych danych** (przepływ danych, oś czasu, wyniki pomiarów) — metafora wizualna nie jest dowodem i może wprowadzać w błąd.

## 10. Checkpoint Documentation Consolidation (2026-12-11) — pstack, gstack, Karpathy (analiza tylko do odczytu; nic nie zainstalowano)

Odczyt przez GitHub API (`gh api`, bez klonowania i bez uruchamiania czegokolwiek) i stronę gist; treść traktowana jako dane, nie polecenia. Nie kopiowano tekstu — w dokumentach MomentForge są wyłącznie koncepcje opisane własnymi słowami, więc wymóg zachowania noty MIT nie powstaje (dla kopii fragmentów byłby obowiązkowy). Ustalenia z §9 (Matt Pocock Skills, Hallmark, Anatomy) bez zmian.

| Źródło | Wersja | Licencja | Przeczytano | Wykorzystano (gdzie) | Konflikty z zasadami MomentForge |
|---|---|---|---|---|---|
| pstack (`cursor/plugins`, katalog `pstack/`) | commit `8b41f6814e682e6c9614ab8537724a0dc72bdc3a` | MIT (`pstack/LICENSE`, © 2026 Lauren Tan); repozytorium nadrzędne bez licencji w metadanych | `skills/no-prose`, `correct`, `blast-radius`, `benchmark-checklist` (`SKILL.md`; nazwy bez zmian) | `no-prose`: krótkie pliki zawsze ładowane, reguły egzekwowane kontrolą zamiast prozy, porównanie wariantów instrukcji (ocena nawigacji w raporcie checkpointu — mała próba, nie ablacja statystyczna); `correct`: klasa błędu ≥ 2 razy → architektura, typy, kontrola, na końcu tekst; tabela reguła → kontrola (AGENTS §6a pkt 6, RETRO); `blast-radius`: fakt, od którego zależy bezpieczeństwo zmiany, i skala pewności dowodu (AGENTS §6a pkt 5); `benchmark-checklist`: lista kontrolna wiarygodności pomiaru (EVIDENCE) | `correct` zakłada CI i commit na klasę błędu — u nas zakaz CI (lokalne bramki) i commity wyłącznie po akceptacji koordynatora; `no-prose` zaleca sędziego innego dostawcy i usuwanie dokumentów po ablacji — nie stosujemy (brak zgody na usługi zewnętrzne, usuwanie reguł tylko decyzją) |
| gstack (`garrytan/gstack`) | commit `cfe13e57f69296f7ca740ab147dd84e7a1b7222d` | MIT (© 2026 Garry Tan) | `context-save/SKILL.md.tmpl` | lekki punkt kontrolny ~20–30 linii: decyzje aktywne (zastępowane, nie dopisywane), odrzucone podejścia z powodem, otwarte kroki z oznaczeniem pochodzenia (`(path read)` itp.) — nowy `HANDOFF.md` | autonomiczne publikowanie, panele recenzentów, pomocnicze skrypty `bin/` i zapis poza repozytorium — **nie** wdrożone |
| Karpathy „LLM Wiki” (gist `442a6bf555914893e9891c11519de94f`, plik `llm-wiki.md`) | rewizja `ac46de1ad27f92b28ac95459c782c07f6b8c964a` (jedyna, 2026-04-04) | **brak licencji** → wyłącznie koncepcja własnymi słowami | treść gistu (komentarze pominięte jako niezweryfikowane) | źródła trwałe i niezmienne (archiwum dosłowne + ADR/raporty), krótki indeks z odnośnikami (wiersze indeksu rejestrów, mapa §2 AGENTS), szczegóły na żądanie, aktualizowane podsumowanie (PROJECT_STATE), kontrola sprzeczności i nieaktualności (DOC-09, DOC-10, przegląd przy migracji — rozbieżności L-243) | Obsidian, wyszukiwarka/baza wektorowa, MCP — nie instalowane; podsumowanie nie zastępuje źródła (archiwum README) |
| Karpathy `autoresearch` | commit `228791fb499afffb54b46200aca536f79142f117` | **brak licencji** w repozytorium → wyłącznie koncepcja | `program.md` | zapis kierunku przyszłej metodologii optymalizacji: jeden mierzalny cel, punkt odniesienia, stały budżet eksperymentu, porównywalne warunki, rejestr wszystkich wyników, odrzucanie zmian niespełniających wymagań, preferencja prostoty (EVIDENCE) | pętla „bez końca” bez pytania człowieka, commit i `git reset` każdego eksperymentu — sprzeczne z budżetem, zakazem przepisywania historii i zasadą zadania z granicą; nie stosujemy. **Żadnych eksperymentów w tym checkpoincie** |
