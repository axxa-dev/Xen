# XEN: contract

XEN este un motor de interfață propriu, scris în Rust: **o scenă compusă la fiecare cadru**, desenată prin Software, OpenGL ES, Vulkan și Metal, pe desktop și Android. Nu este un fork și nu promite compatibilitate cu GPUI, Freya sau Slint. Forma lungă este în [`docs/`](docs/README.md).

**Stadiu: sursă publică și versiuni de dezvoltare, oricare poate rupe API-ul ([D-0019](docs/decisions/0019-development-stage-and-version.md), [D-0040](docs/decisions/0040-registry-development-versions.md)). Niciuna nu este o lansare susținută.**

## Identitate

1. **Starea aparține aplicației.** Motorul nu păstrează un arbore de widgeturi, un VDOM sau un graf reactiv global și nu are un limbaj al lui.
2. **Cadrul este o funcție de stare.** `Render::render` compune o scenă: primitive și harta a ce se poate face unde. Aceeași scenă ajunge la toate backendurile.
3. **Reutilizarea se face sub scenă:** pregătire incrementală, atlas, regiuni modificate, vârsta bufferului. Niciodată prin memorarea interfeței deasupra ei.
4. **Identitatea este o valoare** a aplicației (`Copy + Eq`), aceeași între cadre și la reordonare. Nu este pointer, indice sau loc într-un arbore.
5. **Evenimentele sunt derivate, nu stocate.** Un singur traseu: intrare → gest → țintă → `(țintă, eveniment)` → stare → cadru.

## Straturi

| Strat | Pachet | Are voie | Nu are voie |
|---|---|---|---|
| Semantică | `xen-scene` (`core/`) | Geometrie, primitive, elemente, identitate, evenimente, tranziții, layout | Dependențe, ferestre, GPU, fișiere, ceas global, tipuri de platformă |
| Desen | `xen-draw` (`draw/`) | Textul (fețe, shaping, măsurare, etichete, conturul unei linii) și o pânză pentru procesor ([D-0043](docs/decisions/0043-drawing-below-the-host.md)) | Ferestre, GPU, intrare, tipuri de platformă |
| Motor | `xen-ui` (rădăcina) | Gazda, intrarea, rasterul scenei, backendurile, metodele de scriere. Reexportă textul din `xen-draw` | O variantă pentru un consumator |
| Platformă | `xen-android-ime`, `xen-wayland-handle`, `xen-x11-handle`, `xen-win32`, `xen-appkit` | Apelurile `unsafe` cerute de un sistem, traduse în mesaje simple ([D-0041](docs/decisions/0041-native-hosts.md)) | Logică de motor, politici, desen. Nu sunt API pentru aplicații |
| Componente | `xen-kit` (`kit/`) | Orice se compune din API-ul public | Interiorul motorului, care nu depinde niciodată de el |
| Extensii | `extensions/*` (`xen-terminal`, `xen-vector`, `xen-meter`, `xen-reach`, `xen-fonts`, `xen-lend`), orice alt crate | API-ul public și cele patru porturi ([D-0024](docs/decisions/0024-extensions-are-packages.md)): element, resursă, companion (`Extension<A>`), ieșire (`Outlet<A>`) | Interiorul motorului. Motorul și kitul nu depind de niciuna |
| Produse | În afara depozitului | Orice | O variantă de motor pentru ele |

Ce se abate azi de la tabel stă în [`docs/roadmap/`](docs/roadmap/README.md), cu termen. Lista nu crește.

## Reguli tari

- **Niciun produs** nu este cunoscut de scenă, de motor sau de kit. O componentă se compune din primitive publice. Dacă un consumator nu poate spune ceva așa, lipsește o primitivă, nu o variantă pentru el.
- **Fără `unsafe` în motor.** `#![forbid(unsafe_code)]` rămâne în `xen-scene`, `xen-draw`, `xen-ui`, `xen-kit` și în fiecare extensie. Ce înseamnă mesajele unui crate de platformă se spune în cod sigur, în `src/host/`.
- **Un mecanism și o valoare implicită.** Oamenii și proiectele diferă. Durate, praguri, mărimi, culori, prezentarea, urmarea unei apăsări: nimic nu este fix în motor sau în kit, aplicația înlocuiește oricare printr-o opțiune, un câmp de aspect sau un cârlig (`Gestures`, `ScrollPhysics`, `WindowOptions`, `Theme`, `motion::Timing`). Nu se scriu căi și nume de fonturi. O constantă pe care nu o poate schimba nimeni o scoți la suprafață sau o treci în `docs/user/handoff.md`.
- **Un backend cerut pe nume** și indisponibil este o eroare.
- **Extins prin pachete.** O bibliotecă nouă stă pe API-ul public și pe porturi (`python3 tools/new-extension.py`, [ghid](docs/user/extensions.md)), iar motorul nu se schimbă pentru ea. Dacă nu se poate scrie așa, lipsește un port sau o primitivă generală.
- **Măsurat separat:** compoziția, pregătirea, rasterul, prezentarea, repausul. Nimic nu se extrapolează de la procesor la GPU, de la emulator la telefon, de la debug la release. O optimizare fără cifră înainte și după nu se declară.
- **Niciun cod străin fără acte:** revizie, licență și modificări în `NOTICE`. Freya, Slint și Makepad se citesc pentru proiectare și nu se copiază; licența Slint o interzice.

