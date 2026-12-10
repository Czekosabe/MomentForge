# Task 030 — Phase 06-D: zegar audio, synchronizacja i odporność źródeł (raport fazy)

Status: **ZAAKCEPTOWANY przez koordynatora z udokumentowanymi ograniczeniami (2026-12-10, D-215…D-218; §15) — publikowany jako commit 28 `feat(audio): add drift correction and source resilience` po zaliczeniu bramek** (polecenie koordynatora z 2026-12-10, po zamknięciu Task 029: D-203…D-205). Punkt wyjścia: commit `7fc20bf` (= `origin/main`), migawka `chk-task030-start-20261210`.

## 1. Zakres i autoryzacja (polecenie §3, §11)

Utrzymane z Task 029: wyłącznie własne, kontrolowane generatory (`mf-audiogen`) i ich autoryzowane drzewa procesów, WASAPI process loopback w trybie INCLUDE, własne okna testowe (`mf-capwin`), ≤ 300 s jednego ciągłego przebiegu, artefakty lokalnie poza Git. **Nieautoryzowane i niewykonane:** mikrofon i inne fizyczne wejścia, dźwięk prywatnych aplikacji i całego systemu, gry, zmiana urządzenia domyślnego, sterowniki i urządzenia wirtualne, zmiana głośności i routingu. Niezależny zegar fizyczny nie jest dostępny w tym zakresie, dlatego niezależny zegar jest **symulowany deterministycznie** (`recording_core::audio_sim`); rzeczywisty pomiar sprzętowy (mikrofon) — **NOT RUN** (brak autoryzacji). Symulacja nie jest przedstawiana jako dowód synchronizacji rzeczywistego mikrofonu.

## 2. L-238 — ustalenia końcowego przeglądu Task 029 (§4)

### 2.1 Trwała utrata po pierwszej nieudanej kontroli (4.1)

`loopback.rs` (`Shared::tainted`, `Channel::fail`): **pierwsza** nieudana kontrola tożsamości trwale „skaża” źródło — późniejsza udana kontrola (`verified`) niczego już nie zwalnia; pakiety odczytane po ostatniej udanej kontroli są odrzucane i liczone (`unverified_dropped_*`); pakiety dodane po skażeniu albo po końcu (pozostawiony wątek przechwytywania) są odrzucane i liczone; `push_final` zamienia każde zakończenie skażonego źródła w `Lost(pierwsza przyczyna)`; udana kontrola przy zatrzymaniu nie nadpisuje porażki nadzorcy; błąd przechwytywania w końcowym opróżnieniu jest utratą (`Lost`), nie `End`. Liczba porażek w `AudioFeedStats::identity_failures` (≤ 1). Testy deterministyczne: `a_failed_check_followed_by_a_passing_one_releases_nothing_more_and_the_source_ends_lost`, `a_failure_while_stopping_wins_over_a_pass_at_the_stop`, `a_loss_with_pending_packets_keeps_what_was_verified_and_discards_the_rest` (także pakiety pozostawionego wątku po końcu), `identity::a_source_that_ended_is_gone_and_a_reused_process_id_with_another_creation_time_is_refused` (koniec źródła → `Gone`/`Recycled`, ponowne użycie PID → `Recycled`).

### 2.2 Aktywacja asynchroniczna po przekroczeniu czasu (4.2)

Rzeczywisty kontrakt, nie tylko komentarz: oczekiwanie `await_completion` jest ograniczone (`ACTIVATION_TIMEOUT` = 5 s) i **przerywane przez flagę zatrzymania** (plasterki 20 ms); wynik `Completed` / `TimedOut` / `Cancelled` / `Abandoned`. Przy `TimedOut`/`Cancelled`: obsługa zakończenia, operacja, `PROPVARIANT` i parametry aktywacji (na stercie) są celowo porzucane (`mem::forget`, licznik `detached`) — API może ich jeszcze użyć; odbiornik kanału jest zwalniany, więc spóźnione `ActivateCompleted` trafia wyłącznie do `Signal::fire`, który nic nie robi poza zliczeniem (`late_completions`); klient audio, który mógłby jeszcze powstać, **nigdy nie jest inicjalizowany ani uruchamiany** (nikt nie ma do niego referencji) — brak nieautoryzowanego przechwytywania; wątek **nie wywołuje `CoUninitialize`** (porzucone obiekty żyją w jego MTA), a pracownik odmawia źródła i kończy się — proces zwalnia wszystko (izolacja procesowa przez istniejący nadzór Job Object). `Abandoned` (obsługa zwolniona bez wywołania) = zwykły błąd. Testy: `the_activation_wait_completes_times_out_within_its_bound_and_is_cancelled_by_the_stop` (opóźnione zakończenie, limit, spóźnione zakończenie liczone, anulowanie przez stop < 1 s, porzucenie).

### 2.3 Osierocony potomek po zakończonym rodzicu pośrednim (4.3)

