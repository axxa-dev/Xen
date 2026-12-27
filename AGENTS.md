# Contractul XEN

XEN este un motor de interfață propriu, scris în Rust: **scenă compusă pe cadru**, redată prin Software, OpenGL ES, Vulkan și Metal, pe desktop și Android. Nu este un fork întreținut prin patch-uri și nu promite compatibilitate cu GPUI, Freya sau Slint. Acest fișier este contractul de lucru; detaliile stau în `docs/` (index: `docs/README.md`). La conflict între documente și cod, codul și testele descriu starea reală, iar documentul se corectează în aceeași schimbare.

## Identitate

1. **Starea aparține aplicației.** Motorul nu păstrează un arbore de widgeturi, un VDOM, un graf reactiv global sau un limbaj propriu.
2. **Cadrul este o funcție de stare.** `Render::render` compune o scenă logică: primitive și harta de interacțiuni. Aceeași scenă ajunge la toate backendurile.
3. **Reutilizarea se face sub scenă**: pregătire incrementală, atlas, regiuni modificate, vârsta bufferului. Niciodată prin memorarea interfeței deasupra ei.
4. **Identitatea este o valoare** a aplicației (`Copy + Eq`), stabilă între cadre și la reordonare. Nu este pointer, indice sau poziție în arbore.
5. **Evenimentele sunt derivate, nu stocate.** Există un singur traseu: intrare → gest → țintă → `(țintă, eveniment)` → stare → cadru.

Deciziile complete, cu motive și condiții de revizuire, sunt în `docs/decisions/`. O schimbare care contrazice o decizie începe prin modificarea deciziei.

## Straturi

| Strat | Pachet | Are voie | Nu are voie |
|---|---|---|---|
| Semantică | `xen-scene` (`core/`) | geometrie, primitive, elemente, identitate, evenimente, tranziții, layout | dependențe externe, ferestre, GPU, fișiere, ceas global, tipuri de platformă |
| Desen | `xen-draw` (`draw/`) | textul (fețe, shaping, măsurare, etichete, conturul unei linii) și o pânză CPU (contururi, imagini, decupaje, transformări afine), fără fereastră (D-0043) | ferestre, GPU, intrare, tipuri de platformă, cunoștințe despre un produs |
| Motor | `xen-ui` (rădăcină) | gazdă, intrare, rasterul scenei, backenduri, IME; reexportă textul din `xen-draw` | cunoștințe despre un produs, variante pentru un consumator |
| Platformă | `xen-android-ime`, `xen-wayland-handle`, `xen-x11-handle`, `xen-win32`, `xen-appkit` | apelurile `unsafe` pe care le cere un sistem și decodarea lor în mesaje simple (D-0041) | logică de motor, politici, desen; nu sunt API pentru aplicații |
| Componente | `xen-kit` (`kit/`) | orice compoziție din API-ul public | acces la interiorul motorului; motorul nu depinde niciodată de el |
| Extensii | `extensions/*` (`xen-terminal`, `xen-vector`, `xen-meter`, `xen-reach`, `xen-fonts`, `xen-lend`), orice crate extern | API-ul public și cele patru porturi pentru extensii (D-0024): element, resursă, companion (`Extension<A>`), ieșire (`Outlet<A>`, D-0052) | acces la interiorul motorului; motorul și kitul nu depind niciodată de ele |
| Produse | în afara acestui depozit | orice | să ceară motorului variante proprii |

**HARD RULE — agnosticism.** Nucleul nu cunoaște ferestre, GPU, fișiere sau produse. Motorul nu cunoaște produse. O componentă se compune din primitive publice; dacă un consumator are nevoie de ceva ce nu se poate exprima astfel, lipsește o primitivă, nu o variantă dedicată lui.

**HARD RULE — fără `unsafe` în motor.** `#![forbid(unsafe_code)]` rămâne în `xen-scene`, `xen-draw`, `xen-ui`, `xen-kit` și în fiecare extensie din `extensions/`. Excepție: crate-uri de platformă separate și auditate, fără logică de motor și fără politici (D-0041): `android/ime`, `wayland/handle`, `x11/handle`, `win32`, `appkit`. Ele traduc ce raportează sistemul în mesaje simple; traducerea în vocabularul motorului rămâne cod sigur în `src/host/`.

