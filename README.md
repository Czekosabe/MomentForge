# MomentForge

![MomentForge](assets/branding/Logo%20MomentForge.png)

**MomentForge** — niezależna, lokalna aplikacja desktopowa dla Windows (Rust) do nagrywania, klipowania, odtwarzania, edycji i eksportu multimediów. Wielościeżkowy dźwięk bez SteelSeries Sonar, niedestrukcyjna edycja, kontrola rozmiaru plików, brak konta, telemetrii i chmury.

> Logo ma przezroczyste tło, a napis „Moment” jest biały — poprawnie wyświetla się na ciemnym tle ([BRANDING.md](docs/BRANDING.md)).

## Stan projektu (2026-11-30)

**Faza 00 — Project Foundation: zamknięta (zatwierdzona przez koordynatora, 2026-11-30). Faza 01 — Technical Proof of Concept: w toku; wykonano wyłącznie P01-0** (toolchain Rust, measurement harness, Quality Gate v1; oczekuje na przegląd). **Kod aplikacji MomentForge nie istnieje**; w `poc/` jest wyłącznie kod eksperymentalny (narzędzia pomiarowe). Stan faktyczny: [docs/PROJECT_STATE.md](docs/PROJECT_STATE.md).

## Nawigacja po dokumentacji

| Chcę… | Dokument |
|---|---|
| zrozumieć cel i zasady | [PROJECT_VISION](docs/PROJECT_VISION.md) |
| zobaczyć wymagania | [REQUIREMENTS](docs/REQUIREMENTS.md) |
| poznać architekturę (koncepcja wstępna) | [ARCHITECTURE](docs/ARCHITECTURE.md) |
| zobaczyć plan faz | [ROADMAP](docs/ROADMAP.md) |
| wznowić pracę | [HANDOFF](docs/HANDOFF.md), [PROJECT_STATE](docs/PROJECT_STATE.md) |
| sprawdzić bramki jakości | [QUALITY_GATES](docs/QUALITY_GATES.md) |
| ryzyka i ograniczenia | [KNOWN_ISSUES](docs/KNOWN_ISSUES.md) |
| wyniki analiz technologii | [RESEARCH](docs/RESEARCH.md) |
| środowisko deweloperskie | [ENVIRONMENT](docs/ENVIRONMENT.md) |
| wydajność i testy | [PERFORMANCE](docs/PERFORMANCE.md), [TESTING](docs/TESTING.md) |
| decyzje | [DECISIONS](docs/DECISIONS.md), [ADR](docs/adr/README.md) |
| zasady pracy agentów | [CLAUDE.md](CLAUDE.md), [AGENTS.md](AGENTS.md) |

## Bramki jakości

```powershell
. .\scripts\env.ps1                              # tylko bieżąca sesja: dodaje %USERPROFILE%\.cargo\bin do PATH (PATH systemu nie jest zmieniany)
pwsh -File scripts/quality.ps1                   # szybka bramka kodu + dokumentacji (tryb quick); kod 0 = PASS
pwsh -File scripts/quality.ps1 -Mode full        # + baseline historyczny, build/testy release, narzędzia łańcucha dostaw
pwsh -File scripts/check-docs.ps1 -Mode All      # same bramki dokumentacyjne (historyczna + aktualna)
pwsh -File scripts/quality.ps1 -Mode measure     # DŁUGIE pomiary harnessu (ok. 33 min), jawnie wywoływane
```

Szczegóły i statusy: [QUALITY_GATES.md](docs/QUALITY_GATES.md). Kod w `poc/` jest **eksperymentalny** (P01-0: test toolchaina i harness pomiarowy), nie jest aplikacją MomentForge.

## Zasady

Stabilność ponad liczbą funkcji · wydajność z pomiarów · przewidywalne zasoby · niedestrukcyjna edycja · prywatność domyślnie · brak ukrywania błędów. Pełna lista: [PROJECT_VISION §4](docs/PROJECT_VISION.md#4-zasady-nienaruszalne-nadrzędne-wobec-tempa-implementacji).

## Licencja

Licencja aplikacji **nie została jeszcze ustalona** (decyzja właściciela, [ADR 0003](docs/adr/0003-licensing-policy.md)). Do tego czasu wszelkie prawa zastrzeżone.