`identity.rs`: `HashCache` jednego źródła jest wspólny dla wątku przechwytywania i nadzorcy (`Arc<Mutex<…>>`) i **pamięta członków drzewa** widzianych przez wcześniejsze kontrole (ograniczenie 4096); `tree_of(root, procs, remembered)` traktuje zapamiętanych członków jako **rodziców** — dzieci zakończonego członka (sieroty) i dzieci procesu, który przejął zapamiętany PID, pozostają w drzewie i muszą być na liście dozwolonych (fail-closed); sam proces z ponownie użytym PID nie staje się członkiem. Test jednostkowy na migawkach syntetycznych (`an_orphan_whose_parent_member_has_ended_stays_in_the_tree_once_the_parent_was_seen`, w tym „bez pamięci sierota jest niewidoczna” = defekt Task 029). Scenariusz rzeczywisty `neg-orphan` (wyłącznie własne procesy): dziecko K generatora A po N ms uruchamia własne okno testowe `mf-capwin.exe` (stałe argumenty, plik obok, spoza listy dozwolonych audio, 3 s) i natychmiast się kończy → okno jest sierotą drzewa A; wymagane: jawna utrata ścieżki 0 z nazwaniem obcego procesu, utrata podczas nagrywania, **trwałość utraty** po zakończeniu okna (żadne okno ścieżki 0 od 1 s po utracie nie zawiera A/K powyżej progu przesłuchu), ścieżka 1 bez zmian. Ograniczenie: członek, który powstaje **i** kończy się między dwiema kontrolami (100 ms) bez zauważenia, pozostawia swoje dzieci nieznanymi — w zakresie autoryzowanym niemożliwe; dla dowolnych aplikacji część L-234. **L-234 nie jest uznawane za rozwiązane.**

### 2.4 Pozostałe uwagi L-238 (NOTE)

Poprawione: generator sprawdza `--delay-ms` przed uruchomieniem dziecka; nieaktualne komentarze („co 250 ms”, „params na stosie”); pakiety pozostawionego wątku po `End` (odrzucane, liczone); błąd końcowego opróżnienia → `Lost`. `first_at_ms` z surowego znacznika z przyszłości i `marker_identity` (przesunięcie o wielokrotność 5 s) — zob. §12.

## 3. L-230 — `IAudioClock` klienta process loopback (§5)

(Wyniki oficjalne `aud-g4`: każda ścieżka process loopback we wszystkich przebiegach.) `GetService(IAudioClock)` na kliencie process loopback zwraca **`E_NOINTERFACE` (0x80004002)** — interfejs zegara **nie jest dostępny** dla tego klienta (a więc i `IAudioClock2::GetDevicePosition`). Znaczniki pakietów: dopasowanie policzona pozycja → QPC daje 0,0 ppm i 0,148 µs RMS — znaczniki są wyprowadzane z pozycji strumienia (wspólna podstawa czasu); **zero dryfu z tej samej podstawy czasu nie jest dowodem braku dryfu**. Rozróżnienie: (1) fizyczny zegar urządzenia — po stronie przechwytywania nieobserwowalny; po stronie renderowania generatora odczytywany przez `IAudioClock` jego własnego strumienia (co 500 ms). **Sprostowanie wartości deweloperskiej:** „−50,1 ppm” (≈ 12 s) okazało się artefaktem krótkiego okna — oficjalnie (`aud-g4`, 53 generatory z oknem ≥ 10 s) nachylenie maleje z długością okna: ≈ 30 s → −15…−50 ppm, ≈ 60 s → −2,5…−3,8 ppm, **≈ 300 s (przebieg długi) → −0,49 ppm**; przyczyną jest stan przejściowy po starcie strumienia, nie dryf. Zegar renderowania punktu końcowego **nie wykazuje mierzalnego dryfu względem QPC** w tym środowisku (≤ ≈ 0,5 ppm w 300 s); generator z pauzami (`patterns`) daje wartości bez znaczenia (pozycja stoi w pauzach) — raportowane, nieoceniane; (2) logiczna pozycja strumienia process loopback — liczona przez przechwytywanie; (3) oś czasu Recording Core — QPC (`Instant`) od `t0` zegara slotów obrazu. Wynik negatywny jest wynikiem: **nie użyto innego loopbacku jako obejścia**. Jednostki i rozdzielczość: QPC w jednostkach 100 ns (`GetPosition` → `pu64QPCPosition`), pozycja w jednostkach `GetFrequency`; dla loopbacku niedostępne.

## 4. Synchronizacja i kontrolowany dryf (§6)