**HARD RULE — backend explicit.** Un backend cerut explicit și indisponibil produce eroare. Nu se trece în tăcere la altul.

**HARD RULE — mecanism plus valoare implicită.** Fiecare utilizator și fiecare proiect este diferit, deci nimic nu se fixează în motor sau în kit. Orice politică (durată, prag, dimensiune, culoare, acoperire, mod de prezentare, comportament la apăsare) este un mecanism cu o valoare implicită pe care aplicația o înlocuiește printr-o opțiune, un câmp de aspect sau un cârlig (`Gestures`, `ScrollPhysics`, `WindowOptions`, `Theme`, `ScrollbarLook`, `motion::Timing`). Fără nume de produs, căi, nume de fonturi sau constante fără cale de schimbare. Când atingi cod cu o constantă rămasă, o scoți la suprafață sau o treci în lista din `docs/user/handoff.md`.

**HARD RULE — extensibil prin pachete.** O bibliotecă nouă se adaugă ca pachet care folosește API-ul public și porturile din D-0024, fără modificarea motorului pentru ea (`python3 tools/new-extension.py`, ghid: `docs/user/extensions.md`). Dacă o extensie nu se poate scrie așa, lipsește un port sau o primitivă generală; nu se adaugă o excepție pentru ea.

Abaterile cunoscute de la aceste reguli sunt listate în `docs/roadmap/README.md` cu termen de eliminare. Nu se adaugă abateri noi.

## Componente și evenimente

- Atomul este `Element`: o valoare consumată în cadrul curent, care pictează și își declară interacțiunile. O componentă este o funcție sau o structură care compune elemente și împrumută starea aplicației pe durata cadrului.
- Numele evenimentelor sunt neutre față de dispozitiv: `press`, `scroll`, `swipe`, `drag`, `key`, `input`, `focus`. API-ul le expune ca `on_<eveniment>`.
- Nu există propagare prin arbore. Pentru fiecare fel de eveniment câștigă ținta cea mai de sus care l-a declarat, în ordinea inversă a pictării și în interiorul decupajului.
- O componentă își definește evenimentele proprii fără registru: la compunere printr-o funcție `FnMut(Payload) -> Acțiune` apelată o dată pe element vizibil (de regulă constructorul unei variante de enum), la intrare printr-o funcție pură `read(&Event, parametri) -> Option<Payload>`.
- Legarea componentelor se face explicit: înveliș, identitate comună sau stare împrumutată. Nu există legături implicite.
- Un control spune ce este: `scene.describe` cu rol, nume și valoare (D-0015). Numele implicit este textul pictat; un control fără text primește nume explicit. Conținutul unui câmp de text nu ajunge niciodată în descriere.
- O componentă oferă, în ordine: aspectul din temă, sloturi de conținut, apoi o formă goală în care păstrează ținta, starea de interacțiune, descrierea și blocarea, iar apelantul deține pixelii (D-0016). Nu se adaugă un „stil” nou pentru un consumator.
- Un comportament are o singură componentă; variațiile aceleiași funcții sunt opțiuni, nu primitive separate (D-0028). Comportamentul (ce face o apăsare sau o tragere), mișcarea (`xen_kit::motion`: stilul cu care se mută selecția) și parametrii ei (`motion::Timing`) se aleg independent: un comutator poate folosi orice stil de mișcare, cu sau fără tragere. O mișcare nouă se adaugă în biblioteca de mișcare, nu într-o componentă.
- O componentă care arată o poziție deținută de aplicație (bara de derulare, D-0038) citește și scrie acea singură poziție; nu ține una proprie.

Semantica exactă (faze, captură, anulare, focus): `docs/semantics.md`.

## Performanță

