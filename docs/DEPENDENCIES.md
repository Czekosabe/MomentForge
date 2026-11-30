# DEPENDENCIES — rejestr zależności zewnętrznych

Źródło prawdy dla zależności (crate'y Rust, biblioteki natywne, narzędzia wbudowane w proces budowania). Polityka licencji: [adr/0003-licensing-policy.md](adr/0003-licensing-policy.md). Inwentarz `unsafe`/FFI: [UNSAFE_INVENTORY.md](UNSAFE_INVENTORY.md).

## Zasady (obowiązują od pierwszego kodu)

Każda zależność **musi** mieć wpis z: (1) uzasadnieniem użycia, (2) zweryfikowaną wersją (z `Cargo.lock`, nie z pamięci), (3) licencją (z metadanych crate'a — `cargo metadata`/`Cargo.toml` pobranego pakietu), (4) zakresem odpowiedzialności (które crate'y workspace jej używają i do czego), (5) uwagami (`unsafe`, FFI, dodatkowe zależności przechodnie, plan wymiany). Zależność bez wpisu = naruszenie bramki (kontrola wykonywana przez `scripts/quality.ps1`, gdy istnieje kod).

Zasada ograniczania: minimalna liczba zależności; żadnych frameworków UI, bindingów FFmpeg, GStreamer ani dużych bibliotek multimedialnych bez zatwierdzonego zadania.

## Stan na koniec Phase 00 (przed jakimkolwiek kodem)

Brak zależności — repozytorium nie zawiera kodu Rust. Wpisy pojawią się wraz z P01-0.

## Narzędzia zewnętrzne (nie są zależnościami kodu)

| Narzędzie | Rola | Licencja / uwagi |
|---|---|---|
| FFmpeg 8.1 (Gyan „full”, lokalnie) | referencja testowa i narzędzie deweloperskie | build GPL — **nie dystrybuować, nie wkładać do repo** (ADR 0003) |