Decyzja z pomiaru (test `placement_alone_corrects_250_ppm_only_by_counted_jumps_of_the_waveform`): sama korekcja umieszczania przy 250 ppm usuwa/wstawia blok > 96 ramek co ≈ 8 s — **skok przebiegu** (max różnica sąsiednich próbek > 2× naturalnej). Dlatego dodano minimalną, ograniczoną korekcję w `recording-core` (bez nowej zależności, bez `unsafe`): `EwFit` (wykładniczo ważone dopasowanie czasu do pozycji źródła, τ = 20 s; reset przy nieciągłości albo punkcie poza prostą o > tolerancję), włączenie przy wiarygodnym dopasowaniu (rozpiętość ≥ 5 s, błąd standardowy ≤ 5 ppm) i |dryf| ≥ 20 ppm, wyłączenie po 10 s z korekcją < 10 ppm, człon proporcjonalny 4 ppm na ramkę filtrowanego błędu umieszczenia (≤ 200 ppm), ograniczenie ±1000 ppm (poza zakresem: tylko umieszczanie, liczone), resampler strumieniowy Catmull-Rom (≈ 2 ramki opóźnienia; poza korekcją przejście bit-w-bit). Rozliczenie: `delivered + correction_added = correction_removed + placed + warmup + overlap_dropped + after_end`. Przesunięcie początku (pierwszy pakiet) jest umieszczane dokładnie i nie jest „korygowane” — korekcja dotyczy wyłącznie tempa. Alternatywy: biblioteka resamplera (nowa zależność bez potrzeby przy |ratio − 1| ≤ 1e-3; jakość Catmull-Rom przy 1,5 kHz ≈ 81 dB SNR samej interpolacji), sama korekcja umieszczania (skoki), korekcja wyłącznie członem P (szum znaczników → modulacja tempa).

Testy jednostkowe (symulacja deterministyczna, długie osie wirtualne; wartości: `cargo test -p recording-core --lib audio -- --nocapture`, wiersze `DRIFT-EVIDENCE`): ±50/±100/±250 ppm (240 s: 0 zdarzeń umieszczenia po 60 s, błąd ≤ 48 ramek, SNR ostatniej sekundy ≥ 60 dB, brak skoków, rozliczenie), 0 ppm (bez włączenia, wynik identyczny bit-w-bit z samym umieszczaniem; 10 ppm — bez resamplingu), 3600 s przy 250 ppm, dryf zmienny (±150 ppm, okres 120 s), nagła nieciągłość (jedna luka 2400 ± 8 ramek, reset i ponowne włączenie), niewiarygodne znaczniki (jitter ±1,5 ms, znaczniki brakujące/oznaczone, źródło 2000 ppm poza zakresem), późne źródło (przesunięcie startu 3 s dokładnie zachowane).

Weryfikacja w zdekodowanym pliku: scenariusze `sim-drift` / `sim-drift-nocorr` (ścieżka 0 = rzeczywisty generator A, ścieżka 1 = źródło symulowane ze znacznikami na dokładnych sekundach QPC, obraz = okno testowe D3D). Wyniki oficjalne — §8. Stałe przesunięcie rzeczywistego łańcucha (generator → silnik → loopback, okno → WGC) względem dokładnego QPC: 26–43 ms (`aud-g4`) — dlatego dla par rzeczywiste/symulowane oceniany jest wyłącznie dryf przesunięć, a ścieżka symulowana — bezwzględnie na zegarze QPC (kryteria w nagłówku sterownika).

## 5. Odporność na awarie (§7)

Symulacja kontrolowana (`sim-fault`, źródło symulowane z jednym wstrzykniętym błędem; ścieżka 0 = rzeczywisty generator, obraz syntetyczny): utrata urządzenia (`AUDCLNT_E_DEVICE_INVALIDATED`, symulowana), zmiana formatu strumienia, awaria interfejsu przechwytywania, utrata przed pierwszym pakietem (aktywacja), nieciągłość pakietów (50 ms), nieprawidłowy znacznik (10 s w przyszłość), brak znaczników, flagi błędu znacznika, przestój 300 ms, przeciążenie kolejki (pakiety nieodebrane 6 s > pojemność 512), źródło, które nigdy nie dostarcza danych. Zatrzymanie podczas oczekiwania na aktywację — test jednostkowy `await_completion` (rzeczywiste API aktywacji nie daje się zawiesić w autoryzowanym zakresie); błąd zapisu — scenariusz `fault-disk` (regresja). Utrata zawsze jawna (`Lost` z przyczyną „simulated …”), bez przełączenia na inne urządzenie lub proces; cisza ścieżki rozliczona; pozostałe ścieżki i obraz ciągłe. Urządzeń nie odłączano, usług nie wyłączano, ustawień nie zmieniano — **zmiana rzeczywistego urządzenia: NOT RUN**.

## 6. L-237 i L-232 (§8)

**L-237 rozwiązane w narzędziu:** `analysis::decode_track_stereo` + `measure_stereo` — każdy kanał osobno, poziom roli w oknie = wyższy z kanałów, kliknięcia z obu kanałów. Testy: mono/identyczne kanały przy −24/−30/−40/−60 dBFS (±0,1 dB; stara metoda +3,01 dB odtworzona), ton w jednym kanale, różne kanały, **sygnał zabroniony w przeciwfazie** (stara metoda go znosi; nowa wykrywa −80 dBFS), przesłuch −95 dBFS (mierzony, poniżej progu). Historyczne wyniki `aud-g3` i manifest bez zmian.

