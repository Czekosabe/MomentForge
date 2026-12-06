# ADR 0039 — Wykrywanie gier, wybór źródła nagrywania, profile i widoki biblioteki — wyłącznie plan (D-084)

Status: **PROPONOWANY — nie zaimplementowany** (Task 015 tylko dokumentuje wymagania właściciela; kod w Phase 06+ po osobnym zadaniu). Data: 2026-12-05. Wymagania: REQUIREMENTS §U (GDI, SRC, PRF, SWT, STS, TRY, LIB-24..27, PERF-06).

## Zasady (wiążące dla przyszłej implementacji)

1. **Wykrywanie gier** przez niezależne adaptery launcherów (lokalne manifesty / rejestr / publicznie dostępne metadane) + weryfikacja rzeczywistej lokalizacji plików + ręczne dodawanie; **bez logowania do kont, bez uprawnień administratora, bez usługi systemowej**; lokalna baza wykrytych gier i profili aktualizowana przyrostowo. Kompatybilność z danym launcherem wolno deklarować dopiero po zweryfikowaniu jego formatu danych na rzeczywistej instalacji.
2. **Brak stałych, kosztownych skanów dysku**; indeks całego komputera nie jest obowiązkowy ani trzymany w RAM bez udowodnionej potrzeby. Szybkie indeksowanie NTFS (USN) i zewnętrzne wyszukiwarki plików: wyłącznie jako **opcjonalna** ścieżka po badaniu kosztu i uprawnień (research przed kodem, REQUIREMENTS GDI-07, RESEARCH.md).
3. **Tożsamość aplikacji ≠ PID ani nazwa EXE**: ścieżka, tożsamość procesu (PID + czas utworzenia), okno, drzewo procesów, metadane launchera, reguły użytkownika. Minecraft (Java/Bedrock, różne launchery, wspólne `javaw.exe`): reguły osobne, **nie** klasyfikujemy każdej aplikacji Java jako Minecrafta.
4. **Źródła:** wykrycie automatyczne · ręczny wybór okna · ręczny wybór procesu · dodanie nieuruchomionej aplikacji (EXE/folder) · monitor. Proces bez przechwytywalnego okna nie jest automatycznie źródłem obrazu.
5. **Profile:** automatycznie · tylko po ręcznym wyborze · ignoruj · zablokuj · tylko obraz · tylko audio; **blacklista bezwzględna wygrywa** z automatem i ręcznym wyborem, dopóki użytkownik jawnie nie zmieni reguły. Przechwytywanie całego monitora: ograniczenia prywatności opisane; **nie obiecujemy** usuwania okien innych aplikacji z nagrania.
6. **Przełączanie źródeł:** przypięte ręcznie źródło ma pierwszeństwo; Alt+Tab nie zmienia nagrywania na pulpit; histereza; **brak cichego fallbacku do pulpitu**; niejednoznaczność = nie zaczynaj; domyślnie jedna aktywna sesja obrazu; bufor Instant Replay zachowuje tożsamość źródła i generacji.
7. **Status:** UI/zasobnik pokazuje faktyczny stan (źródło, detekcja, dostarczanie klatek, bufor, rzeczywista długość, problemy, wynik zapisu); wykrycie gry ≠ poprawne przechwytywanie.
8. **Autostart i zasobnik:** ustawienia niezależne; autostart **nie jest zgodą** na przechwytywanie; wyłączony moduł nie uruchamia workera/kodera/audio; tryb zasobnika bez wgpu/dekoderów/miniatur.
9. **Widoki biblioteki:** wszystkie foldery / jeden / dowolna kombinacja; drzewo, siatka/lista, zapisane widoki, kolekcje wirtualne; **bez ponownego skanowania i bez duplikatów** (widok jest zapytaniem do istniejącej bazy; usunięcie widoku nie usuwa plików).
10. **Plan pomiarów kosztu** (PERF-06): bezczynność, monitorowanie zdarzeń okien/procesów, odświeżanie manifestów, czas do rozpoczęcia przechwytywania, wpływ na FPS i 1% low, wstrzymywanie skanów w grze, przełączanie widoków 1000–50 000 nagrań, stabilność długotrwała — **bez zakładania zerowego kosztu**.

## Źródła do zbadania przed implementacją (nie przeczytane w Task 015)

Playnite, Everyfind, goz, Anything, dokumentacja Steam FAQ, `SetWinEventHook`, Windows Graphics Capture, dokumentacja dziennika USN (zob. RESEARCH.md).