- Costul unui cadru urmează ce s-a schimbat și ce se vede, nu mărimea aplicației.
- În repaus bucla așteaptă evenimente: zero cadre, zero temporizatoare.
- Un cadru cerut de aplicație ai cărui pixeli nu s-au schimbat poate păstra prezentarea precedentă numai acolo unde gazda deosebește sigur cererea ei de o redesenare cerută de sistem (acum: X11 și Wayland pe Linux, Windows, macOS, Android; D-0039). O redesenare cerută de sistem se prezintă întotdeauna. Extinderea la altă platformă cere dovada din `bench/repaint.py`, sau din echivalentul ei de pe acea platformă, pe fiecare backend.
- Fără alocări pe cadru în regim stabil; memoria scenei se reutilizează.
- Animația depinde de timp, nu de numărul de cadre; animația redusă ajunge direct la destinație.
- **HARD RULE — numai cifre măsurate.** Măsoară separat compoziția, pregătirea, rasterizarea, prezentarea și repausul. Nu extrapola CPU la GPU, emulator la telefon sau debug la release. O optimizare fără măsurătoare înainte și după nu se declară.

## Schimbări

- Ordinea: decizie sau contract → test de comportament → implementare → consumatori → documente.
- Dependențele comune se definesc în workspace și se țin la zi. Verificarea comună a dependențelor nu se oprește.
- Orice port sau adaptare din amonte are revizie, licență și modificări în `NOTICE`. Freya, Slint și Makepad sunt referințe de proiectare: nu se copiază cod din ele. Licența Slint nu permite preluarea de cod în acest proiect.
- O schimbare de API public se verifică și într-un consumator extern și se notează în `docs/changes.json`. Consumatorii de referință sunt `../Peersus` (toată interfața lui, pe desktop și Android) și `../Athena`; amândoi cer pachetele din registru la o versiune exactă `=0.1.0-dev.N`. Verificarea se face pe o copie temporară a consumatorului în care `[patch.crates-io]` îndreaptă fiecare pachet XEN folosit spre sursele curente, fără a modifica depozitul lui; la consumator schimbarea ajunge numai printr-o versiune de dezvoltare publicată.
- Nu se adaugă abstracții nefolosite, opțiuni speculative sau căi paralele pentru același comportament.
- **Stadiu: dezvoltare, versiunea `0.1.0-dev.N` (D-0019, D-0040).** Sursă publică, fără release susținut. Versiunea stă o singură dată în `[workspace.package]` și se schimbă numai cu `tools/version.py N`; pachetele din workspace se cer între ele exact (`=0.1.0-dev.N`). O lansare de dezvoltare este eticheta `v0.1.0-dev.N` și aceeași versiune a fiecărui pachet pe crates.io, făcută de fluxul `release.yml`, din `main`, după poartă; `0.1.0` nu se publică în acest stadiu. Oricare `N` poate rupe API-ul. Un nume vechi se scoate în aceeași schimbare care îl înlocuiește, cu notă de migrare în `docs/user/migrations/NNNN-*.md`; fără aliasuri.
- Commit, push, etichetă și lansare se fac numai la cererea explicită a proprietarului.
- Împingerea autorizată este un snapshot atomic cu copie de siguranță, ca în Peersus, făcut numai cu `python3 tools/deploy.py dev` (planul) și `--publish` (scrierea). Cât timp nu există o etichetă `vMAJOR.MINOR.PATCH`, `main` de pe server are un singur commit: unealta creează un commit rădăcină semnat cu arborele lui `HEAD`, vechiul vârf al lui `main` devine `backup/main-<sha7>`, copiile mai vechi se șterg, iar toate se scriu într-un singur `git push --atomic`, cu lease exact pe fiecare referință atinsă. Refuză dacă există modificări urmărite necomise (nu adaugă fișiere), dacă `main` s-a mutat, dacă numele copiei există pentru alt commit sau dacă există cereri de integrare deschise spre `main` (o rădăcină nouă le-ar închide definitiv); apoi verifică referințele pe server. Depozitul local și istoricul lui rămân neschimbate. Etichetele și lansările le face numai CI (`release.yml`).

