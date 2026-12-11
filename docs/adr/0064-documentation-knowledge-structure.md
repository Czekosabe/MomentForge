# ADR 0064 — Struktura wiedzy projektu: krótkie dokumenty startowe, dosłowne archiwum, kontrola integralności (D-232, D-237)

Status: **PRZYJĘTY** (koordynator, 2026-12-11, D-238: akceptacja checkpointu Documentation Consolidation, commit `cb778466a3f1`) **w zakresie faktycznie wdrożonej organizacji wiedzy i zachowania obowiązujących reguł**, łącznie z regułami archiwizacji i D-237. Treść tego ADR sprawdzona w Task 033 z wdrożeniem (manifest: 5 dokumentów i 6 plików wierszy, 154 wiersze; kontrole DOC-10 A1–A5, I1 z kontrolą duplikatów i luk numeracji D/L, G1; DI-1…DI-16, N6A) — zgodna. Przekroczenie rozmiarów dokumentów startowych zaakceptowane (L-244); L-245, L-247, L-248 pozostają udokumentowanymi ograniczeniami. Kolejnej reorganizacji dokumentacji nie rozpoczyna się bez osobnego polecenia.

## Kontekst

Zestaw dokumentów czytanych obowiązkowo na starcie sesji urósł do ≈ 271 KB (`CLAUDE.md` 23 KB, `AGENTS.md` 22 KB, `PROJECT_STATE.md` 78 KB, `HANDOFF.md` 85 KB, `ROADMAP.md` 31 KB, `QUALITY_GATES.md` 32 KB). Bieżący status był powielany w pięciu miejscach (akapit publikacji w `CLAUDE.md`, wiersze stanu `PROJECT_STATE`, „Gdzie jesteśmy” w `HANDOFF`, wpisy „Stan (Task NNN)” w `ROADMAP`, notatki w `REQUIREMENTS`), a część zdań była nieaktualna (np. sekcja „Faza” i „Blokery” w `PROJECT_STATE` z czasów Task 017/P01-D). Rejestry `DECISIONS.md` (141 KB) i `KNOWN_ISSUES.md` (216 KB) mieszały wpisy bieżące i historyczne. Kontrole dokumentacji wykrywały zerwane odnośniki i niezdefiniowane identyfikatory, ale nie wykrywały usunięcia nieprzywoływanej decyzji ani usunięcia obowiązkowego zabezpieczenia z instrukcji.

## Decyzja

