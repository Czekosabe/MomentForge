# ADR 0017 — Lokalizacja danych aplikacji (`%LOCALAPPDATA%`), układ katalogów i natywne okno wyboru folderu (D-057)

Status: **Accepted jako zasada dla `crates/library-app`** (agent, Task 010; do przeglądu koordynatora). Data: 2026-12-02.

## Kontekst

Phase 02-A trzymała dane w katalogu roboczym (`--library-dir`, domyślnie `./library-data`); lokalizacja produkcyjna była otwartą decyzją. Właściciel zażądał (Task 010, część D): dane w `%LOCALAPPDATA%\MomentForge` przez Known Folders, jawne nadpisanie dla testów i trybu przenośnego, rozdzielenie bazy / ustawień / cache miniatur / plików tymczasowych / logów, oraz natywne okno „Dodaj folder” bez dużych nowych zależności.

## Decyzja

**Układ** (`crates/library-app/src/data_dirs.rs`):

```text
<root>\db\library.db    baza (+ pliki -wal/-shm, migawki .bak-vN-…)
<root>\settings\        ustawienia (zarezerwowane)
<root>\thumbs\          cache miniatur — jednorazowy, można skasować bez utraty danych użytkownika
<root>\tmp\             pliki tymczasowe (jednorazowe)
<root>\logs\            logi diagnostyczne (zarezerwowane)
```