## Validare

- Poarta este `sh tools/gate.sh`, pe compilatorul fixat în `rust-toolchain.toml` (CI o repetă, verifică separat versiunea minimă de Rust, auditul dependențelor, licențele și împachetarea): copiile de licență și `NOTICE` din fiecare pachet identice cu cele din rădăcină, legăturile din rădăcină spre `.github/`, `.github/CHANGELOG.md` identic cu ce generează `tools/release-notes.py --changelog` din `docs/changes.json`, format, `cargo nextest` în ambele configurații de font, doctest-uri, documentație strictă, Clippy cu avertismentele refuzate (inclusiv pentru Android), exemple release. `--demo` rulează galeria pe fiecare backend; `--probes` injectează intrare reală.
- Fiecare element public are rustdoc; `#![warn(missing_docs)]` este activ în toate pachetele.
- Interacțiunea unei aplicații sau componente se testează prin `xen::Headless` (D-0014), nu prin apeluri directe la `Render::event`: altfel testul ocolește exact rezolvarea pe care gazda o garantează.
- Un test unitar trecut nu este acceptare vizuală. Pentru comportament vizibil rulează programul real, pe fiecare backend afectat, și verifică pixelii sau starea observabilă.
- Verifică recrearea suprafeței, suspendarea și reluarea când schimbarea atinge gazda. O schimbare care atinge prezentarea sau invalidarea rulează și `bench/repaint.py` (fereastră reală acoperită, descoperită, redimensionată, minimizată, pe X11 fără compositor și pe Wayland, pe fiecare backend).
- Declară exact nivelul de verificare atins și ce nu a fost verificat (Windows nativ, ARM64, telefon fizic).

## Documentație

- `docs/architecture.md`: cum funcționează motorul acum. `docs/semantics.md`: ce înseamnă fiecare concept. `docs/decisions/`: de ce. `docs/roadmap/`: ce urmează și ce abateri mai există.
- `docs/enginering-log.md`: intrări `E-NNN` cu dată, mediu, ce s-a observat, ce nu, limite. Stări: VERIFIED, FIXED, OPEN, UNVERIFIED.
- `docs/changes.json`: schimbările vizibile pentru consumatori.
- Fișierele pentru GitHub (`README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, șablonul de PR, formularele, `FUNDING.yml`) stau în `.github/`; numele din rădăcină sunt legături simbolice relative spre ele. Se editează fișierul din `.github/`, niciodată legătura: un instrument care scrie prin redenumire o transformă în copie. Legăturile relative din aceste fișiere pornesc din `.github/` (`../docs/...`). `.github/README.md` este și README-ul pachetului `xen-ui` (`readme` în manifest, `include_str!` în `src/lib.rs`). `.github/CHANGELOG.md` este generat din `docs/changes.json`.
- O decizie nouă primește fișierul ei în `docs/decisions/NNNN-*.md` și rândul din indexul `docs/README.md`, în aceeași schimbare cu codul.
- `docs/user/`: `handoff.md` (starea la predare, ce a rămas deschis, publicarea), `extensions.md` (cum scrii o extensie), `migrations/` (o notă pentru fiecare schimbare de API care cere ceva de la un consumator). `kit/README.md` și README-ul fiecărei extensii descriu componentele lor și se schimbă odată cu ele.
- `docs/todo/` conține sugestii de la alte proiecte. Nu sunt plan și nu obligă.
- Numai acest fișier este în română. Tot ce este în `docs/` este în engleză, pentru că motorul se publică; excepție fac `docs/todo/` și `docs/user/`, dosare de lucru pentru proprietar, care pot fi în română. Suprafața publică (rustdoc, mesaje de eroare, README de publicare) este în engleză.
- `WATCHDOG.yml` definește advisorii care supraveghează contractul. Ei semnalează; nu modifică fișiere.

# Notă

O schimbare este binevenită dacă servește un scop real și nu contrazice identitatea de mai sus. Când contractul împiedică o soluție mai bună, se schimbă întâi contractul, cu motiv scris, apoi codul.