**L-232 — diagnoza ograniczona:** etapy (pomiar deweloperski, `a-alone`): próbki generatora — szczyt −30,00 dBFS (f32, kod); próbki odebrane przez WASAPI = przekazane do Recording Core — szczyt **−43,42 dBFS**, RMS −46,51 dBFS (licznik w `drain`); zdekodowany plik — **−43,51 dBFS** na kanał (oba kanały). Głośność **własnej** sesji generatora (`ISimpleAudioVolume`, odczyt) = 1,0, bez wyciszenia; głośność strumienia (`IAudioStreamVolume`, odczyt) = 1,0 na każdym z **8** kanałów — silnik prowadzi stereofoniczny strumień generatora jako 8-kanałowy (miks punktu końcowego). Obniżenie ≈ 13,4 dB powstaje więc **w silniku audio przed dostarczeniem próbek przechwytywaniu**; hipoteza konwersji kanałów (stereo → miks 8 kanałów → stereo `AUTOCONVERTPCM`) pozostaje **nieudowodniona**. Bez zmian głośności i urządzeń, bez AGC, normalizacji i automatycznego wzmocnienia. L-232 pozostaje ograniczeniem.

## 7. Rzeczywiste a syntetyczne dowody

| Dowód | Źródło | Charakter |
|---|---|---|
| L-238 (skażenie, zatrzymanie, aktywacja, pamięć drzewa) | testy jednostkowe + `neg-orphan` ×2 (własne procesy) | deterministyczny + rzeczywisty (własne procesy testowe) |
| `IAudioClock` loopbacku (L-230) | każdy przebieg rzeczywisty `aud-g4` | **rzeczywisty** (wynik negatywny `E_NOINTERFACE`) |
| zegar renderowania generatora | każdy generator `aud-g4` | rzeczywisty, strona renderowania (≈ 0 ppm w 300 s) |
| korekcja dryfu ±50/±100/±250 ppm, 0 ppm, zmienna, nieciągłość, jitter, późne źródło, 3600 s | testy jednostkowe (osie wirtualne) | **symulowany** zegar |
| korekcja w zdekodowanym pliku (`sim-drift*`, długi 280 s) | rzeczywisty potok (pracownik, koder, plik, analiza) + źródło **symulowane** | zegar **symulowany**, reszta rzeczywista |
| awarie źródła (`sim-fault`, 11 rodzajów) | źródło **symulowane** z błędem | symulacja; zmiana rzeczywistego urządzenia — **NOT RUN** |
| regresja Task 029 (dwie/trzy ścieżki, A/V 1080p60, negatywy, błędy) | rzeczywiste własne generatory + okno testowe | rzeczywisty |
| mikrofon / fizyczny niezależny zegar | — | **NOT RUN** (brak autoryzacji, §3 polecenia) |

## 8. Regresja audio/wideo, synchronizacja, jakość, zasoby (oficjalne `aud-g4`)

**Regresja (część 1, progi Task 029 bez zmian): 23 PASS / 0 FAIL.** A/V 1080p60 (3 × 30 s): mediana +3,00 / +6,67 / +7,17 ms, maks. 13,17 / 15,67 / 15,67 ms; synchronizacja ścieżek: mediana −6,0 / −4,0 / −4,5 ms, dryf 0,00 ms; `a-alone`: 0 luk/nałożeń, długość +10,7 ms, obce role ≥ 72,2 dB poniżej odniesienia (pomiar na kanał, L-237). Poziom odebrany przez WASAPI (RMS, wszystkie ścieżki rzeczywiste): −49,44…−43,49 dBFS; poziom kanałów pliku: −43,56 dBFS (szczyt sinusa) dla generatora −30 dBFS (L-232).

**Zegar symulowany (część 2), ścieżka symulowana S:**

| ppm | czas | dryf zmierzony | usunięte − dodane (ideał) | maks. korekcja | zdarzenia | znaczniki: mediana / rozrzut / dryf |
|---|---|---|---|---|---|---|
| −250 | 30 s | −250,17 | −366 (−360) | 455,8 | 0 | 0,004 / 1,0 / 0,94 ms |
| −100 | 30 s | −100,17 | −144 (−144) | 181,2 | 0 | 0,40 / 0,5 / 0,38 ms |
| −50 | 60 s | −49,99 | −149 (−144) | 113,7 | 0 | 0,47 / 0,5 / 0,31 ms |
| 0 | 30 s | −0,18 | 0 (0), bez resamplingu | 0 | 0 | 0,07 / 0,0 / 0,0 ms |
| +50 | 60 s | +50,01 | +145 (+144) | 86,8 | 0 | 0,41 / 0,0 / 0,0 ms |
| +100 | 30 s | +99,86 | +142 (+144) | 152,1 | 0 | 0,47 / 0,0 / 0,0 ms |
| +250 | 30 s | +249,81 | +361 (+360) | 434,2 | 0 | 0,22 / 1,0 / −0,63 ms |
| +250, **bez korekcji** (kontrola) | 30 s | +249,82 | — | — | **3 nałożenia** | 1,01 / 1,0 / −0,25 ms |
| +250, **długi 1080p60** | 280 s | +250,01 | +3357 (+3360) | 354,8 | 0 | 0,14 / 0,5 / −0,05 ms |

Długi przebieg (280 s, 1080p60, rzeczywisty A + symulowany S): 42 kontrole PASS; A/V (A): mediana +17,5 ms, maks. 18,0 ms, dryf +0,51 ms (224 pary); A/V (S): dryf −0,05 ms; dryf A ↔ S 0,0 ms; pokrycie S 2800/2800 okien. Zasoby pracownika (część ustalona): prywatne bajty −2,08 MiB/min (PASS ≤ 2), uchwyty 380 → 244 (PASS), wątki 22 → 5 (PASS) — uwaga L-235(1): koniec części ustalonej wypada w finalizacji.