**Wybór `<root>`** (w tej kolejności): `--data-dir DIR` (testy, benchmarki, wszystko jawne) → `--library-dir DIR` (płaski układ Phase 02-A: `library.db` i `thumbs\` bezpośrednio w DIR; zachowany, aby wcześniejsze pomiary dały się odtworzyć) → `--portable` (`MomentForge-data` obok pliku wykonywalnego) → Known Folder `LocalAppData` + `\MomentForge`. Znany folder jest pytany u powłoki (`SHGetKnownFolderPath(FOLDERID_LocalAppData)`), nie przez zmienną `%LOCALAPPDATA%`. Testy automatyczne zawsze podają jawny katalog (w `perf-results/…` lub w katalogu testowym); żaden test nie tworzy ani nie otwiera rzeczywistej bazy użytkownika. Moduł niczego nie przenosi ani nie usuwa; tworzy brakujące katalogi.

**Natywne okno wyboru folderu** (`crates/library-app/src/winshell.rs`): `IFileOpenDialog` z `FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST`, na własnym krótkotrwałym wątku z własnym apartamentem COM; wynik wraca kanałem (`Folder` / `Cancelled` / `Failed`), UI odpytuje go co klatkę i nie jest blokowane. Anulowanie jest normalnym wynikiem. Ścieżka (Unicode, spacje, długie nazwy) pochodzi z `IShellItem::GetDisplayName(SIGDN_FILESYSPATH)`. Opcja „Z podfolderami” (domyślnie włączona) steruje rekurencją dodawanego folderu. Wybrany folder dodaje i skanuje istniejąca usługa biblioteki (`Cmd::AddFolder`); okno niczego nie kopiuje ani nie zmienia.

**Zależność:** crate `windows 0.62` — ten sam pakiet, który projekt już kompiluje dla `poc/` ([ADR 0006](0006-windows-bindings-p01-a.md)); `library-app` dodaje do niego wyłącznie cechy `Win32_UI_Shell`, `Win32_UI_Shell_Common`, `Win32_UI_WindowsAndMessaging`, `Win32_System_Com`, `Win32_Foundation`. Brak nowych pakietów w `Cargo.lock`. `unsafe` ograniczony do jednego modułu z komentarzami SAFETY i wpisem w [UNSAFE_INVENTORY](../UNSAFE_INVENTORY.md).

**Czyszczenie cache:** `ThumbCache::clear()` usuwa wyłącznie pliki, które cache sam tworzy (`*.mft`, `*.tmp`); przycisk w panelu folderów. Baza, ulubione i gry nie są dotykane.

## Konsekwencje

- Domyślny start bez argumentów tworzy `%LOCALAPPDATA%\MomentForge` — to zmiana względem `./library-data`; skrypty pomiarowe podają `--library-dir`/`--data-dir`, więc ich działanie się nie zmienia.
- Klucz miniatury nadal zawiera `uid` klipu: po usunięciu i ponownym dodaniu folderu klipy dostają nowe `uid`, więc ich miniatury są generowane ponownie (stare wpisy wypiera LRU). Dane użytkownika (ulubione, gra) przeżywają dzięki tożsamości klipu (schemat v2), nie dzięki `uid`.
- Okno wyboru folderu jest zależne od powłoki Windows; w środowisku bez powłoki (np. usługa) zwraca `Failed` z komunikatem.

## Weryfikacja / warunki ponownej oceny

Testy `data_dirs::tests` (jawny katalog ma pierwszeństwo i nie pyta o `LocalAppData`; układ płaski; tryb przenośny; Known Folder istnieje i kończy się na `\Local`) oraz `winshell::tests` (Unicode/spacje/długa nazwa przez powłokę; od Task 037 (L-277) rzeczywisty dialog Microsoft sterowany deterministycznie: patrz „Aktualizacja Task 037” poniżej; wcześniejszy test, który zamykał okna procesu przez powtarzane `WM_CLOSE`, został zastąpiony). **Nie zweryfikowano ręcznie** wyboru folderu przez człowieka w oknie: wynik „Folder” jest sprawdzony przez natywny przycisk „Wybierz folder” własnej ramki testu i na poziomie konwersji ścieżki, nie przez interakcję człowieka. Ponowna ocena: instalator/aktualizacje (dane `settings`), tryb przenośny na dysku wymiennym, ścieżki sieciowe (baza na UNC jest odrzucana — LIB testy storage).

## Aktualizacja Task 037 (L-277, L-278): właściciel dialogu i test na rzeczywistym dialogu

- **Właściciel.** `GetForegroundWindow()` mogło wskazać okno innej aplikacji, czyli dialog stawał się modalny wobec cudzego okna. Teraz właścicielem bywa wyłącznie `OwnerWindow`: żywe okno najwyższego poziomu **własnego procesu** (sprawdzane ponownie tuż przed `Show`); przy innym oknie pierwszoplanowym dialog nie ma właściciela (kontrakt API na to pozwala). `pick_folder(start)` ma ten sam podpis (UI bez zmian); `pick_folder_with_owner` pozwala wskazać właściciela jawnie.
- **Interpretacja wyniku.** Czysta funkcja `interpret_show`: tylko `HRESULT_FROM_WIN32(ERROR_CANCELLED)` jest anulowaniem; każdy inny błąd (`E_FAIL`, `E_ABORT`, nieznany) pozostaje błędem; limit czasu nigdy nie jest anulowaniem.
- **Testy.** Dialog Microsoft jest tworzony jawnie z `comdlg32.dll` (`LoadLibraryExW` tylko z System32 + `DllGetClassObject`), więc test nie zależy od rejestracji klas `FileOpenDialog`/`FileSaveDialog` w profilu użytkownika (na maszynie deweloperskiej klasy te przekierowuje zewnętrzny menedżer plików do własnego procesu; to jest poparta, nieudowodniona przyczyna L-277). Gotowość = `IFileDialogEvents::OnFolderChange`; zamknięcie = udokumentowane `IFileDialog::Close(hr)` z wywołania zwrotnego albo komunikat `WM_COMMAND` (`BN_CLICKED`) przycisku Anuluj/Wybierz folder **zweryfikowanej własnej ramki** (klasa `#32770`, ten proces, właściciel = własne okno testu); nie jest wstrzykiwane żadne wejście klawiatury/myszy i nie jest zamykane żadne okno innego procesu. Czekanie jest zawsze ograniczone (10 s), a przekroczenie czasu jest porażką.
- **Zależności.** Cecha `Win32_System_LibraryLoader` oraz `[dev-dependencies] windows-core =0.62.2` w `crates/library-app` — wyłącznie testy; ten sam pakiet i wersja co w drzewie (`docs/DEPENDENCIES.md`, `docs/UNSAFE_INVENTORY.md`).
- **Nieprzetestowane celowo:** pojedyncze wywołanie `CoCreateInstance(FileOpenDialog)` w `system_dialog()` (w testach zastępuje je jawna fabryka); zachowanie dialogu zewnętrznego menedżera plików (nigdy nie uruchamiane w testach, by nie otwierać obcych okien).