1. **Jedno źródło bieżącego stanu:** `docs/PROJECT_STATE.md` (checkpoint, komponenty, autoryzacje i ograniczenia, bramki, następny krok). Pozostałe dokumenty odsyłają. Stan aktualizuje się przez zastępowanie zdań, historia trafia do raportów faz i archiwum.
2. **Krótkie dokumenty startowe:** `CLAUDE.md` (protokoły, twarde reguły, polityka właściciela, zakres autoryzacji, skrót zasad publikacji), `AGENTS.md` (role, mapa źródeł prawdy, **tabela obowiązkowego odczytu przed operacją §2a**, standardy, bezpieczeństwo, PowerShell, kod, definicja zrobione, procedury), `HANDOFF.md` (wzór lekkiego punktu kontrolnego: decyzje aktywne, odrzucone podejścia, blokery, otwarte kroki z oznaczeniem pochodzenia), `ROADMAP.md` (fazy przyszłe i bieżąca, zakończone jedną linią).
3. **Procedury na żądanie, ale z obowiązkiem odczytu:** szczegóły publikacji i dowodów przeniesione **dosłownie** do `docs/procedures/PUBLICATION.md` i `EVIDENCE.md`; tabela §2a wiąże każdą ryzykowną operację (commit/push, pomiar, zamrożenie, przechwytywanie, `unsafe`, zmiana bramek, edycja archiwum) z dokumentem, który trzeba przeczytać przed nią. Skrót najważniejszych zakazów pozostaje w `CLAUDE.md`.
4. **Archiwum dosłowne** w `docs/archive/`: pełne kopie pięciu dokumentów startowych z commita `17e7e35` oraz dosłowne wiersze rejestrów; w rejestrze zostaje wiersz indeksu z tym samym ID i odnośnikiem. Pełna treść zostaje w rejestrze dla decyzji przywołanych w zasadach startowych, o statusie innym niż ostateczny (otwarte, rekomendowane, proponowane, „do przeglądu”, „podjęta w fazie”, z propozycją do decyzji) i od D-219 oraz dla każdego ograniczenia bez jednoznacznego statusu zamknięcia (ograniczenie otwarte nigdy nie jest skracane do indeksu).
5. **Kontrola DOC-10** (`scripts/mf-docs-integrity.ps1`, w `check-docs.ps1` trybu Current): skróty SHA-256 archiwum (pliki i wiersze), indeks każdego zarchiwizowanego ID, pełny zbiór identyfikatorów D/L/R sprzed migracji, brak duplikatów i luk w numeracji D/L, obecność obowiązkowych zabezpieczeń (lista w skrypcie; wiersze tabeli §2a sprawdzane pojedynczo w obrębie sekcji), skrót całych plików wierszy archiwum, ścieżki manifestu wyłącznie w `docs/archive/`, każdy wiersz indeksu ma wpis w manifeście (A5). Przypadki negatywne DI-1…DI-16 (w pamięci) i N6A (end-to-end przez Q-01) w `test-gates.ps1`; dowód mutacyjny w raporcie checkpointu. Ograniczenie: manifest nie jest kotwiczony w historii Git (L-248).
6. **D-237:** DOC-03 nie sprawdza odnośników wewnątrz plików dosłownych wymienionych w `manifest.files` (cały plik objęty skrótem, ścieżka w `docs/archive/`) (ich odnośniki względne wskazują pierwotne położenie); chroni je DOC-10. Bez manifestu nie ma wyłączenia.

## Konsekwencje

- Mniejszy obowiązkowy kontekst startowy (rozmiary w raporcie checkpointu; oszczędności tokenów **nie zmierzono**).
- Historia jest pełna, ale dostępna na żądanie; podsumowanie lub wiersz indeksu nigdy nie zastępuje treści źródłowej.
- Zmiana obowiązkowego zabezpieczenia wymaga świadomej zmiany listy w `mf-docs-integrity.ps1` (widocznej w przeglądzie).
- Wiersze indeksu są skrótami tekstu (bez formatowania); przy wątpliwości obowiązuje wiersz dosłowny.
- Odwołania tekstowe starszych raportów do `AGENTS.md §4b…§4f` rozwiązuje tabela przekierowań w `AGENTS.md §2a`.

## Inspiracje (koncepcje własnymi słowami; wersje i licencje: [EXTERNAL_INSPIRATIONS](../research/EXTERNAL_INSPIRATIONS.md))

Karpathy „LLM Wiki” (trwałe źródła, krótki indeks, szczegóły na żądanie, przegląd sprzeczności), gstack `context-save` (lekki punkt kontrolny z rejestrem odrzuconych podejść), pstack `no-prose`/`correct` (reguły egzekwowane kontrolą zamiast prozy; krótkie pliki zawsze ładowane).

## Odrzucone alternatywy

- Wyłączenie całego `docs/archive/` z DOC-03 — za szerokie (każdy nowy plik w archiwum uniknąłby kontroli).
- Przeniesienie definicji ID do archiwum i rozszerzenie DOC-08 o pliki archiwum — zbędne; wiersz indeksu pozostaje definicją, więc DOC-08 i kontrola D-109 w `check-publication.ps1` działają bez zmian.
- Automatyczna klasyfikacja wszystkich ograniczeń po słowach statusu — ryzyko ukrycia otwartego warunku; archiwizowane są tylko jednoznacznie zamknięte.
- Baza wektorowa, Obsidian, MCP — poza zakresem i niepotrzebne przy obecnej skali.
