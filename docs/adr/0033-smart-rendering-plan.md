# ADR 0033 — Inteligentne renderowanie: tylko plan (D-078)

Status: **PROPONOWANY — NIE zaimplementowany** (Task 014 wymagał wyłącznie dokumentacji). Data: 2026-12-03.

## Idea

Zapis dokładny, który **kopiuje pakiety** wewnątrz zakresu i **koduje ponownie tylko krawędzie**: od wybranego początku do najbliższej następnej klatki kluczowej oraz od ostatniej klatki kluczowej przed końcem do wybranego końca. Środek zostaje bit w bit; ponownie kodowane jest zwykle < 2 s na zakres.

## Warunki, bez których nie wolno tego włączyć

1. **Zgodność strumienia:** krawędzie kodowane ponownie muszą mieć te same parametry (profil, poziom, rozdzielczość, `sps/pps`, liczba klatek odniesienia, bufor VBV) co środek kopiowany — inaczej odtwarzacze gubią się na styku. Enkoder sprzętowy zwykle **nie** odtworzy parametrów oryginału (np. wbudowany koder GG/NVENC innego sterownika) → wymagane wykrywanie niezgodności i **cofnięcie do pełnego zapisu dokładnego** z komunikatem.
2. **GOP otwarty / B-klatki / VFR:** początek zakresu w GOP otwartym wymaga dekodowania klatek sprzed klatki kluczowej; granica styku musi zachować kolejność prezentacji (testy EDIT-20).
3. **Audio:** niezależne od obrazu (ADR 0030), bez zmian.
4. **Weryfikacja:** ten sam odczyt zwrotny co ADR 0030 oraz porównanie pakietów środka z źródłem (silne skróty).
5. **Interfejs:** trzeci, jawny tryb („dokładny, szybki”) z planem pokazującym, co jest kopiowane, a co kodowane; nigdy cicha zamiana.

## Kryteria przed realizacją (osobne zadanie, zgoda właściciela)

Pomiar na materiale syntetycznym i (za zgodą) kilku własnych nagraniach; kryterium odrzucenia: jakikolwiek odtwarzacz z listy docelowej (Windows Media Foundation, FFmpeg, przeglądarka) gubi klatki na styku.
