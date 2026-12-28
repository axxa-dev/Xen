# BLOOD față de Rust: unde stăm

Întrebarea: merită XEN (și apoi celelalte proiecte Rust) portat în [BLOOD](https://github.com/anomalyco/blood)? Răspunsul de mai jos vine din măsurători proprii, nu din ce spun autorii sau utilizatorii limbajului.

Data: 2026-12-23. BLOOD `0.0.19`, publicat la 11 zile după primul commit. Rust stabil 1.96.

## Verdict

**Nu portăm acum. Urmărim limbajul și măsurăm din nou.**

- Un singur câștig este major: **timpul de build**, de aproape 5 până la 9 ori mai scurt de la zero și de circa 3 ori după o linie schimbată.
- La viteza programului, la pornire, la memorie și la răspuns, BLOOD **nu** este mai bun. La fereastră, XEN în Rust a ieșit înainte la aproape tot; singura excepție este răspunsul la clic fără GPU, unde BLOOD a fost cu 0,2 ms înaintea XEN Vulkan, dar în urma XEN software.
- Mărimea totală livrată este aceeași: pe Linux, biblioteca de interfață BLOOD desenează prin `wgpu-native`, care este scrisă în Rust și se livrează separat.
- Compilatorul are defecte care dau în tăcere rezultate greșite. Unul este reprodus mai jos.

## Afirmațiile care circulă

| Se spune | Ce am măsurat | Adevărat? |
|---|---|---|
| Binar de la 200 MB la 4 MB | Aplicația noastră: 219 MB este build-ul Rust **de depanare**; optimizat are 6,7–9,1 MB. BLOOD: 1,2 MB, plus `libwgpu_native.so` de 7,7–9,3 MB | Nu. Compară depanare cu optimizat |
| Răspuns în 5 ms în loc de peste 120 ms | Primul cadru: XEN software 4–5 ms, BLOOD 115–128 ms, pe același ecran fără GPU. Cu GPU: XEN 49–57 ms, BLOOD 97–104 ms | Invers |
| Viteză de execuție „stupidă” | Același nucleu: BLOOD cu 28% mai lent decât Rust când niciunul nu verifică depășirile și de 3,3 ori mai lent cu setările implicite ale fiecăruia, pe același procesor țintă | Nu |
| Build foarte rapid | 8,8 s față de 41,5 s de la zero; 1,2 s față de 4,0 s după o linie | **Da** |
| Binare mici | Program mic: 101 KB față de 303 KB. Aplicație cu fereastră: egal, dacă numeri și biblioteca grafică | Da la unelte mici, nu la interfețe |
| Portare ușoară | Un nucleu de circa 230 de linii a trecut după o singură corectură. Un motor cere însă ferestre, GPU, fonturi, IME și accesibilitate | Parțial: am probat doar algoritmi |

## Aceeași aplicație, în ambele limbaje

Fereastra „Release checklist” din exemplele BLOOD (`pkg/ui/examples/checklist.blood`), refăcută cu `xen-kit`: titlu, bară de progres, patru comutatoare, un buton, 400×350. Instrumentul (`bench/languages/uiprobe.c`) privește fereastra din afară, la fel pentru amândouă. Mașină liniștită, AMD Ryzen AI 7 350 cu Radeon 860M. Trei serii a câte 7 porniri și 41 de clicuri; intervalul cuprinde medianele celor trei serii.

| | XEN software | XEN GL | XEN Vulkan | BLOOD (Vulkan) |
|---|---:|---:|---:|---:|
| Primul cadru, ms, cu GPU | – | 55–57 | 49–56 | 97–104 |
| Primul cadru, ms, fără GPU | **4–5** | – | 39–47 | 115–128 |
| Clic → primul pixel schimbat, ms, cu GPU | – | 1,8 | 1,5–1,7 | 6,7–8,6 |
| Clic → primul pixel schimbat, ms, fără GPU | **0,6** | – | 1,7–1,8 | 1,5 |
| RAM, vârf, MB, cu GPU | – | 81 | 62 | 88–90 |
| RAM, vârf, MB, fără GPU | **10–11** | – | 92 | 148–149 |
| Memorie anonimă (heap și stive), MB | **1,5** | 20 | 8–10 | 22–23 cu GPU, 48 fără |
| Memorie GPU, MB | 0 | 39 | 158–162 | 208 |
| Fire de execuție | **1** | 10 | 7 cu GPU, 37 fără | 14 cu GPU, 70 fără |
| CPU în repaus, 3 s | 0 | 0 | 0 | 0–10 ms |
| CPU pentru 41 de clicuri, cu GPU | – | 40–50 ms | 20–40 ms | 670–700 ms |

De citit cu grijă:

- Comutatorul BLOOD este animat, cel din XEN sare direct la capăt. CPU-ul la clicuri compară deci și animația, iar latența BLOOD poate cuprinde un prim pas prea mic ca să se vadă.
- „Fără GPU” înseamnă că Vulkan este calculat de procesor. BLOOD nu are pe Linux un mod software propriu; XEN are, și de acolo vin cei 5 ms și 10 MB.
- Memoria GPU de 158 MB a XEN era rezervată degeaba, nu folosită. Comparația ne-a arătat-o. Codul cere acum blocuri mici: pe altă mașină, aceeași fereastră a coborât de la 168 la 36–40 MB, cu același RAM. Tabelul arată starea dinainte.

## Build

| | Rust | BLOOD |
|---|---:|---:|
| Aplicația, optimizat, de la zero | 41,5 s (75,6 s cu LTO) | **8,8 s** |
| Aplicația, optimizat, o linie schimbată | 4,0 s (41,5 s cu LTO) | **1,2 s** |
| Aplicația, dezvoltare, o linie schimbată | 3,1 s | **0,8 s** |
| Spațiu folosit la build | 3,5 GB, șapte build-uri în patru profiluri | 0,7 GB |

BLOOD vine cu biblioteca standard și cu `wgpu-native` gata compilate; Rust le compilează pe ale lui din surse, `wgpu` inclus. Pentru cel care așteaptă, diferența este reală oricum. O aplicație mare din depozitul lor (SQLite rescris, 196.000 de linii) nu s-a terminat în 13 minute pe o mașină foarte încărcată; nu trag o concluzie din asta.

## Viteza nucleului

Munca pe pixel a rasterului nostru, scrisă la fel în ambele: compunere, dreptunghiuri rotunjite și glife, umbră, estompare. Suma de control a pixelilor este identică în toate variantele. Cel mai bun timp din trei rulări, µs, pe aceeași mașină:

| | Compunere | Pictare | Umbră | Estompare | Cicluri, total |
|---|---:|---:|---:|---:|---:|
| Rust, `x86-64` (implicit) | 1,6 | 195 | 2.199 | 6.553 | 3.110 M |
| Rust, `haswell` | 1,6 | 161 | 1.048 | 3.459 | **1.601 M** |
| Rust, `haswell`, cu verificarea depășirilor | 1,6 | 189 | 3.366 | 11.507 | 4.806 M |
| BLOOD, implicit | 1,8 | 220 | 3.575 | 13.536 | 5.264 M |
| BLOOD, `@overflow(wrap)` | 1,6 | 217 | 1.437 | 3.460 | 2.049 M |

BLOOD compilează implicit pentru procesoare din 2013 încoace, Rust pentru orice x86-64. O comparație făcută fără să observi asta îl arată mai rapid decât este. Partea bună: aceeași alegere este la îndemâna oricărei aplicații Rust, cu `-C target-cpu=x86-64-v3`, și aici înjumătățește ciclurile.

Un program gol, de la pornire la ieșire: 0,26 ms BLOOD, 0,39 ms Rust.

## Ce ar pierde XEN

| Are nevoie | În BLOOD azi |
|---|---|
| Windows | „Experimental”. Un issue deschis spune că nu se poate face un executabil de tip fereastră, altul că programele cer `VCRUNTIME140.dll` |
| Android | Se compilează (probat: 113 KB). Interfața lor nu spune nimic cititoarelor de ecran, după un issue deschis |
| macOS | Numai Apple Silicon. Compilarea spre Intel a eșuat la probă |
| Linux pe procesoare mai vechi de 2013 | Numai cu o setare aparte |
| GPU, text | `wgpu`, HarfBuzz și FreeType prin C. Azi avem toate acestea în Rust, sigur |
| Stabilitate | Declarat pre-alpha: „no back-compat before 1.0”. Ramura lor de dezvoltare nu s-a compilat cu versiunea publicată |
| Consumatori | Peersus și Athena sunt în Rust. Un XEN în BLOOD nu le mai poate fi bibliotecă obișnuită |

### Defectul reprodus

    fn grow(mut v: Vec<u64>) -> u64 { v.push(9); v.len() }
    fn pair(v: Vec<u64>, n: u64) -> u64 { v.len() * 10 + n }
    let v: Vec<u64> = [1, 2, 3]
    pair(v, grow(mut v))     // 44: primul argument este citit după ce al doilea l-a schimbat

Nicio eroare și niciun avertisment. Notele versiunii îl recunosc. Rust refuză același program la compilare. Depozitul avea la data probei 785 de issue-uri deschise, dintre care 437 marcate ca defecte; 14 pomenesc cuvântul „miscompile”.

## Ce ar aduce BLOOD, dacă se maturizează

1. Un ciclu de lucru mai scurt: circa o secundă de la salvare la program pornit.
2. Unelte mici fără fereastră, de circa trei ori mai mici pe disc.
3. Verificarea depășirilor pornită implicit, la un cost apropiat de al Rust-ului cu aceeași verificare (cu 10% mai mult).

## Când reluăm

Măsurăm din nou când sunt adevărate toate:

- versiune cu promisiune de compatibilitate;
- defectul de mai sus reparat și fără alte rezultate greșite în tăcere deschise;
- Windows și Android susținute, nu experimentale;
- la nucleu, cel puțin egal cu Rust în aceleași condiții.

Între timp, un proiect mic și izolat, o unealtă de linie de comandă, este locul potrivit pentru a învăța limbajul fără risc. Lista de pași pentru un port, în BLOOD sau Zig, este în `docs/todo/blood-zig.md`.

## Cum se repetă

    bench/languages/run.sh kernel <calea spre blood>
    bench/languages/run.sh window gpu xen 332 110 -- <checklist> vulkan

Pentru aplicația lor: `blood build ui.checklist.main --release` din sursele etichetei `v0.0.19`, cu `wgpu-native` v29, apoi `window gpu blood 340 120 -- <program>`.

Nemăsurat: consumul de energie, sesiuni lungi, texte mari, Windows, macOS și Android în execuție, un ecran real în locul celui privat.
