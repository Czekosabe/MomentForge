# ADR 0012 — Technologia interfejsu: egui/eframe jako kandydat (D-042)

Status: **Proposed — rekomendacja badawcza po P01-H, nie ostateczny wybór.** Zatwierdzenie: koordynator/właściciel. Data: 2026-12-01 (Task 008). Podstawa: [raport P01-H](../phases/PHASE_01_P01_H_UI_PERFORMANCE.md), [DEPENDENCIES](../DEPENDENCIES.md), [RESEARCH](../RESEARCH.md), [ADR 0010](0010-playback-backend-poc.md).

## Kontekst

Interfejs MomentForge ma być lekki, responsywny, odpowiedni do wyświetlania sprzętowo dekodowanego wideo, skalowalny dla dużych bibliotek (do 50 000 klipów w teście), przygotowany pod wielofragmentowy edytor i niezależny od modułu nagrywania. Zadanie wymagało **wyboru na podstawie rzeczywistych pomiarów**, głównego kandydata i co najwyżej jednej alternatywy do krótkiego porównania praktycznego. Warunki właściciela: egui/eframe jako główny kandydat w wersji **0.37.0** (nie 0.38.0 z dnia zadania), dokładne przypięcie, Slint tylko po analizie licencji i osobnej zgodzie, bez aktualizacji Rusta.

## Porównanie (co zmierzono, co tylko przeczytano)

| Kryterium | egui/eframe 0.37.0 (wgpu 30.0.2) — **zmierzone** | Slint 1.19.1 — dokumentacja | iced 0.14.0 — dokumentacja |
|---|---|---|---|
| Integracja z Rust | w pełni natywna; tryb natychmiastowy, jeden `ui` na klatkę; 351 pakietów w locku (122 kompilowane na Windows) | natywna (DSL `.slint`), osobny kompilator DSL | natywna (Elm-like) |
| Licencja | MIT OR Apache-2.0 | GPL-3.0-only OR Royalty-free-2.0 OR Software-3.0 — **warunki royalty-free nieprzeczytane**, decyzja wymaga lektury i zgody | MIT |
| Dojrzałość | wersja 0.37.0 użyta (0.38.0 opublikowana w dniu zadania — pominięta) | 1.x, aktywny | README: „experimental” |
| Renderowanie GPU | wgpu (DX12/Vulkan), **DX12 na NVIDIA zmierzony** | femtovg / skia / software; feature `unstable-wgpu-30` — import zewnętrznej tekstury D3D11 **nieudokumentowany w przeczytanych źródłach** | wgpu i tiny-skia; import zewnętrznej tekstury **niezweryfikowany** |
| Wideo (tekstura dekodera) | **zmierzone:** z kopią GPU→CPU→GPU (1,9 ms/klatkę przy 960×540); zero-copy **nie podjęte** | niezweryfikowane | niezweryfikowane |
| Wirtualizacja dużych kolekcji | **zmierzone:** własne rysowanie widocznych wierszy (`ScrollArea::show_viewport`), 28 kart niezależnie od N, 0 interwałów > 33 ms do 50 000 klipów | `ListView` — niezweryfikowana | `lazy` jako feature — niezweryfikowana |
| Bezczynność | **zmierzone:** 1 klatka/10 s w stanie ustalonym, CPU ≈ 0%; zminimalizowane okno nie jest rysowane | niezmierzone | niezmierzone |
| Pamięć procesu | **zmierzone:** ≈ 400 MiB private tuż po starcie, 530–660 MiB w pracy (w tym runtime DX12/wgpu i D3D11/MF) | niezmierzone | niezmierzone |
| Dostępność | AccessKit włączony (UI Automation) — **nie sprawdzano** czytnikiem | wg dokumentacji — niezweryfikowane | wg dokumentacji — niezweryfikowane |
| Własna oś czasu edytora | brak gotowego widgetu; rysowanie własne (prototyp: pasek z zakresami, seek/przeciąganie) | do zbudowania | do zbudowania |

## Decyzja (propozycja)

**egui/eframe 0.37.x + wgpu jako podstawa dalszych prac nad biblioteką i odtwarzaczem**, ponieważ jako jedyny został zmierzony i spełnił wszystkie zarejestrowane kryteria płynności (p99 interwału 7,8 ms przy ekranie 144 Hz, 0 zacięć > 100 ms) przy 100–50 000 klipów, odtwarzaniu 1080p60 i stabilności (§ raportu P01-H). **To nie jest wybór ostateczny:** nie zmierzono alternatyw, a trzy własności (zero-copy wideo, pamięć procesu, własna oś czasu edytora) są otwarte.

Warunki i otwarte pytania (do osobnych zadań, nie do P01-H):
1. **Zero-copy:** PoC importu współdzielonej tekstury D3D11 do wgpu (uchwyt NT + fence, `wgpu::hal::dx12` przez `as_hal`; wymaga `unsafe` i ADR). Fakty sprzyjające: w grafie jedna wersja `windows` 0.62.2 (typy COM wspólne z `wgpu-hal`), DX12 i adapter NVIDIA zgodne z urządzeniem dekodera. Do rozstrzygnięcia: koszt synchronizacji, hybrydowy panel (iGPU) i kopia między adapterami.
2. **Pamięć procesu** (≈ 400 MiB zaraz po starcie): rozdzielić proces tła/zasobnika (bez grafiki) od okna głównego — spójne z ADR 0008 (izolacja procesowa).
3. **Edytor:** oś czasu wielofragmentowa rysowana własnym malarzem; ocena, czy tryb natychmiastowy wystarczy przy setkach zakresów i wielu ścieżkach audio.
4. **Dostępność i IME:** przegląd czytnikiem ekranu, nawigacja klawiaturą, polskie znaki (czcionka systemowa zadziałała dla etykiet).
5. **Czcionki:** `default_fonts` pominięte (licencje OFL/Ubuntu); polityka dystrybucji czcionek do ustalenia (Segoe UI jest zasobem systemu, nie dystrybuowanym).
6. **Slint:** wymaga przeczytania `LicenseRef-Slint-Royalty-free-2.0` i zgody, potem krótkiego porównania praktycznego na tych samych danych (skrypt `run-p01h.ps1` jest niezależny od frameworka w warstwie danych, miniaturek i wideo — `data.rs`, `thumbs.rs`, `video.rs`).
7. Aktualizacja do egui 0.38.x dopiero po upływie czasu i przeglądzie zmian (API zmienia się między wersjami: 0.37 ma `App::ui`, `Panel`, przemianowane metody).

## Konsekwencje

- Zależność od ekosystemu egui (wersje 0.x z częstymi zmianami API); przypięcie dokładnych wersji i przegląd przy każdej aktualizacji.
- Rozdzielenie warstw (`data`/`thumbs`/`video` bez egui w logice) ułatwia ewentualną wymianę frameworka.
- `deny.toml` rozszerzony o `Zlib` i `ISC` (z uzasadnieniem); +332 pakiety w `Cargo.lock` zwiększają powierzchnię audytu — wymaga okresowego `cargo audit`/`cargo deny` (baza advisory z 2026-11-30, nieaktualizowana w Task 008).
