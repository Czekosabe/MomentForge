# ADR 0044 — Ograniczona lokalna kolejka eksportu (D-089)

Status: **REKOMENDOWANY — realizacja Task 016**. Data: 2026-12-05. Dotyczy `crates/export-core/src/queue.rs`, `crates/library-app/src/editor_ui.rs`.

## Decyzja

Kolejka w pamięci procesu okna: **limit 16 wpisów (`MAX_JOBS`)**, statusy oczekuje/aktywne/gotowe/anulowane/niepowodzenie, **dokładnie jedno aktywne kodowanie**, anulowanie oczekującego i aktywnego,
walidacja źródła tuż przed startem (zniknięcie pliku → niepowodzenie, bez plików tymczasowych). Brak trwałości po zamknięciu aplikacji (kolejka nie wznawia się po restarcie).
Zamknięcie okna: oczekujące zlecenia stają się anulowane, aktywne dostaje sygnał stopu (jego własny protokół zapisu usuwa niedokończony plik tymczasowy; awarię obejmuje rejestr odzyskiwania z ADR 0032).

## Konsekwencje

Bez równoległego kodowania (zasoby: RES-01). Dowód: 7 testów modelu, scenariusz kolejki w EXP-UI-R.

## Kontekst i alternatywy

Wymaganie: kolejka lokalna, ograniczona, bez równoległego ciężkiego kodowania (zasoby: RES-01), z anulowaniem i walidacją źródła przed startem. Model jest czysty (testowalny bez okna: 7 testów — limit, jedno aktywne, anulowanie oczekującego/aktywnego, zamknięcie aplikacji; walidacja źródła tuż przed startem jest w oknie), a okno tylko go wykonuje. Odrzucone: kolejka trwała na dysku (nowy stan do odzyskiwania po awarii, poza zakresem), równoległe kodowanie (VRAM/CPU: PHASE_05_B §8), nieograniczona lista (zasada „brak nieograniczonych kolejek”).

## Dowód

`export-core` queue — 7 testów; scenariusz UI „kolejka”: zlecenie dodane w trakcie trwania innego, oba wyniki obecne po zakończeniu (EXP-UI-R).
