# Predare: starea motorului după conversia Peersus (2026-12-17)

Scris pentru cine preia Xen de aici. Spune ce s-a schimbat în această rundă, ce reguli trebuie ținute, ce a rămas deschis și ce trebuie făcut ca pachetele să ajungă pe crates.io. Faptele au fost verificate la data din titlu; ce nu a fost verificat este marcat ca atare.

## 1. Unde suntem

- Baza locală este `main` la `6de6029` plus commit-ul acestei predări, cu 28 de commit-uri înaintea `origin/main` (`d9b33ff`). **Nimic nu a fost împins** (vezi „Împingerea pe GitHub”).
- Poarta completă a trecut pe `6de6029`: 379 de teste în workspace și 315 fără funcțiile implicite pentru motor și kit (16 teste de bară, 6 de prezentare sau invalidare, în ambele configurații), plus formatul, doctest, rustdoc strict, clippy (inclusiv ținta Android) și exemplele release. Vezi §7 pentru proba de interfață, separată de poarta obișnuită.
- În arborele de lucru există fișiere ale altcuiva, necomise și neatinse de această rundă: `site/`, `worker/`, `.github/`, `AGENTS.md`, `docs/todo/`, `docs/website.md`, `PULL_REQUEST_TEMPLATE.md`, `WATCHDOG.yml`. Excepție: `AGENTS.md` a fost adus la zi la cererea proprietarului (stratul de extensii, regula „mecanism plus valoare implicită”, o componentă pe comportament, D-0039, consumatorii de referință, împingerea atomică); a rămas neurmărit de git, ca înainte. Două exemple din `site/examples/` (`pull.rs`, `segments.rs`) folosesc API-ul de comutatoare scos în `2691133` și trebuie trecute pe `Switch`/`Tabs` cu stil de mișcare ([migrarea 0004](migrations/0004-motion-styles.md)).
- Consumatorul de referință este Peersus: toată interfața lui (desktop și Android) rulează acum pe Xen, fără Freya. Peersus ține un instantaneu al surselor în `vendor/xen`, adus cu `scripts/vendor-xen.py` din depozitul lui; o schimbare de motor se face aici, trece poarta, apoi se readuce instantaneul acolo.
- Al doilea consumator, Athena, **nu a putut fi verificat** nici măcar la compilare în această rundă (copia lui urmărită de git nu conține `vendor/vtcore`). Înainte de o publicare, compilează-l față de `main`.

## 2. Regula care nu se negociază

Xen rămâne agnostic și configurabil. Orice politică este un mecanism plus o valoare implicită pe care aplicația o poate înlocui printr-o opțiune sau un cârlig. Înainte de a adăuga ceva:

- fără nume de produs, fără căi, fără nume de fonturi sau culori fixe;
- fără durate, praguri sau dimensiuni fără o cale de a le schimba (`Gestures`, `ScrollPhysics`, `WindowOptions`, `Theme`, câmpuri pe `Scene`);
- un lucru folositor mai multor aplicații intră în motor, în `xen-kit` sau într-o extensie din `extensions/`; ce este al unui produs rămâne în produs;
- o capabilitate nouă vine cu test de comportament, cu `docs/semantics.md`, `docs/architecture.md`, `docs/changes.json` și, dacă adaugă o regulă, cu o decizie în `docs/decisions/` și rândul ei în `docs/README.md`; o schimbare de API vine cu o notă în `docs/user/migrations/`.

Valori fixe cunoscute, rămase fără cale de schimbare (de deschis când atingi codul respectiv): culoarea de curățare a GPU-ului (negru), `WindowKind::Popup` pe X11 (override-redirect și tipul „notification”), întârzierea minimă între cadre de 8 ms, cel mult 8 comenzi de fereastră pe eveniment, fereastra implicită de 980×720 cu minim 340×560. Raportul pentru glisare se poate alege prin `Gestures::swipe_ratio`.

## 3. Ce s-a adăugat în această rundă

Fiecare rând are decizia sau nota unde este descris; semantica exactă este în `docs/semantics.md`.

