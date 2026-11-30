# UNSAFE_INVENTORY — inwentarz `unsafe` i FFI

Źródło prawdy dla wszystkich miejsc użycia `unsafe` i FFI. Polityka: [ARCHITECTURE.md §9](ARCHITECTURE.md#9-bezpieczeństwo-i-unsafe), [AGENTS.md §5](../AGENTS.md). Rejestr zależności: [DEPENDENCIES.md](DEPENDENCIES.md).

## Zasady

Każde użycie `unsafe` lub FFI wymaga: uzasadnienia (dlaczego nie da się bezpiecznie), opisu wymagań bezpieczeństwa (niezmienniki), jawnej odpowiedzialności za zasoby (kto zwalnia), **bezpiecznej granicy API** (unsafe nie wycieka poza moduł), mechanizmu zwalniania (RAII/`Drop`), testów w możliwym zakresie. W kodzie: komentarz `// SAFETY:` przy każdym bloku `unsafe` (do 3 linii powyżej bloku), a plik z `unsafe` musi być wymieniony poniżej. Crate'y bez `unsafe` mają `#![forbid(unsafe_code)]`. Kontrola automatyczna: `scripts/quality.ps1` (gdy istnieje kod).

## Lista pytań przeglądowych dla każdego wpisu

1. Czy istnieje bezpieczna alternatywa w `std` lub w zweryfikowanej zależności? Jeśli tak — użyć jej.
2. Jakie dokładnie niezmienniki musi spełnić wywołujący (wskaźniki ważne i wyrównane, rozmiary buforów, czas życia, wątek wywołania, wartość zwracana jako kod błędu)?
3. Kto jest właścicielem zasobu (uchwyt, bufor, obiekt COM, wskaźnik) i kiedy jest zwalniany? Czy `Drop` zwalnia go także przy błędzie i panice?
4. Czy wartości z zewnątrz (dane z API systemu, rozmiary zwracane przez wywołania) są walidowane, zanim zostaną użyte do indeksowania lub budowy slice'ów?
5. Czy `unsafe` jest ograniczony do najmniejszego możliwego bloku i schowany za bezpiecznym API?
6. Jak błąd wywołania jest propagowany (typ błędu z kontekstem, nie `unwrap`)?
7. Które testy ćwiczą ścieżkę (w tym ścieżkę błędu), a których nie da się zautomatyzować i dlaczego?

## Stan na koniec Phase 00

Brak kodu, brak `unsafe`, brak FFI.

## Rejestr

| Plik | Zakres | Uzasadnienie | Niezmienniki / odpowiedzialność za zasoby | Granica API | Testy |
|---|---|---|---|---|---|
| — | — | — | — | — | — |
