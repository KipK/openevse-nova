[English](../en/load-shedding.md) · [Minden útmutató](README.md)

# Miért lassul a töltés otthon?

Lassul a töltés, amikor bekapcsolja a sütőt? Ez a **terheléskorlátozás**. Ha be van kapcsolva, Nova a töltést úgy állítja, ahogy a háztartás többet vagy kevesebbet fogyaszt, hogy segítsen a szerződött teljesítményen belül maradni.

Ha túl kevés teljesítmény marad, a töltés szünetel. **Nem kell újraindítania.** Amint ismét elegendő a teljesítmény, akár körülbelül 30 másodpercbe is telhet, mire az autó újra tölteni kezd.

A terheléskorlátozásnak időbe telik, amíg reagál. **Nem helyettesíti a főkismegszakítót.**

[Mérőüzenetek értelmezése](#ha-valami-nem-stimmel) · [Terheléskorlátozás beállítása](#gyors-beállítás)

## Példa

Egy fázis, 6 kVA-s szerződés (korlát: 6000, 230 V, 32 A-es töltő).

| A ház, az autó nélkül | Az autó kap |
|---|---|
| 1200 W-ot fogyaszt | 20 A |
| plusz egy sütő (2000 W) | 12 A |
| plusz egy vízforraló (2000 W) | szünet: 6 A-nél kevesebb marad |
| a vízforraló leáll | 12 A |

---

## Terheléskorlátozás beállítása telepítőknek

### Gyors beállítás

A lépéseket ebben a sorrendben végezze el. Ha a terheléskorlátozást a mérőértékek megérkezése előtt menti, a töltés addig szünetel, vagy 6 A-re csökken, amíg meg nem érkeznek. Ezek az oldalak telepítői jelszót kérnek, kivéve, ha [nyitva hagyta őket](installation.md#melyik-oldal-kérjen-jelszót).

1. [Csatlakoztassa a mérőt](home-meter.md), MQTT-n át, vagy [HTTP-n keresztül](home-meter.md#értékek-küldése-http-n). Kapcsoljon be egy 2000 W-os vízforralót, és ellenőrizze, hogy a **Hálózati teljesítmény** körülbelül 2000 W-tal nő-e. Napelemek nélkül soha ne lássa ezt: `A ház … teljesítményt táplál a hálózatba`. Ha bármelyik ellenőrzés nem sikerül, a folytatás előtt ellenőriztesse a beállítást.
2. **Ellenőrizze a töltő korlátait.** A **Beállítások** > **Elektromos bekötés** oldalon ellenőrizze az **Az áramkör maximális árama** és a **Fázisok száma** értéket, majd nyomja meg a **Mentés** gombot. Ezek a töltőt írják le, nem a házat: meg kell egyezniük azzal, amit a villanyszerelő beszerelt. Ezek nélkül Nova nem menti a terheléskorlátozást. Ha Nova szerint nem tudja beolvasni a mentett korlátokat, állítsa be újra a maximális áramot, ellenőrizze a fázisok számát, és jelölje be a **Megerősítem a fázisok számát.** és a **Megerősítem az üzembe helyezést.** opciókat.
3. Nyissa meg a **Beállítások** > **Terheléskorlátozás** oldalt, és kapcsolja be a **Terheléskorlátozás bekapcsolása** opciót.
4. Töltse ki a **Teljesítménykorlát (W vagy VA)** mezőt az áramszerződése teljesítményével:

   | Az Ön szerződése | Érték |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova nem ad hozzá saját tartalékot. Ha szeretne tartalékot, írjon be kisebb számot.

5. **Három fázis?** Ha a mérője fázisonként adja meg az amperértéket, töltse ki az **Áramkorlát fázisonként (A)** mezőt is: egy fázis túlterhelődhet úgy, hogy az összes teljesítmény rendben látszik.
6. Nyomja meg a **Mentés** gombot. A többi beállítást hagyja úgy, ahogy van.

Egyfázisú, 9 kVA-s szerződésnél egyetlen számot írt be: 9000-et.

![A terheléskorlátozás oldala 9000 W-os teljesítménykorláttal](../images/en/load-shedding.png)

### Ha a mérő leáll

Nova alapértelmezés szerint 90 másodpercet vár, majd azt teszi, amit a **Ha nem érkeznek mérőértékek** alatt választott:

- **Töltés szüneteltetése**: ez a biztonságos választás, és ez a szokásos.
- **Töltés 6 A-rel**: körülbelül 1400 W egy fázison, vagy 4100 W három fázison. Nova már nem látja a házat. Csak akkor válassza, ha a ház és az autó együtt ezen a teljesítményen soha nem léphet túl a korlátot. Ha az utolsó értékek alapján nem maradt hely az autónak, a töltés szünetelve marad. Újraindítás után azonban Nova elfelejti ezeket: az autó 6 A-rel tölthet akkor is, ha a ház túl sokat fogyaszt.

Amikor a mérő újra működik, a töltés magától visszaáll a normál működésre.

### A többi beállítás

**Áramkorlát fázisonként (A).** Egy fázis esetén, ha a mérő teljesítményt ad, hagyja üresen. Töltse ki, ha:

- egy fázisa van, és a mérő ad amperértéket, de nem ad teljesítményt. Példa: 45 A-es főkismegszakító, írja be: `45`;
- három fázisa van. Példa: 3 × 25 A-es főkismegszakító, írja be: `25`.

A ház **főkismegszakítóját** használja, ne a töltő kismegszakítóját. Az olyan jelölés, mint a 15/45, tartomány: nézze meg, mire van állítva a főkismegszakító. Ha a szerződése alacsonyabb, mint a főkismegszakító, a szerződés amperértékét írja be (9 kVA egy fázison: 45. 12 kVA három fázison: 20).

Ez a fázison lévő mindent számol, az autót is beleértve. Szüksége van a töltő által használt minden fázis áramára, a **Mérések** között. Ha mindkét korlát be van állítva, a szigorúbb érvényesül. Ha a mérő késve küldi az amperértékeket, csak a teljesítménykorlátot használja ([hogyan ellenőrizze](home-meter.md#késve-érkező-értékek)).

**A mérőérték ennyi után elavult (másodperc).** Körülbelül a két érték közti idő háromszorosa: `90` 30 másodpercenként érkező értéknél. Hosszabb érték esetén Nova később veszi észre, ha a mérő leállt.

**Várakozás az áram növelése előtt (másodperc).** Hagyja `60`-on. Nova csak akkor gyorsít, ha a teljesítmény ennyi ideig szabad volt. Rövidebb várakozás miatt a ház túllépheti a korlátot. A lassítást soha nem késlelteti.

**A napközben változó korlát.** Az okosotthon-rendszer csökkentheti a teljesítménykorlátot, például csúcsidőben: lásd [Kapott teljesítménykorlát](home-meter.md#kapott-teljesítménykorlát). MQTT-n megőrzött üzenetként küldje; HTTP-n változásonként egyszer. Újraindítás vagy a beállítások mentése után a beállított korlát érvényes, amíg újra meg nem érkezik.

**W vagy VA.** Egyes mérők W helyett VA-t adnak. Nova 1 VA-t 1 W-nak számol. Ne váltson át semmit.

### A korláttúllépés jelzése

Nem kötelező. Egyes mérők késve küldik a teljesítményt, de azonnal jelezhetik, hogy a szerződött teljesítményt túllépték. Ezzel a be-ki jelzéssel Nova hamarabb lassít. A beállításhoz lásd: [Korláttúllépés jelzésének küldése](home-meter.md#korláttúllépés-jelzésének-küldése).

A jelzés csak csökkentheti az áramot. **Nem helyettesíti a mérőt**: a teljesítménykorlátra és a mérőértékekre továbbra is szükség van. **Azt sem garantálja, hogy az áramellátás nem kapcsol le.**

Amíg a jelzés be van kapcsolva:

- A korlát fölötti mérőérték a szokásos módon, a megfelelő mértékben csökkenti az áramot.
- Ha a **Várakozás a 6 A előtt** (15 másodperc) alatt nem érkezik a korlát fölötti mérőérték, a töltés 6 A-re csökken.
- Ha érkezik ilyen, a késleltetés egyszer újraindul. Ha a jelzés a végén is még be van kapcsolva, a töltés 6 A-re csökken.
- 6 A-en a töltés addig folytatódik, amíg a mérő a korláton belüli friss értékeket küld. Ha a jelzés még ugyanennyi idő múlva is be van kapcsolva, és nincs friss érték, a töltés szünetel, amíg a jelzés ki nem kapcsol, akkor is, ha a mérő azonnal újra jelentkezik.
- Az áram soha nem nő.

Amint a jelzés kikapcsol, a szokásos szabályok érvényesek. Az a töltés, amelyet a jelzés szüneteltetett, először kivárja a **Várakozás az áram növelése előtt** idejét (60 másodperc). Ezután 6 A-rel indul újra, legalább ugyanennyi ideig ott marad, majd gyorsít.

Egy `ON` legfeljebb 15 percig számít, hacsak nem küldik újra.

**Melyik késleltetés?** Hagyja 15 másodpercen. Példa egy 7,4 kW-os autóval:

| Az autó 6 A-en, legkésőbb ennyi idő után | 15 másodperces késleltetés | 10 másodperces késleltetés |
|---|---|---|
| nincs a korlát fölötti mérőérték | 23 másodperc után | 18 másodperc után |
| egy késve érkezik, a korlát alig fölött | 38 másodperc után | 28 másodperc után |

6 kVA-s szerződésnél, amelyet már teljesen kihasznál, a mérő körülbelül 24 másodperc után kioldhat (számítva). Ott a 10 másodperc nagyobb tartalékot ad, azon az áron, hogy néhányszor feleslegesen 6 A-re csökken.

**Ugyanaz a korlát mindkettőhöz.** Adja meg Novának ugyanazt a **Teljesítménykorlátot**, mint amelyre a jelzés figyelmeztet, ez általában a szerződése. Ha Nova korlátja magasabb, a túllépés folytatódhat, miközben az autó 6 A-rel tölt.

### Ha Nova újraindul

Ha Nova szüneteltette a töltést, emlékszik rá, és amikor van elég hely, a töltés magától folytatódik. Áramkimaradás után is így van.

De az áramkimaradás megszünteti a **Szünet** gombbal létrehozott szünetet. Ahhoz, hogy a töltő leállva maradjon, válassza a **Ki** módot.

Előfordul, hogy Nova nem biztos benne, hogy maga szüneteltette-e a töltést. Ilyenkor a `Szünetel. A töltéshez nyomja meg a Folytatás gombot.` üzenetet mutatja, és a **Folytatás** gombra vár. Ez akkor fordulhat elő, ha az újraindítás előtt a **Szünet** gombot nyomta meg, két egymáshoz közeli újraindítás után, vagy sikertelen frissítés után.

### Milyen gyorsan reagál Nova

- **Lassítás**: azonnal, a következő mérőértéknél. Egy bekapcsolt készüléknél a mérő küldési gyakoriságától függően nagyjából 15–45 másodpercen belül. Több, egymáshoz közeli változás akár 2 percig is eltarthat.
- **Gyorsítás**: nagyjából 60–90 másodperccel azután, hogy a teljesítmény szabaddá válik, néha tovább.
- **Újraindulás szünet után**: nagyjából 30 másodperccel azután, hogy ismét van hely.

Ahhoz, hogy a mérő jól működjön, rögzített időközönként kell értéket küldenie, akkor is, ha semmi nem változik, és minden értéknek 10 másodpercen belül el kell érnie Novát. Nem küldhet többperces átlagot.

### Ha valami nem stimmel

Ezek az üzenetek a **Töltés** képernyőn jelennek meg. A többiekhez, például a `Szünetel. A töltéshez nyomja meg a Folytatás gombot.` üzenethez lásd a [felhasználói útmutatót](user-guide.md#ha-valami-nem-stimmel). Ha a **Töltés 6 A-rel** lehetőséget választotta, az üzenet `Töltőáram: 6 A. Ok: …` vagy `Korlátozva: 6 A. Ok: …` kezdetű is lehet.

| Mit lát | Az ok | Mit tegyen |
|---|---|---|
| `Szünet: a mérő nem küldött friss értéket. Magától folytatódik.` | A mérő ki van kapcsolva, vagy túl ritkán küld | Az **Amit Nova lát** alatt ellenőrizze, mennyi idősek az egyes értékek. Nincs új érték: ellenőrizze a mérőt. Lassan érkeznek az értékek: emelje a **A mérőérték ennyi után elavult (másodperc)** beállítást |
| `Szünet: Nova a mérő második adatára vár. Magától folytatódik.` | Nova épp most indult újra, vagy mentették a mérő beállításait | Várjon legfeljebb másfél percet |
| `Szünet: a ház túl sokat fogyaszt. Magától folytatódik.` | Az autó 6 A alatt nem tölthet | Kapcsoljon ki valamit, vagy várjon |
| `Szünet: korláttúllépés jelzése érkezett. Magától folytatódik.`, vagy `Töltőáram: 6 A. Ok: korláttúllépés jelzése érkezett.` | A mérője vagy az okosotthon-rendszere szerint a szerződött korlátot túllépték | Kapcsoljon ki valamit, vagy várjon. Ha ez marad, ellenőrizze a **Korláttúllépés jelzése** értékét a **Mérések** oldalon |
| A töltés gyakran leáll, majd újraindul | A maradék közel van 6 A-hez | Kevesebb készüléket használjon, amíg az autó tölt |
| `Szünet: egy mérőérték nincs beállítva.`, illetve `nincs beállított mérőérték` | Egy korlát be van állítva, de a hozzá tartozó érték hiányzik | A **Terheléskorlátozás** oldal megmondja, melyik. Adja meg a topicját a **Mérések** oldalon, vagy ürítse ki azt a korlátot |
| `Szünet: a mérő Nova számára olvashatatlan értéket küldött. Magától folytatódik.` | A mérő olyan szót küldött, mint például „unavailable”, vagy lehetetlen számot | Ellenőrizze a mérőt az okosotthon-rendszerében |
| A ház egy ideig túllépi a korlátot | Az értékek késve érkeznek, vagy rossz a feszültség | Lásd a [Késve érkező értékek](home-meter.md#késve-érkező-értékek) és a [Feszültség](home-meter.md#feszültség) részt |
| **MQTT-beállítások nem olvashatók** | A tárolt mérőbeállítások sérültek | [Adja meg őket újra](home-meter.md#ha-a-beállítások-elvesztek) |
| `Szünet: a terheléskorlátozás beállításai elvesztek.` | A tárolt beállítások sérültek | Ellenőrizze és mentse az **Az áramkör maximális árama** értéket, majd töltse ki újra a **Terheléskorlátozás** beállításait, és mentse |