| Commit | Ce aduce | Unde este descris |
|---|---|---|
| `87442cd` … `174aa20` | `Surface` (pixeli înlocuiți cât timp e afișată), `Scene::system_scale`, `Event::Secondary`, `Scene::veil` | semantics |
| `5812fff` | `Typeface::clamp`: text împachetat, tăiat după un număr de rânduri, cu elipsă | semantics |
| `9409bec`, `29ee7e9`, `c70d288` | `WindowOptions` (titlu, `app_id`, dimensiuni, decorații, colțuri rotunjite pentru o fereastră care își desenează rama), simțuri de pointer (rotiță, hover, apăsare lungă, două contacte), atingere brută, fișiere trase în fereastră, clipboard furnizat de aplicație | D-0021, D-0022 |
| `f1eaf1c` | straturi compuse ca întreg; măsurile gesturilor (`Gestures`) aparțin aplicației | D-0023 |
| `52e1011` | `Scene::window_backdrop`; editoarele Android nu se oferă completării automate | semantics |
| `f41efcd` | extensiile sunt pachete: portul „companion” (`Extension<A>`, `Extend::with`), `xen-meter`, `tools/new-extension.py`, ghidul [extensions.md](extensions.md) | D-0024 |
| `ec99828` | colțuri separate pe quad și veil, `Role::Link`, `PopupPlacement`, `TooltipState`/`Tooltip`, `Progress`, `Scene::shape_arc`, `Glide`/`OverflowLine`, `RowFlow`, ancore și dezvăluire în `ListState`, `Strip` + `Scene::on_scroll_axis`, `Replies<T>` | D-0025 … D-0027, [migrarea 0003](migrations/0003-upstreamed-components.md) |
| `8b59084` | o linie de text se modelează o singură dată; glifele păstrate servesc orice mărime, scară și poziție | architecture, jurnal |
| `5331e50` | un gest de derulare merge la regiunea direcției lui (o listă orizontală nu mai oprește derularea verticală) | D-0027 |
| `2691133` | bibliotecă de mișcare: un singur `Switch` și un singur `Tabs`, cu stilul de mișcare ales separat de comportament (`xen_kit::motion`: obișnuit, slime, pull), extensia `xen-reach`; umpleri cu gradient și umbre moi | D-0028, D-0029, [migrarea 0004](migrations/0004-motion-styles.md) |
| `df94af2` | `Typeface::italic`/`slant`, `Scene::clip_rounded`, transformări de strat (`transform`, `scale_about`), `Scene::backdrop_blur(Blur::new(σ).downsample(n))`, `Scene::control_with_drag` + `DragOffer`, `Switch::activation_bounds` | D-0030 … D-0033, [migrarea 0005](migrations/0005-text-slant-clip-scale-blur.md) |
| `28dd5e0` | `WindowOptions::presentation(Presentation::Latest \| Queued)`; funcția de cargo `wayland-frame` (implicită): fără ea nu se compilează nicio decorație Wayland și `winit` vine fără funcțiile lui implicite | semantics |
| `8a99f67` | `FontProvider`: aplicația răspunde pentru un caracter pe care nicio față dată nu îl are (răspunsuri păstrate, mărginite, eventual „în așteptare”); extensia `xen-fonts`: fonturile sistemului, interogări după familie sau generic, rezervă care inspectează o față doar când ajunge la ea | D-0034 |
| `dd30d44` | `Sampling::{Area, Nearest}` pe `Picture` și `Surface` (o imagine micșorată este mediată, nu eșantionată la întâmplare); `Render::observe_press` (orice apăsare primară, după rutarea obișnuită) | D-0035, D-0036, [migrarea 0006](migrations/0006-picture-sampling.md) |
| D-0037 | HarfRust și read-fonts pentru text, măști de contur comune, titlu Wayland prin Skrifa; tipurile de interogare și de ordonare aparțin acum extensiei `xen-fonts` | [decizia](../decisions/0037-font-stack.md), [migrarea 0007](migrations/0007-font-types.md) |
| D-0038 | `Scrollbar` pe ambele axe, cu repere desenate de aplicație (`Scrollbar::track` dă aceeași geometrie și fără desen), acoperire separată pentru pistă și cursor în fiecare stare, apăsare cu o pagină sau salt, ascundere automată și trecerea opțională a atingerilor spre conținut; `StripState::scroll_to` | [decizia](../decisions/0038-scrollbar.md), [exemplul](../semantics.md#scrollbars) |
| D-0039 | Pe X11 în Linux, un cadru cerut de aplicație poate păstra imaginea precedentă. `WindowOptions::present_unchanged(true)` cere prezentare la fiecare cadru. | [decizia](../decisions/0039-presentation-reuse.md), [proba](../development.md#unchanged-frames) |

La D-0038 păstrează o singură poziție, în aplicație. Bara are identitate și stare proprii, nu este încă o zonă de derulare prin gesturi. `Scene::scroll_control` îi dă rotița și navigarea când are focus; `.touch(false)` lasă și apăsarea, și gestul rândului de dedesubt. Folosește `Role::Slider` și `Value::Number`, fără rol nou. La ascundere, întârzierea se cere o singură dată de la scenă; `Progress` și `motion::Timing` controlează estomparea. Nicio semnătură existentă nu s-a schimbat.

La D-0039 nu deduce originea unui `RedrawRequested` din faptul că aplicația a cerut un cadru. Pe X11 ținem cererile locale separat, până la sfârșitul lotului de evenimente. Orice expunere cere imaginea întreagă, chiar dacă scena a modificat numai un rând. Refolosirea se decide după pregătire și verificarea fonturilor, numai dacă prezentarea precedentă a reușit pe aceeași suprafață, la aceeași mărime și scară. Ceasul scenei, IME și notificările de cadru rămân active. Pe Wayland păstrează ritmul dictat de compositor; pe celelalte platforme nu se sare peste prezentare. Nu s-au schimbat semnături existente.

## 4. Ce s-a măsurat

Toate numerele sunt din aceeași zi, pe aceleași mașini, cu aceeași aplicație (Peersus) construită o dată pe Freya 0.6 și o dată pe Xen. Sunt comparații între cele două, nu garanții pentru alt hardware.

- **Deschiderea și desenarea unui ecran, fără display (software, 5 ecrane, 30 de deschideri fiecare, trei rulări alternate):** Freya 83–91 ms, Xen 1,9–3,8 ms pe ecran. Xen păstrează mai multă memorie vie pentru cache-uri mărginite (3,1 MB față de 0,8 MB la sfârșitul probei; vârf 7,9 față de 6,2 MB).
- **Fereastră reală pe desktop, 5 s de mișcare a mouse-ului peste o pagină în care nimic nu reacționează + 300 de pași de rotiță, CPU-ul procesului ferestrei (nu și al serverului grafic), trei rulări alternate:** fără GPU (Xvfb): Freya 1,8–2,2 s și 1,8–2,5 s, 118–140 MB PSS, 30 de fire; Xen 40 ms și 60–70 ms, 53–72 MB, 6 fire. Cu GPU (Vulkan, X11 într-un gamescope fără ecran): Freya 60–70 ms și 120–130 ms, 57–59 MB, 17 fire; Xen 50–60 ms și 20–60 ms, 41–49 MB, 8 fire. Înainte de D-0039 Xen pierdea la mișcarea mouse-ului pe GPU (130–140 ms): prezenta un cadru la fiecare mișcare, deși nu se schimba niciun pixel.
- **Telefon (Android 16, 120 Hz, GPU), mediana a trei rulări alternate, cu bara de derulare inclusă:** derulare pe pagina de trimitere 322 de tick-uri de CPU pe Freya față de 177 pe Xen; derulare în Setări 404 față de 377; 20 s în repaus 117 față de 117; așteptarea unui cadru cerut până pe ecran 44 ms față de 29 ms; memoria ferestrei (PSS) 143 → 186 MB față de 133 → 164 MB; 66 de fire față de 47–48; pornirea la rece 434 ms (371–489) față de 365 ms (356–376).
- **Costul fonturilor de sistem înainte de D-0037:** `Fonts::system()` 15–21 ms pe o stație cu 978 de fețe; `into_fallback()` nu deschide nimic; prima căutare a unui caracter neacoperit 10–13 ms (include pornirea Fontconfig), a doua sub o microsecundă. Cu D-0037, pe Linux, catalogul a găsit tot 978 de fețe; interogările pentru un nume, sans-serif, monospace și rezerva pentru 漢 au reușit. Aceste măsurători nu descriu telefonul.
- **Imagini micșorate:** 64 de imagini de 512² desenate la 40²: cadru cald 345 → 69 µs; primul cadru 7 → 32 ms (media se calculează o dată pe mărime). O imagine redimensionată continuu costă mai mult decât înainte (60 → 800 µs pe cadru pentru o sursă de 512²), fiindcă fiecare mărime nouă se mediază din sursă.

Unelte: `examples/measure_*.rs`, `examples/text_frames.rs`, `bench/stages.py`, `xen-meter` într-o fereastră reală.

## 5. Ce a rămas deschis, în ordinea în care aș lucra

1. **Imagini redimensionate continuu și primul cadru cu multe imagini** (urmare a D-0035): un lanț de reduceri la puteri ale lui doi, făcut o dată pe imagine, din care se mediază mărimea cerută, ar face animația ieftină; costul este memoria (o treime în plus pe imagine). De măsurat înainte de a alege; eventual reduceri făcute treptat, cu redesenare când sunt gata, ca la `Scene::fonts_pending`.
2. **Estomparea fundalului** (`backdrop_blur`) se recalculează în fiecare cadru cât timp este pe ecran, chiar dacă ce este sub ea nu s-a schimbat. Pe calea software costă 107 ms pe cadru la mărimea unui telefon, cu reducere de 4×; consumatorul o folosește deocamdată doar pe GPU hardware. De păstrat rezultatul cât timp fundalul este neschimbat.
3. **macOS:** motorul compilează și rulează (galeria a pornit pe macOS 14 într-o mașină virtuală), dar numai pe calea software: `wgpu` este construit cu `gles` și `vulkan`, fără `metal`. De adăugat backend-ul Metal ca alegere a platformei și de verificat pe un Mac real. O fereastră fără bară de titlu intra într-o buclă fără sfârșit (întrebarea „este maximizată?” o redimensiona pentru o clipă, iar redimensionarea întreba din nou); reparat în `Host::maximized`. După reparare aplicația consumatorului pornește acolo fără să consume procesor, dar fereastra ei **nu a fost văzută** (ecranul mașinii virtuale era blocat): de verificat vizual, împreună cu maximizarea din dublu clic.
4. **Windows:** `WindowOptions::app_id` este ignorat (nu se setează numele clasei ferestrei și nici AppUserModelID). Neîncercat în această rundă: compilarea și rularea pe Windows.
5. **Emoji color:** o față de rezervă este desenată ca acoperire într-un singur canal; glifele doar bitmap, doar SVG sau doar COLR nu sunt compuse. Un emoji apare monocrom dacă sistemul are un contur pentru el, altfel deloc.
6. **Android și `winit`:** două corecturi de ciclu de viață (ieșirea din buclă când `NativeActivity` este distrusă; o activitate nouă își poate porni bucla) trăiesc în copia `winit-android` a lui Peersus, nu aici. Un consumator care ia `winit` neschimbat de pe crates.io nu le are. De dus în amonte sau de documentat ca cerință.
7. **Android, R8:** aplicația trebuie să păstreze `dev.xen.ui.XenActivity` cu `xenEditor`, `xenBack`, `xenFinish` și metodele native. Regula există în consumator; locul ei este în documentația de împachetare a motorului.
8. Cereri mai mici venite din conversie: apăsarea Înapoi fără marcaj de timp (`take_back() -> Option<Instant>`), `Outline::rect` fără colțuri separate, `Replies::try_take`, un mod pasiv pentru `OverflowLine`, o dezvăluire „o singură dată” pentru `Strip`, o dezvăluire circulară păstrată pentru contururi, un contur inelar (`scene.ring`).
9. **Fonturi după D-0037:** verifică din nou descoperirea pe Android, Windows și macOS. XML-ul Android se testează cu fișiere de probă; asta nu confirmă lista producătorului pe un telefon. Pornirea de 326–368 ms fusese măsurată înainte de schimbarea bibliotecilor. Rezerva rămâne o substituție de contur pe caracter, nu compunere pe grupe de scriere.
10. **Prezentarea refolosită (D-0039) doar pe X11:** pe Wayland, Android, Windows și macOS fiecare cadru cerut se prezintă în continuare, chiar fără pixeli schimbați. Pe telefon asta înseamnă lucru de GPU la fiecare eveniment care cere un cadru fără să schimbe ceva. Extinderea cere, pe fiecare platformă, dovada că gazda deosebește cererea aplicației de redesenarea cerută de sistem, plus `bench/repaint.py` (sau echivalentul pe dispozitiv). Separat: o mișcare a mouse-ului care nu schimbă ținta de sub el compune totuși scena (circa 150 µs pe mișcare în aplicația consumatorului); de măsurat dacă merită sărită și compunerea.
11. **Vulkan cu `Presentation::Queued` pe Weston se oprește după două-trei cadre**, și înainte, și după D-0039 (vezi §7). Cauza nu este confirmată. Consumatorul folosește modul implicit.

## 6. Publicarea pe crates.io

> **Actualizat 2026-12-18 (D-0040):** versiunea este `0.1.0-dev.N`, publicată ca pre-release; `xen-svg` a devenit `xen-vector`; manifestele au `repository`, cerințe exacte și nu mai au `publish=false`; compilatorul porții este fixat în `rust-toolchain.toml`; există CI și fluxul `release.yml`. Pașii 1–6 și 8 de mai jos sunt făcuți. Consumatorii trec pe registru după prima lansare ([migrarea 0008](migrations/0008-registry-versions-and-xen-vector.md)).

Nimic nu este publicat. Toate pachetele au `publish=false` și versiunea `0.1.0`.

### Nume (verificate pe crates.io la 2026-12-17)

| Pachet | Director | Nume | Stare |
|---|---|---|---|
| vocabularul scenei | `core/` | `xen-scene` | liber |
| puntea de text Android | `android/ime/` | `xen-android-ime` | liber |
| motorul | `.` (biblioteca `xen`) | `xen-ui` | liber; `xen` este **luat** |
| componentele | `kit/` | `xen-kit` | liber |
| cititorul SVG | `extensions/svg/` | `xen-svg` | **luat**: trebuie redenumit (libere: `xen-vector`, `xen-ui-svg`) |
| terminal, contor, marcaj, fonturi | `extensions/…` | `xen-terminal`, `xen-meter`, `xen-reach`, `xen-fonts` | libere |

Numele libere pot fi luate de altcineva oricând; rezervarea se face doar prin publicare.

### Ce trebuie făcut înainte

1. **Redenumește `xen-svg`** (pachetul, dependențele din exemple și din consumatori, documentația) și notează schimbarea în `docs/changes.json`.
2. **Completează manifestele:** lipsesc `repository`, `homepage` și `documentation` (cargo avertizează la împachetare). Pune-le o dată în `[workspace.package]` și moștenește-le.
3. **Hotărăște versiunea de `winit`.** Motorul cere `0.31.0-beta.5`, o versiune preliminară. O cerință scrisă așa acceptă și beta-urile următoare, care pot schimba API-ul; fixeaz-o exact (`=0.31.0-beta.5`) cât timp `winit` 0.31 nu este stabil și spune asta în README.
4. **Verifică fiecare pachet:** `cargo package -p <nume> --list` (ce intră în arhivă) și `cargo publish -p <nume> --dry-run`. Fiecare arhivă trebuie să includă `README.md`, `LICENSE-APACHE` și `NOTICE`, inclusiv textele de licență pentru noile dependențe de fonturi. Rulează `cargo audit --deny warnings` și pe fișierul de blocare al fiecărui consumator: funcțiile `winit` se cumulează, iar o dependență separată poate reactiva vechiul desenator de titluri. Verificarea completă a pachetelor cere ca dependențele lor din workspace să fie deja publicate, deci se face în ordinea de mai jos.
5. **docs.rs:** adaugă `[package.metadata.docs.rs]` (funcțiile de documentat; ținta Android pentru `xen-android-ime`), altfel paginile pentru codul specific platformei rămân goale.
6. **Scoate `publish=false`** din pachetele care se publică și lasă-l pe cele interne (`bench/…`).
7. **Treci poarta** și compilează cei doi consumatori față de arhivele împachetate, nu față de căi.
8. **Mută intrările din `unreleased`** din `docs/changes.json` sub `0.1.0`, cu data.

### Ordinea publicării

Dependențele între pachete sunt căi cu versiune, deci fiecare trebuie să existe pe crates.io înaintea celui care îl cere:

1. `xen-scene`
2. `xen-android-ime`
3. `xen-ui`
4. `xen-kit`
5. extensiile: cea SVG redenumită, `xen-terminal`, `xen-meter`, `xen-fonts`, apoi `xen-reach` (cere `xen-kit`)

După fiecare `cargo publish` așteaptă ca indexul să vadă pachetul înainte de următorul.

### Cont și drepturi

- Publicarea cere un cont crates.io legat de GitHub, cu adresa de e-mail confirmată, și un token (`cargo login`). Tokenul nu se scrie în depozit, în jurnale sau în documentație.
- Mai sigur decât un token păstrat pe o mașină: „Trusted Publishing” din crates.io, cu un flux GitHub Actions care publică la o etichetă. Prima publicare a fiecărui pachet se face totuși de mână, fiindcă publicarea de încredere se configurează pe un pachet care există deja.
- După prima publicare adaugă proprietarii (`cargo owner --add`), ca un singur cont pierdut să nu blocheze pachetele.
- O versiune publicată nu se mai poate șterge sau înlocui, doar retrage (`cargo yank`). Proprietarul hotărăște momentul; un agent nu publică din proprie inițiativă.

### Împingerea pe GitHub

Proprietarul a spus (2026-12-17) că Xen va urma același flux ca Peersus: o împingere atomică cu copie de siguranță. La o publicare autorizată, vechiul vârf al lui `main` de pe server devine o ramură `backup/main-<primele șapte caractere>`, iar `main` este înlocuit, într-un singur `git push --atomic` cu `--force-with-lease` exact pe fiecare referință atinsă; dacă `main` s-a mutat între timp sau numele copiei există pentru alt commit, nu se scrie nimic. După împingere se verifică pe server `main` și copia. Până atunci cele 28 de commit-uri locale rămân doar pe această mașină: nu le rescrie și nu le împinge fără cererea explicită a proprietarului. Dacă istoricul se păstrează sau se strânge într-un singur commit, ca la Peersus, hotărăște tot el.

### După publicare

- Eticheta `v0.1.0` pe commit-ul publicat și nota de lansare din `docs/changes.json`.
- Consumatorii trec de la cale la versiune. Peersus poate păstra instantaneul din `vendor/xen` cât timp are nevoie de schimbări nepublicate.
- De la a doua versiune încolo, `cargo semver-checks` în poartă.

## 7. Cum verifici

```sh
sh tools/gate.sh                    # tot ce trebuie să treacă înainte de un commit
sh tools/gate.sh --demo             # în plus: galeria pe software, GL și Vulkan
python3 tools/new-extension.py …    # schelet de extensie: element, resursă sau companion
```

Un comportament de interfață se consideră verificat doar după ce a fost văzut. `xen::Headless::pixels` produce numai imagini software. Pentru GL și Vulkan se verifică separat ferestre cu prezentatorul cerut explicit, de exemplu într-un compositor privat fără ecran. Galeria are 10 piese: poziția listei și cea a benzii de scurtături se verifică în aceeași piesă, `scrollbar`. Un test trecut nu este o acceptare vizuală.

Pentru D-0038 au fost văzute ambele axe, reperele, poziția de repaus, cea de sub cursor și prinderea în timpul tragerii: în `Headless` și în fereastra galeriei pe software, GL și Vulkan, pe Linux. Atât `--demo`, cât și proba externă `KIT_PROBE=1` au trecut 10/10 pe fiecare prezentator. Atingerea a fost verificată în `Headless`, nu pe un telefon. Nu s-au verificat prezentatoarele pe plăci grafice fizice.

Pentru D-0039, pe Xvfb fără compositor, cele 300 de mișcări fără schimbare de pixeli au trecut de la 300 de prezentări la zero pe fiecare dintre software, GL și Vulkan. Mediana numărului de cadre în animația de cinci secunde nu a scăzut. Verificarea vizuală și comparația exactă după descoperire, redimensionare, minimizare și restaurare au trecut pe toate trei, atât pe X11, cât și pe ieșirea headless a Weston cu modul implicit. GL și Vulkan au rulat pe CPU (llvmpipe și lavapipe), nu pe o placă fizică.

Limită observată separat: cu `PULSE_QUEUED=1`, Vulkan pe Wayland s-a oprit după două sau trei prezentări, atât înainte cât și după D-0039. În urma de protocol lipsește răspunsul la cererea de cadru după operațiile `wp_fifo_v1`, deși continuă evenimentele de pointer. Cauza exactă nu este confirmată. Nu activa reutilizarea pe Wayland și nu schimba modul de prezentare ca să ascunzi această problemă.
