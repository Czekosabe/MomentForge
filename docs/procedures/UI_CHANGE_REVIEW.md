# Przegląd zmiany wyglądu: zachowanie wszystkich funkcji (stała instrukcja, D-315)

Obowiązuje każdą zmianę układu, nawigacji, stylu lub grupowania w interfejsie. Powód: Task 052–055 zmienił wygląd i nikt nie sprawdził, czy każda funkcja nadal ma drogę z normalnego startu.

## Zasada

Zmiana wyglądu zachowuje funkcje, ich warianty, parametry, skróty, dane i zabezpieczenia. Przenoszenie i grupowanie jest dozwolone; usunięcie, ograniczenie wariantu, odcięcie drogi lub atrapa wymaga osobnej, jawnej decyzji właściciela. Makieta bez elementu, milczenie albo trudność w dopasowaniu stylu nie są decyzją.

## Kroki (wszystkie przed publikacją)

1. **Wersja odniesienia:** niezależna kopia Git poprzedniego kodu (nie bieżące drzewo). Porównaj stare drogi z nowymi, także **ukryte** (menu kontekstowe, najechanie, dwuklik, skrót, przeciągnięcie, stany warunkowe).
2. **Rejestr:** zaktualizuj [register.psv](../feature-access/register.psv): każdy dodany, przeniesiony lub usunięty punkt widać w różnicy. Nie generuj wzorca z bieżącego UI i nie akceptuj go.
3. **Brak drogi = usterka:** najpierw zapisz lukę (kolumna „Stan po…”), potem przywróć drogę do dotychczasowego kontrolera i potwierdź. Gdzie menu prawego przycisku ukrywało akcję, dodaj widoczne „Więcej”.
4. **Test drzewa widoków** (`cargo test -p library-app`, część Q-07/quick): wejście z normalnego stanu początkowego przez prawdziwe przyciski, menu i skróty (nie przez ustawienie prywatnego pola ekranu), sprawdzenie skutku (dane, zapytanie, parametry kontrolera), nie samej obecności nazw.
5. **Przejścia:** zapis w toku, skanowanie, edycja, niezapisana notatka, zmiana języka; przełączanie kart nie zeruje stanu, nie dubluje wątków, nie startuje nagrywania i nie odbiera możliwości zatrzymania.
6. **Rozmiary:** 1000×640 i 1360×820, skala 100 % i 150 %, PL i EN; kontrast ≥ 7:1 (tekst główny), ≥ 4,5:1 (wtórny i stany), ≥ 3:1 (elementy nietekstowe); stan czytelny bez koloru.
7. **Obrazy dowodowe:** wyłącznie z własnego renderu interfejsu z danych fikcyjnych; bramka pochodzenia danych musi **zablokować** zapis ekranu z obcym identyfikatorem (test negatywny) **przed** pierwszym zapisem obrazu. Żadnych zrzutów pulpitu ani cudzych okien.
8. **Wynik:** liczby (sprawdzono / brakowało / przeniesiono / naprawiono / niezweryfikowano) osobno dla prawdziwego UI, symulacji i testów kodu; funkcje o nieznanym wyniku wymienione z nazwy.

## Czułość testu (dowód, że łapie)

Kontrolowane uszkodzenia w kopii (po jednym przebiegu testu, nie błąd kompilacji): usunięcie jedynego wejścia do edytora przy zachowanym kodzie; odłączenie kliknięcia od polecenia; zastąpienie dwóch niezależnych czasów Instant Replay jednym. Wynik Task 056: wszystkie trzy wykryte przez właściwy test ([raport](../phases/UI_FEATURE_ACCESS_TASK056.md)).

## Galeria interfejsu na GitHubie (056C; obowiązuje przy każdej zmianie wyglądu)

- **Jedyne miejsce:** publiczne repozytorium `Czekosabe/MomentForge`, gałąź `main`. Stały adres: `https://github.com/Czekosabe/MomentForge/blob/main/docs/ui-review/README.md`. Obrazy: `docs/ui-review/screens/*.png` (nazwy: małe litery ASCII, cyfry i myślniki; stałe; ten sam widok aktualizuje się w miejscu; bez archiwizowania kopii), osadzone względnymi odnośnikami.
- **Nad obrazami:** etap, bazowy commit kodu, napis „Podgląd wersji roboczej na danych demonstracyjnych”. Przy każdym widoku: zakres, język, rozmiar obrazu, skala, rozmiar logiczny w punktach egui, wersja renderu, stan (działa / SYMULOWANE / niedostępne), krótka droga od uruchomienia. **Nigdy** nie zapisuj w plikach galerii SHA przyszłego commita galerii.
- **Źródło obrazów:** wyłącznie własny render interfejsu (`Tree::render_png` w `app/tree_tests.rs`, generatory `gallery_views_from_fictional_data` i `t2_gallery_player_mixer_and_editor_views`) na znanych danych fikcyjnych; bramka pochodzenia `provenance_problem` sprawdza malowane teksty (także podpowiedzi i podpisy miniatur), tekstury (tylko te, które trzyma aplikacja), foldery biblioteki (tylko folder roboczy) i tytuły okien; miejsca na dysku roboczym zastępuje etykieta „Materiały demonstracyjne / Klip A”. Testy negatywne odrzucają: literę dysku, UNC, ścieżkę rozszerzoną, adres `file:`, profil, adres e-mail, tytuł spoza zbioru fikcyjnego, obcą teksturę i obcy folder.
- **Przed publikacją:** obrazy bezstratnie zmniejszone do ≤ 1 000 000 B (płaskie, nieprzezroczyste, bez metadanych), każdy obejrzany lokalnie w pełnym rozmiarze, niezależny przegląd prywatności i zgodności na zapisanych obrazach (sam tekstowy skan PNG nie wystarcza); wątpliwy plik pomijamy i opisujemy lukę. Surowe materiały, PDF z 056B i `perf-results/` nigdy nie trafiają do Gita (`git add -f` zabronione). Bez grafik z `assets/projekt wyglądu/`.
- **Publikacja galerii:** osobna czysta kopia dokładnie z `origin/main`, zakres wyłącznie `docs/ui-review/**` plus minimalne wpisy w `PROJECT_STATE.md` i `CHANGELOG.md`; pełny łańcuch D-109 wg [PUBLICATION](PUBLICATION.md) (jedna próba); kandydat kodu nie jest w zakresie. Po push: weryfikacja plików zdalnych pomocnikiem `perf-results/task056/gallery_links.py <pełny SHA>` (lokalnie, poza zakresem); adresu `main` nie przedstawia się jako dowodu nowej wersji, dopóki pliki nie są potwierdzone. Blokada push: raport zaczyna się od „Galeria 056C nieopublikowana” i podaje dokładną przyczynę.
- **Każdy raport o zmianie UI podaje:** adres przypięty do commita galerii, stały adres, SHA i odnośniki do zmienionych widoków. Bez automatyki sieciowej w aplikacji i bez GitHub Actions.