**Wynik FAIL (zachowany): `S-sim-drift-nocorr-250`** — scenariusz kontrolny (wyłącznie umieszczanie, korekcja wyłączona): `track1-A/C/K-absent` FAIL — najwyższy poziom w pasmach obcych ról −79,2 / −80,2 / −76,3 dBFS (49,2 / 50,2 / 46,3 dB poniżej odniesienia; próg 60 dB). Weryfikacja (po wyniku, bez zmiany kryterium): trzy okna z najwyższą energią w pasmach A/K (7,4 s, 15,3 s, 23,4 s) to **dokładnie** trzy okna (poza znacznikami) ze skokiem przebiegu — trzy odrzucenia nałożenia po ≈ 96 ramek co ≈ 8 s; twarde cięcie tonu daje szerokopasmowy rozprysk. Poziom zależy od fazy cięcia (przebieg deweloperski `dev2` tej samej kontroli: −113,7 dBFS, PASS). To jest wada **mechanizmu Task 029** (korekcja dryfu wyłącznie blokami), którą D-210 zastępuje; w trybie z korekcją (domyślnym) 0 zdarzeń umieszczenia we wszystkich przebiegach `aud-g4`. Zdarzenia umieszczenia pozostają jednak możliwe także z korekcją (źródło poza zakresem ±1000 ppm, jitter > 2 ms, opóźniony pakiet) i dają ten sam rozprysk — L-240. Kryterium nie zostało zmienione, przebieg nie został powtórzony.

**Awarie (część 2): 11 × PASS.** Utrata (urządzenie / format / interfejs): jawna utrata z przyczyną „simulated …”, nic po utracie nie umieszczono, ton nie wraca w pliku (`fault-loss-persists`), ścieżka 0 i obraz bez zmian; aktywacja: nic nie dostarczono ani nie umieszczono; nieciągłość: 1 luka, reset dopasowania; `badts`/`untimed`/`tserr`: zliczone, bez luk; przestój 300 ms: wchłonięty; przeciążenie: przepełnienie kolejki zliczone, 1 luka; zawieszenie: cała ścieżka liczoną ciszą. **Osierocony potomek (`neg-orphan` ×2): PASS** — utrata 11,9 s / 12,5 s z nazwaniem obcego procesu, 0 z 71 / 66 okien po utracie z dźwiękiem A/K.

**Koszt nowych mechanizmów (`bench-correction`, 600 s dźwięku, jeden rdzeń):** korekcja 1,507 s CPU = **0,251 %** rdzenia na ścieżkę; samo umieszczanie 0,0036 %; przejście bez korekcji 0,0041 %. Kontrola tożsamości bez zmian kosztu (pamięć drzewa: ≤ 4096 wpisów); sonda zegara: 4 odczyty/s.

## 9. Przegląd niezależny (§10)

Jeden ukierunkowany przegląd (agent tylko do odczytu, bez uruchamiania; 9 deklaracji do weryfikacji): **0 krytycznych, 2 istotne, 6 drobnych, uwagi.** Wszystkie 9 deklaracji potwierdzone (L-238 4.1–4.3, sonda zegara, znaki/jednostki/rozliczenie korekcji, ograniczona kolejka symulacji, analiza na kanał, generator tylko odczytuje głośność, regresja kryteriów Task 029). Poprawione przed zamrożeniem `aud-g4`:

| # | Ustalenie | Poprawka |
|---|---|---|
| 1 (istotne) | `fault-no-other-source` nie mogło zawieść | `fault-nothing-after-loss` (umieszczone ≤ chwila utraty + 100 ms) + `fault-loss-persists` w zdekodowanym pliku |
| 2 (istotne) | jeden odstający znacznik kasował dopasowanie | reset dopiero po 3 kolejnych punktach poza prostą lub fladze nieciągłości; pojedynczy pomijany i liczony (`correction_outliers`); test |
| 3 | wyłączenie korekcji gubiło 1–2 ramki | pakiet przejściowy z krokiem lądującym dokładnie na siatce wejścia (`correction_release_packets`); test ciągłości i długości (pierwsza wersja — wyrzucenie zaległych ramek — dawała skok fazy do 1,5 ramki: wykryte testem, zastąpione) |
| 4 | reguła źródeł nie obejmowała odczytu głośności | test `the_render_output_and_the_generator_only_read_volumes` |
| 5 | seria `device` sondy nieograniczona | każda seria ograniczona osobno |
| 6 | ograniczenia drzewa „fail open” | osiągnięcie ograniczenia = odmowa (`Refusal::Unknown`); test |
| 7 | ponownie użyty PID zapamiętanego członka | pamięć z czasem utworzenia; dzieci nowego procesu nie są członkami, sieroty oryginału są; test |
| 8 | kryteria niezdolne do porażki / zawodzące z konstrukcji | `--sim-ppm` ≤ ±300; `sim-net-correction` zaostrzone (10 % + 24 ramki, łącznie z umieszczaniem) i z warunkiem rozróżnialności (±50 ppm → 60 s); `lost-activation` niezależne od wyścigu z początkiem osi |
| uwagi | spóźnione zakończenie w oknie timeout → zamknięcie; kontrola przy zatrzymaniu liczona; komentarze (100 ms, reset dopasowania); kolejka symulacji odrzuca tylko pakiety | poprawione |

