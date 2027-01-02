[English](../en/solar-charging.md) · [Minden útmutató](README.md)

# Töltés napelemes energiával

Csatlakoztassa az autót, és a **Töltés** képernyőn válassza a **Napelem** módot. Nova úgy állítja a töltést, hogy a ház igényei után megmaradt teljesítményt használja. Nem látja a **Napelem** módot? Nézze meg a [beállítást](#gyors-beállítás).

## Miért vár az autó?

A töltés körülbelül egy-két perces, folyamatos többlet után indul. Szokásos beállításoknál a 6 A-es minimumhoz nagyjából **1400 W egy fázison**, vagy **4100 W három fázison** kell. Ha a házi akkumulátor élvez elsőbbséget, ez a küszöb magasabb lesz.

Még a **Folytatás** gomb megnyomása után is elegendő napsütésre vár az autó.

## Használok hálózati áramot?

Előfordulhat. Ha egy felhő elvonul, Nova alapértelmezés szerint öt percig 6 A-rel tovább tölt. A különbséget a hálózat fedezheti. Ha a felhő megmarad, a töltés szünetel, és automatikusan folytatódik, amint elegendő felesleges teljesítmény lesz.

A beállításai [extra hálózati teljesítményt is engedélyezhetnek](#elfogadott-hálózati-vételezés), akár éjjel is.

## Korán indul?

- Ha most szeretne tölteni, koppintson a [**Boost**](scheduled-charging.md#most-kell-az-autó) gombra.
- Éjszakai kiegészítéshez [ütemezze be az olcsó órás töltést](scheduled-charging.md#nappal-a-nap-éjjel-a-kiegészítés).
- Hogy áramkimaradás után is kikapcsolva maradjon a töltés, válassza a **Ki** módot.

## Üzenetek a Töltés képernyőn

![A Töltés képernyő Napelem módban: 2,5 kW, a napot követve legfeljebb 11 A](../images/en/solar.png)

| Mit lát | Mit jelent |
|---|---|
| `A napot követi, legfeljebb: …` | Az autó a felesleggel tölt |
| `Kevés a napfény: még … 6 A-rel, utána szünet.` | Felhő takarja a napot |
| `Most nem tölt. Elég napfénynél magától indul. A Boost azonnal tölt.` | Várakozás. Most töltéshez nyomja meg a **Boost** gombot, vagy válassza a **Normál** módot |
| `6 A, szünet … múlva: …` vagy `Töltés szüneteltetve: …`, az okkal | Nem érkezik használható érték. Ellenőrizze a mérőt vagy az okosotthon-rendszert, valamint a **Beállítások** > **Mérések** oldalt |
| `A napelemes töltés ki van kapcsolva: válassza a Normál vagy a Ki módot.` | A **Napelem** beállítás ki van kapcsolva |

---

## Napelemes beállítás telepítőknek

### Gyors beállítás

A beállítási oldalak telepítői jelszót kérnek, kivéve, ha [nyitva hagyta őket](installation.md#melyik-oldal-kérjen-jelszót).

1. [Csatlakoztassa az elektromos mérőt Novához](home-meter.md), MQTT-n át, vagy [HTTP-n keresztül](home-meter.md#értékek-küldése-http-n). A többlet követéséhez az értéknek mind a vételezést, mind a betáplálást mutatnia kell.
2. **Ellenőrizze a töltő korlátait.** A **Beállítások** > **Elektromos bekötés** oldalon nézze meg az **Az áramkör maximális árama** és a **Fázisok száma** értéket, majd nyomja meg a **Mentés** gombot.
3. Nyissa meg a **Beállítások** > **Napelem** oldalt, és kapcsolja be a **Napelemes töltés bekapcsolása** opciót.
4. Állítsa be a **Mit kövessen Nova** opciót: lásd a [Melyik választás illik a házához](#melyik-választás-illik-a-házához) részt.
5. Ha van házi akkumulátora, állítsa be a **Házi akkumulátor** opciót: lásd [Házi akkumulátor](#házi-akkumulátor). A többi beállítást hagyja úgy, ahogy van, és nyomja meg a **Mentés** gombot.
6. **Ellenőrizze az irányt.** Az oldal egy ilyen sort mutat: `Most: 1200 W megy a hálózatba`. Hasonlítsa össze a mérőjével.
7. **Ellenőrizze, hogy a mérő látja az autót.** Csatlakoztassa az autót, és töltsön **Normál** módban. Folyamatos napsütésben várjon új értékre a **Napelem** oldalon: kevesebbnek kell a hálózatba mennie, vagy többnek kell onnan jönnie.
   - Ha más irányba mozdul, rossz az előjel. Változtassa meg ott, ahol az értéket küldi. A [Linky napelemes automatizálásnál](home-meter.md#linky-napelemekkel) cserélje fel az `apparent_power` és az `injected_v_a` mezőt a `payload`-ban.
   - Ha az érték nem változik, ellenőrizze, hogy a házi akkumulátor látja-e el az autót. Ha nem, lehet, hogy a mérő nem látja az autó fogyasztását. Ezt a **Napelem** használata előtt oldja meg.
8. A **Töltés** képernyőn válassza a **Napelem** módot.

A **Napenergia az autónak** beállítással nincs hálózati érték. Ehelyett ellenőrizze, hogy a **Napelem** oldalon látható érték megegyezik-e a forrásával. Ha az okosotthon-rendszer számolja ki, az értéknek nem szabad csökkennie csak azért, mert az autó tölt.

### Melyik választás illik a házához

Egyes házak keveset vagy semmit sem táplálnak a hálózatba: ilyenkor a napelemes rendszer visszaveszi a panelek teljesítményét. Ha nem tudja, kérdezze meg a napelemes telepítőjét.

| Az Ön háza | **Mit kövessen Nova** |
|---|---|
| A mérője a többletet a hálózatba menőként mutatja | **Hálózatba táplált teljesítmény** (a szokásos választás) |
| Betáplál a hálózatba, de Novának küldött mérő ezt nem mutatja | **Napenergia az autónak**, a panelek teljesítményével. Nova nem vonja ki, amit a ház használ |
| A betáplálás 1380 W-nál (háromfázison 4140 W-nál) kevesebbre korlátozott | **Hálózatba táplált teljesítmény**, elég [elfogadott hálózati vételezéssel](#elfogadott-hálózati-vételezés) a különbség pótlásához. Példa egy fázison: a betáplálás 1000 W-ra korlátozott, fogadjon el 400 W-ot. Nem az **Előbb az akkumulátor** módban |
| Soha semmi nem megy a hálózatba (nulla betáplálás), nincs akkumulátor | **Napenergia az autónak**, [amelyet az okosotthon-rendszer számol ki](home-meter.md#nulla-betáplálás) |
| Nulla betáplálás házi akkumulátorral | Ugyanaz. Vonja le azt, amit az akkumulátornak előbb kell megkapnia |

**Előbb az akkumulátor** módban a betáplálási korlát már 1580 W (háromfázison 4340 W) alatt túl alacsony.

Korlátozott vagy nulla betáplálásnál ne küldjön Novának annyit, amennyit a panelek termelnek: a panelek teljesítménye vissza van véve, így ez az érték nem mutatja, mit tudnának adni.

### Házi akkumulátor

Ez a beállítás csak a **Hálózatba táplált teljesítmény** választással érhető el.

- **Nincs**: nincs akkumulátora.
- **Előbb az akkumulátor**: az akkumulátor az autó előtt töltődik. Nova ehhez körülbelül 200 W-ot enged a hálózatba. Az autó akkor indul, ha körülbelül 1580 W megy a hálózatba (háromfázison 4340 W). Az **Akkumulátor teljesítménye** érték nem kötelező; ha megadja, Nova gyorsabban reagál, amikor az akkumulátor látja el a házat.
- **Előbb az autó**: az akkumulátort töltő teljesítmény az autónak is számít. Nova az **Akkumulátor teljesítménye** értéket igényli. Az akkumulátor az [elfogadott hálózati vételezés](#elfogadott-hálózati-vételezés) mértékéig is adhat le teljesítményt.

Az akkumulátor értékének küldéséhez lásd: [Akkumulátor teljesítménye](home-meter.md#akkumulátor-teljesítménye).

**Vízmelegítő, amely a többletet használja** (napelemes elosztó): **Előbb az akkumulátor** módban a víz felmelegedéséig megtartja az elsőbbségét az autóval szemben.

**Napos napokon is alacsony az akkumulátor töltöttsége?** Válassza a **Ki** módot, hogy az akkumulátornak legyen ideje tölteni.

**VA-ban mérő**, például Linky: **Előbb az akkumulátor** módban Novának W-ban kell hálózati értéket kapnia, különben az akkumulátor energiája az autóba folyhat. A **Hálózati teljesítmény** mezőbe küldje az akkumulátor-rendszer hálózati értékét, ha van ilyen (W-ban). Ha nincs, lásd [a Linky korrekcióját](home-meter.md#linky-napelemekkel). Akkumulátor nélkül, vagy **Előbb az autó** módban a VA úgy működik, ahogy van.

### Elfogadott hálózati vételezés

Az **Elfogadott hálózati vételezés (W vagy VA)** az a mennyiség, amelyet hajlandó megvásárolni, hogy az autó elérje a 6 A-t. Alapértelmezés szerint 0, amíg nem módosítja.

6 A fölött csak a többletnapenergia növeli a töltőáramot. Így működik a 700 W-os keret egy fázison.

| Többlet | Az autó kap |
|---|---|
| 500 W | semmit: az 500 + 700 W kevesebb, mint a 6 A-hez szükséges |
| 900 W | 6 A, hálózati pótlással |
| 2300 W | 10 A, csak napenergiából |

**1380 W elfogadása esetén** (háromfázison 4140 W), az autó napfény nélkül is 6 A-rel tölt, **éjjel is**.

16 A-es töltéshez napsütéssel és hálózattal együtt használja a **Normál** módot, 16 A-es [töltési korláttal](user-guide.md#töltési-korlát-beállítása). A rendelkezésre álló napenergia továbbra is felhasználódik, a maradékot a hálózat adja. A házi akkumulátor is táplálhatja az autót, és lemerülhet.

Ezt a beállítást az **Előbb az akkumulátor** módban nem használja.

### Felhők, leállások és napsütés nélküli napok

Ha a mérőértékek elmaradnak, Nova az alábbi ideig tartja a 6 A-t, majd szünetel. A terheléskorlátozás azonnal szüneteltetheti a töltést.

**Töltés tovább, ha csökken a napfény (másodperc)** azt adja meg, meddig folytatódjon a töltés 6 A-rel: alapértelmezés szerint 300 (5 perc), 0 esetén egyáltalán nem. 300 mellett a töltő óránként legfeljebb tízszer kapcsol be. **0 mellett óránként akár 40-szer is be- és kikapcsolhat.** **Előbb az autó** módban tartsa 300-on: 240 alatt egy kis többlet is újra és újra leállíthatja, majd újraindíthatja a töltést. Egyes autók több szünet után feladják a töltést: ilyenkor növelje az értéket.

### Szünet, folytatás és leállítás

A **Napelem** módra váltás töltés közben azonnal csökkentheti az áramot. A töltő saját időzítője is leállíthatja a töltést úgy, hogy Nova nem veszi észre. [Szünet és folytatás](user-guide.md#szünet-és-folytatás)

Miután kikapcsolta a napelemes töltést, ellenőrizze a **Töltés** képernyőn, hogy az autó még tölt-e, vagy nyomja meg a **Folytatás** gombot: az épp induló töltés szünetelve maradhat.

### Jó tudni

- **Háromfázis**: az induláshoz körülbelül 4100 W többlet kell, akkor is, ha az autó egy fázison tölt.
- **Egyes autóknak 6 A-nél többre van szükségük** a töltéshez. Például a Renault Zoe 8–10 A-t igényel.
- A **Terheléskorlátozás** is bekapcsolva lehet: a két korlát közül az alacsonyabb érvényes.
- **Két töltő egy mérőn**: egyszerre csak az egyiken használja a **Napelem** módot, vagy hagyja, hogy az okosotthon-rendszer ossza meg a többletet a **Napenergia az autónak** beállítással.
- **A mérőérték ennyi után elavult (másodperc)** beállítást a terheléskorlátozás is használja. Hosszabb érték esetén a terheléskorlátozás később reagál, ha a mérő leáll.
- **A mérője** rögzített időközönként küldje az aktuális értékeket. Az egyperces átlag jó. A kétperces vagy annál hosszabb átlag nem jó.
- **W vagy VA**: Nova 1 VA-t 1 W-nak számol. Ha a mérője W-ban mér, azt részesítse előnyben.