## Componente și evenimente

- Atomul este `Element`: o valoare consumată în cadrul ei, care pictează și declară ce se poate face cu ea. O componentă este o funcție sau o structură care compune elemente și împrumută starea aplicației cât ține cadrul.
- Evenimentele au nume fără dispozitiv: `press`, `scroll`, `swipe`, `drag`, `key`, `input`, `focus`, declarate ca `on_<eveniment>`. Nimic nu se propagă printr-un arbore: pentru fiecare fel câștigă ținta cea mai de sus care l-a declarat, în ordinea inversă a pictării și în interiorul decupajului. Sensul exact este în [`docs/semantics.md`](docs/semantics.md).
- Un eveniment propriu al unei componente nu cere registru: `FnMut(Payload) -> Acțiune` la compunere, o funcție pură `read(&Event, …) -> Option<Payload>` la intrare.
- Componentele se leagă la vedere: un înveliș, o identitate comună, stare împrumutată.
- Un control spune ce este: `scene.describe`, cu rol, nume și valoare ([D-0015](docs/decisions/0015-described-regions-and-accessibility.md)). Numele este textul pictat; unul fără text primește un nume. Ce scrie într-un câmp de text nu ajunge niciodată acolo.
- O componentă oferă aspectul din temă, apoi sloturi de conținut, apoi o formă goală în care păstrează ținta, starea, descrierea și blocarea, iar apelantul deține pixelii ([D-0016](docs/decisions/0016-kit-surface-after-consumer-review.md)). Nu se face un stil nou pentru un consumator.
- Un comportament, o componentă; variațiile sunt opțiuni ([D-0028](docs/decisions/0028-motion-styles.md)). Ce se face, cum se mișcă (`xen_kit::motion`) și cât de repede se aleg separat. O mișcare nouă intră în biblioteca aceea.
- O componentă care arată o poziție a aplicației o citește și o scrie pe aceea și nu ține una a ei ([D-0038](docs/decisions/0038-scrollbar.md)).

## Performanță

- Costul unui cadru urmează ce s-a schimbat și ce se vede, nu mărimea aplicației.
- În regim stabil un cadru nu alocă nimic.
- Mișcarea depinde de timp, nu de cadre; cea redusă ajunge direct la capăt.
- Un cadru care nu a schimbat niciun pixel poate păstra ultima prezentare numai unde gazda deosebește cererea ei de a sistemului ([D-0039](docs/decisions/0039-presentation-reuse.md)); ce cere sistemul se prezintă întotdeauna. Altă platformă cere dovada din `bench/repaint.py`, sau echivalentul ei, pe fiecare backend.

## Cum se schimbă

- În ordinea: decizie sau contract, test de comportament, cod, consumatori, documente.
- Ce face un om într-o aplicație sau componentă se testează prin `xen::Headless` ([D-0014](docs/decisions/0014-headless-host.md)), nu apelând `Render::event`: acela ocolește exact ce garantează gazda.
- Ce se vede se privește în programul real, pe fiecare backend atins. O schimbare în gazdă se încearcă și cu suprafața refăcută, suspendată și reluată; una în prezentare sau invalidare, cu `bench/repaint.py`. Spune ce nu ai încercat: Windows, ARM64, un telefon adevărat.
- O schimbare de API public se încearcă pe o copie a lui `../Peersus` și a lui `../Athena`, cu `[patch.crates-io]` spre sursele de aici, niciodată în depozitul lor. Are un rând în `docs/changes.json` și o notă în `docs/user/migrations/` dacă cere ceva de la un consumator. Numele vechi iese în aceeași schimbare.
- README-ul kitului sau al unei extensii se schimbă odată cu ea. O decizie nouă are rândul ei în [`docs/README.md`](docs/README.md).
- Nimic nu se adaugă pentru mai târziu și nu există două căi spre același lucru.

## Comenzi