Niepoprawione (udokumentowane): `Wait::Cancelled` i `Wait::Abandoned` praktycznie nieosiągalne — zachowane defensywnie z opisem. Dodatkowo: przejście bez korekcji nie kopiuje już pakietu ani nie alokuje ciszy. Koszt przeglądu w rejestrze: `rev` 430 s (szacunek).

## 10. Przebiegi oficjalne i bramki

Kryteria zarejestrowane w nagłówkach `mf-audio-drive.rs` i `scripts/measure-task030-audio.ps1` przed pierwszym przebiegiem oficjalnym (zmiany po przeglądzie — przed zamrożeniem). Generacja **`aud-g4`**: `perf-results/task030/frozen-aud-g4` (4 binaria), `manifest-aud-g4.json` (279 źródeł, 5 konfiguracji, 4 binaria, 1 skrypt), migawka `gen-aud-g4`.

| Część | Zawartość | Wynik | Czas |
|---|---|---|---|
| 1 | regresja Task 029 | **23 PASS / 0 FAIL** | 457 s |
| 2 | sieroty, zegar symulowany, awarie, koszt | **21 PASS / 1 FAIL** (`S-sim-drift-nocorr-250`, §8) | 541 s |
| 3 | długi 280 s + zasoby | **4 PASS / 0 FAIL** | 356 s |

Po pomiarach: weryfikacja manifestu `aud-g4` **PASS**, rejestr zamrożeń **PASS** (77 generacji, 327 artefaktów). Dowód jednostkowy (`DRIFT-EVIDENCE`, 30 testów audio): `perf-results/task030/guard/run-unit-drift-evidence.log.err`.

Bramki: §11.

## 11. Warunki środowiska, bramki końcowe, migawka

**Warunki przed bramkami (2026-12-10):** brak pozostałych procesów `mf-*`/`ffmpeg`; wolna pamięć ≈ 19,8 GB; obciążenie CPU ≈ 3 %; zasilanie sieciowe; RES-01 PASS przed każdym ciężkim poleceniem (commit ≈ 29 %, wolne miejsce ≈ 167 GiB). Kod zamrożony przed `aud-g4` (zmiany po pomiarach — wyłącznie dokumentacja).

