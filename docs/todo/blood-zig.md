# Un XEN în BLOOD sau în Zig

Stare: **amânat**. Pentru BLOOD există măsurători și un verdict în `docs/user/blood-benchmark.md`. Pentru Zig nu s-a măsurat nimic încă.

Nu este un plan și nu obligă. Dacă se începe, contractul din `AGENTS.md` și o decizie nouă în `docs/decisions/` vin înaintea codului.

## Înainte de orice linie

- [ ] BLOOD: condițiile din „Când reluăm” sunt îndeplinite.
- [ ] Zig: nucleul din `bench/languages/` scris și în Zig, cu aceeași sumă de control, plus aplicația „Release checklist”. Aceleași coloane ca în raport.
- [ ] Răspuns la întrebarea de fond: ce câștigă Peersus și Athena, care sunt în Rust?

## Ordinea care riscă cel mai puțin

1. `core/` (scena): geometrie, primitive, identitate, evenimente. Nu are dependențe, deci arată cel mai repede dacă limbajul ne poate exprima contractul.
2. Rasterul software. Testul de acceptare există deja: aceiași pixeli ca implementarea în Rust, pe aceleași scene.
3. Textul. Fie HarfBuzz și FreeType prin C, fie un port propriu; prima cale renunță la „fără `unsafe`”.
4. O singură gazdă, Wayland, cu backendul software.
5. GPU, apoi celelalte gazde.

După fiecare pas se oprește și se măsoară. Dacă un pas nu câștigă nimic, următorul nu se face.

## De verificat în mod special

| | BLOOD | Zig |
|---|---|---|
| Siguranța memoriei | Verificată la compilare; are defecte cunoscute | Nu este verificată la compilare: regula `forbid(unsafe_code)` nu are echivalent |
| Android, Windows | Compilare încrucișată parțială | De verificat |
| Schimbări între versiuni | Pre-alpha | Înainte de 1.0 |
| GPU | `wgpu-native` prin C | De ales |

## Site

Varianta „Rust / BLOOD” a site-ului, cu tema roșie și sângele care curge peste elemente la schimbare, se face odată cu un port care chiar există. Până atunci site-ul ar promite ceva ce nu avem.