| Ce | Comanda |
|---|---|
| Poarta | `sh tools/gate.sh`; `--demo` desenează galeria pe fiecare backend, `--probes` trimite intrare reală. [Ce rulează](docs/development.md#delivery-gate) |
| Versiunea, scrisă o singură dată | `python3 tools/version.py N` |
| Lista schimbărilor, din `docs/changes.json` | `python3 tools/release-notes.py --changelog` |
| Ce s-ar împinge, apoi împingerea | `python3 tools/deploy.py dev`, apoi cu `--publish`. Pe server `main` este [un singur commit](docs/development.md#publishing-a-snapshot) |
| O lansare de dezvoltare | Numai CI, `release.yml`: eticheta `v0.1.0-dev.N` și fiecare pachet pe crates.io. `0.1.0` nu se publică în acest stadiu |

## Capcane

- **Fișierele pentru GitHub stau în `.github/`;** aceleași nume din rădăcină sunt legături spre ele. Editează fișierul: un instrument care scrie prin legătură, redenumind, lasă o copie. Legăturile din ele pornesc din `.github/`. `.github/README.md` este și README-ul lui `xen-ui`, iar `.github/CHANGELOG.md` este generat.
- **`docs/todo/` nu este plan.** Acolo sunt dorințele altor proiecte. Planul este `docs/roadmap/`.
- **Jurnalul, `docs/enginering-log.md`, nu este în git,** intenționat. Nu îl adăuga niciodată.
- `WATCHDOG.yml` numește advisorii. Ei semnalează și nu schimbă nimic.

<!-- common to all projects: changed in site-kit/agents/common.md, copied by kit.js -->
## În toate proiectele proprietarului

1. **Ce există este adevărul.** Unde fișierul acesta și codul spun altceva, codul are dreptate, iar fișierul se corectează în aceeași schimbare. Versiunile, datele, numerele și stările stau unde sunt ținute, nu aici.
2. **Numai la cuvântul proprietarului** se face commit, push, lansare, deploy sau publicare, ori se schimbă alt proiect. Fiecare se cere separat.
3. **Agnostic.** Nucleul nu numește niciun plugin, furnizor sau produs. Ce îi trebuie unuia este o capabilitate pe care o poate folosi oricare altul. Ce ar putea vrea altfel un om este o setare cu o valoare implicită, și fiecare setare are un efect.
4. **Nimic nu se simulează.** Ce s-a cerut pe nume se dă, sau se refuză cu motivul; nu se înlocuiește pe tăcute. Ce nu poate merge undeva spune asta acolo.
5. **În repaus nu rulează nimic.** Lucrul pornește de la un eveniment sau de la un singur termen, nu dintr-o întrebare repetată.
6. **Numai cifre măsurate,** cu locul în care au fost măsurate. Un buget se numește buget.
7. **Un secret rămâne unde este păstrat:** nu ajunge în jurnal, eroare, diagnostic, clipboard, argument sau test. Numele, adresa și mașina unui om real nu stau într-un depozit.
8. **Un program testat nu atinge ce este al omului:** fișiere, setări, chei, desktopul, programul care îi rulează. Are foldere de unică folosință în `target/` și un desktop izolat (`scripts/places`); pe telefon (NX) este alt pachet, în profilul de lucru al agenților, pe un ecran virtual, cu al lui stins. Herdr, în care rulează toți agenții, nu se oprește, nu se mută, nu se înlocuiește, iar socketurile lui nu se ating.
9. **Făcut o singură dată.** Ce îi trebuie unei interfețe se face în Xen, pentru toți: scrie ce vrea să facă un om, sau un test care pică, în `~/Projects/Xen/docs/todo/`. Nu se repară și nu se ocolește în altă parte. Pachetele Xen au toate aceeași versiune exactă și se mută împreună, după notele din `docs/user/migrations/` de acolo. Codul și scripturile comune se schimbă în `~/Projects/site-kit`; proiectele au copii.
10. **O singură versiune a unei biblioteci.** Dependențele se declară o dată, în `Cargo.toml` din rădăcină. `cargo common` oprește un build cu o versiune mai veche decât a altui proiect; `cargo common update` o aduce pe cea nouă. Verificarea nu se oprește.
11. **`unsafe`** stă numai în crate-uri mici, fiecare pentru o platformă, cu motivul la fiecare bloc.
12. **Scris în aceeași zi:** o regulă care leagă mai mult de un fișier, în `docs/decisions/NNNN-nume.md` (o schimbare împotriva uneia începe prin a o schimba pe ea, și numai proprietarul face una `Accepted`); ce s-a întâmplat, și ce n-a mers, în jurnal, ca `E-NNN`. `VERIFIED` înseamnă văzut prin intrarea reală. Un pas pe care îl vede un om îl închide proprietarul.
13. **Limba.** Codul și documentele sunt în engleză, fișierul acesta în română. `docs/todo/` și `docs/user/` pot fi în română.
<!-- /common -->