**Przed zamrożeniem:** `cargo fmt` (3 crate'y), clippy `--all-targets -D warnings` (`recording-core`, `audio-capture-win`, `audio-win`, `capture-win`) PASS, testy jednostkowe tych crate'ów PASS (128 + 46 + 20 + 5 + 3 + …), komentarze `SAFETY` dla nowych bloków `unsafe` (bramka N81/Q-11 w pełnych bramkach).

**Bramki końcowe:** pełne `scripts/test-gates.ps1` (`CommitDelta 0`, bez commita) — wynik w §11.1; pełny Strict (`quality.ps1 -Mode full -Strict`) uruchamiany na drzewie z ukończoną dokumentacją — wynik, skrót drzewa i migawka końcowa `chk-task030-final-20261210` w raporcie końcowym (zapis w dokumentach zmieniłby drzewo objęte dowodem Strict).

### 11.1 Wynik `test-gates` — **BLOCKED**

Pełne `scripts/test-gates.ps1 -CommitDelta 0` zostało **zatrzymane przez program budżetu po osiągnięciu limitu 1200 s na polecenie** (kod 16, `RES-01 STOPPED`): wykonano 99 ze 116 przypadków — **99 PASS, 0 niezgodnych z oczekiwaniem**; pozostałe 17 (od N60) — **NOT RUN**; plik wyników JSON nie powstał. Task 029: pełny przebieg 1085–1116 s. Prawdopodobna przyczyna wydłużenia (niezweryfikowana pomiarem): nowe testy jednostkowe korekcji dryfu (osie wirtualne do 3600 s; zestaw `recording-core` ≈ 55 s w debug), uruchamiane w wielu przypadkach negatywnych. Limitu nie zwiększono samodzielnie (polecenie: ≤ 1200 s na polecenie), a skrócenie testów zmieniłoby źródła objęte manifestem `aud-g4`. **Wymagana decyzja koordynatora:** zgoda na jeden pełny przebieg z dłuższym limitem albo podział przebiegu.

## 12. Ograniczenia

L-230 (zegar przechwytywania nieobserwowalny; mikrofon/fizyczny zegar NOT RUN), L-232 (obniżenie ≈ 13,4 dB w silniku — przyczyna nieudowodniona), L-234 (model zgody i polityka drzewa przed rzeczywistymi aplikacjami), L-239 (uwagi narzędzi, opóźnienie resamplera, stałe opóźnienie łańcucha 26–43 ms), **L-240** (rozprysk zdarzeń umieszczenia — zachowany FAIL kontroli), L-235(1) (kontrola uchwytów długiego przebiegu kończy się w finalizacji), zmiana rzeczywistego urządzenia — NOT RUN; najdłuższe nagranie 280 s (D-201).

## 13. Budżet

Rejestr `perf-results/task030/budget` (pule: eksploracja 4500 s — diag/dev/build; końcowa 4500 s — rev/official/gate/pub; ≤ 1200 s na polecenie). Stan przed bramkami: eksploracja ≈ 1310 s zużyte; końcowa: przegląd 430 s (szacunek), dowód jednostkowy 113 s, zamrożenie 6 s, część 1 457 s, część 2 541 s, część 3 356 s, weryfikacja manifestu 118 s. Bramki i koszt końcowy — raport końcowy.

## 14. Rekomendowany Task 031

(1) Łagodzenie krawędzi zdarzeń umieszczenia (krótkie przenikanie przy wstawieniu ciszy i odrzuceniu nałożenia) z kryterium rozprysku i kontrolą bez korekcji (L-240); (2) rozliczenie L-234 (model zgody, polityka drzewa, ochrona przed podstawieniem rodzica) przed rzeczywistymi aplikacjami; (3) mikrofon jako pierwszy rzeczywisty niezależny zegar — wyłącznie po osobnej, wyraźnej zgodzie właściciela; (4) D-149 (rzeczywisty test gry) bez zmian.

## 15. Final Acceptance & Publication (decyzja koordynatora 2026-12-10; D-215…D-218)

Koordynator ocenił Phase 06-D pozytywnie, przyjął [ADR 0062](../adr/0062-audio-drift-correction-and-source-resilience.md) w ograniczonym zakresie, przyznał dodatkowo ≤ 3000 s puli końcowej (w tym jeden pełny `test-gates` z limitem polecenia ≤ 1800 s; rejestry `perf-results/task030/budget-accept-tg` i `budget-accept`, po wykorzystaniu 552 s pozostałych w `budget`) i zlecił rozliczenie L-238 i L-240 przed publikacją jako commit 28 `feat(audio): add drift correction and source resilience`. Kod produkcyjny, konfiguracja i skrypt pomiarowy po pomiarach `aud-g4` **bez zmian** (zmieniana wyłącznie dokumentacja); weryfikacja wznowienia: HEAD = `origin/main` = zdalny `main` = `7fc20bf`, skrót drzewa `EFB8A27D…A78F` zgodny z dowodem Strict, migawka `chk-task030-final-20261210` identyczna z drzewem (DiffLive), manifest `aud-g4` PASS, rejestr zamrożeń PASS (77 generacji, 327 artefaktów); migawka wznowienia `chk-task030-accept-start-20261210`.

### 15.1 L-238 — kontrola bezpieczeństwa końcowa (D-217)

**Walidacja pakietów nie została osłabiona względem Task 029.** Reguła przekazania jest identyczna jak w `7fc20bf` (`Shared::front_ready`, `Channel::verified`): pakiet trafia do nagrywarki wyłącznie wtedy, gdy został odczytany **przed początkiem** kontroli tożsamości, która zakończyła się powodzeniem (`read_at ≤ verified_until`, `verified_until` = chwila **rozpoczęcia** udanej kontroli; nadzorca i kontrola przy zatrzymaniu pobierają ją przed kontrolą). Wcześniejsza udana kontrola nigdy nie zwalnia pakietu odczytanego po jej rozpoczęciu. Task 030 wyłącznie **zaostrza**: po pierwszej porażce `verified` nic już nie przesuwa, pakiety niepokryte są odrzucane (także dodawane później), każde zakończenie jest utratą (trwałość). Drzewo z pamięcią jest **nadzbiorem** drzewa Task 029 (to samo przeszukanie od źródła, dodatkowo zapamiętani rodzice; ograniczenie 4096 odmawia zamiast obcinać), więc kontrola może tylko częściej odmówić; odcięcie po czasie utworzenia dotyczy wyłącznie dodatkowych rodziców z pamięci, proces o nieznanym czasie utworzenia jest członkiem; ponownie znaleziony w żywym drzewie identyfikator jest rozwijany w całości.

**Celowe porzucanie obiektów COM po przekroczeniu czasu aktywacji — granice działania:**

| Wymaganie | Stan | Podstawa |
|---|---|---|
| czas życia parametrów i wywołania zwrotnego | parametry aktywacji i `PROPVARIANT` na stercie, porzucone (`forget`) — nigdy nie zwalniane w procesie; obsługa zakończenia porzucona z własną referencją; `Signal` współdzielony (`Arc`) z obsługą | kod `activate` |
| brak dostępu do zwolnionej pamięci | żadna porzucona struktura nie jest zwalniana; spóźnione wywołanie zwrotne dotyka wyłącznie `Signal` (zamknięty pod blokadą → tylko licznik); odbiornik kanału nie jest potrzebny | `Signal::close`/`fire`, test jednostkowy |
| brak aktywacji przechwytywania po anulowaniu | wynik operacji (`GetActivateResult`) nigdy nie jest odczytywany: ewentualny klient powstały po czasie nie ma referencji w MomentForge, nie jest inicjalizowany ani uruchamiany — nie dostarcza próbek; kanał źródła jest już zakończony | kod `activate`, `capture_thread` |
| brak nieograniczonego gromadzenia | `begin` każdego źródła wykonuje **jedną** aktywację (drugie `begin` odmawia); niepowodzenie `begin` **odmawia całego nagrania** (`run_live_with_audio` zatrzymuje źródła), pracownik wypisuje `REFUSED` i kończy się (kod 3) — w procesie powstaje co najwyżej jeden porzucony zestaw (pierwsze nieudane źródło; kolejne nie są aktywowane) | `pipeline.rs`, `mf-audio-worker.rs` |
| ograniczony czas życia procesu | pracownik kończy się po odmowie; sterownik ogranicza czas pracownika (`seconds + 60` s) i zamyka go z Job Object `KILL_ON_JOB_CLOSE`; zakończenie procesu zwalnia porzucone obiekty | `mf-audio-drive.rs` |

**Granice (nie jest to rozwiązanie bezwarunkowo bezpieczne):** (1) gwarancja zakłada **jeden pracownik na jedno nagranie** — proces długo żyjący, który ponawiałby aktywacje, gromadziłby porzucone zestawy (wymagałby nowego projektu, np. aktywacji w procesie pomocniczym na próbę); (2) opiera się na udokumentowanej regule, że API trzyma referencję do obsługi do jej wywołania; (3) ścieżka przekroczenia czasu i anulowania jest sprawdzona testem jednostkowym oczekiwania i sygnału — **rzeczywista** zawieszona aktywacja nie daje się wywołać w autoryzowanym zakresie (NOT RUN); (4) po porzuceniu wątek nie wywołuje `CoUninitialize`, a jego MTA żyje do końca procesu. L-234 pozostaje otwarte przed rzeczywistymi aplikacjami.

### 15.2 L-240 — formalne odroczenie (D-216)

Warunki koordynatora: (1) **tryb z korekcją spełnia wymagania obowiązkowe** — wszystkie przebiegi z korekcją `aud-g4` PASS (48/48 poza kontrolą); w 71 ścieżkach z korekcją (rzeczywiste i symulowane) zdarzenia umieszczenia wystąpiły wyłącznie w dwóch ścieżkach symulowanych z wstrzykniętą awarią (`F-disc`, `F-overload`, po 1 luce), ścieżki rzeczywiste process loopback — 0; (2) **kontrola ma charakter porównawczy** — `sim-drift-nocorr` uruchamia celowo wyłączoną korekcję (`--no-drift-correction`, mechanizm Task 029) jako dowód potrzeby D-210; nie jest trybem produktu; (3) **składowe obcych pasm pochodzą z nieciągłości własnego sygnału** — ścieżka 1 jest źródłem symulowanym generowanym w pracowniku (`audio_sim`), bez ścieżki przechwytywania, z własnym `Placer` i plikiem; energia w pasmach A/C/K występuje wyłącznie w trzech oknach odrzuceń nałożenia (7,4 / 15,3 / 23,4 s; poza nimi ≈ −100 dBFS), a przy włączonej korekcji ten sam mechanizm luki (`F-disc`) daje −74…−76 dBFS wyłącznie w oknach luki i ≤ −103,5 dBFS poza nimi — obraz twardego cięcia, nie przesłuchu z innego źródła (przesłuch byłby ciągły); kod umieszczania jest wspólny dla obu trybów, więc dodatkowy test nie był potrzebny; (4) **brak potwierdzonego defektu bezpieczeństwa** — tożsamość, izolacja ścieżek i reguła pakietów nie są zaangażowane. Historyczny wynik 48 PASS / 1 FAIL i kryteria `aud-g4` bez zmian; nowej generacji nie tworzono. L-240 otwarte do Task 031; wymaganie dla przyszłego przenikania: działa wyłącznie w obrębie jednej ścieżki i jej własnych próbek (nigdy między źródłami), nigdy nie zapisuje próbek po utracie tożsamości ani niepokrytych kontrolą (przenikanie do ciszy, nie z pakietów odrzuconych).

### 15.3 ADR 0062 i bramki końcowe

ADR 0062 — **przyjęty w ograniczonym zakresie** (D-215): bezpieczny Recording Core, estymacja dryfu, ograniczona korekcja częstotliwości, resampler Catmull-Rom, jawne rozliczanie próbek, obsługa utraty źródła, ograniczone bufory; treść sprawdzona względem D-206…D-214 (zgodna; uzupełniona o granice porzucania obiektów). Nie deklaruje korekcji fizycznego zegara mikrofonu; `E_NOINTERFACE` — wynik negatywny w badanym środowisku i trybie API.

Warunki środowiska przed bramkami: brak procesów `mf-*`/`ffmpeg`, wolna pamięć ≈ 19,8 GB, zasilanie sieciowe, RES-01 przed każdym ciężkim poleceniem. Bramki dla commita 28 (`CommitDelta 1`): pełne `test-gates` (jeden przebieg, limit 1800 s) i pełny Strict — wyniki w raporcie końcowym i w `perf-results/task030/` (zapis wyniku Strict w dokumentach zmieniłby drzewo objęte dowodem). Wynik pierwszego, przerwanego `test-gates` (99/116 PASS, 17 NOT RUN) pozostaje zachowany (§11.1).
