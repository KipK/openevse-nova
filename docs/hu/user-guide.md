[English](../en/user-guide.md) · [Minden útmutató](README.md)

# Töltse fel az autóját

## Találja meg újra a töltőjét

1. Csatlakoztassa telefonját vagy számítógépét az otthoni Wi-Fi-hez.
2. A böngészőjében nyissa meg a címet, amely az [első beállítás](installation.md) során megjelent, például `http://nova-a1b2c3.local`.
3. Tegye könyvjelzőbe az oldalt, vagy [telepítse a Novát a telefonjára](https-access.md).

Ha a `.local` név nem működik, keresse meg a töltő IP-címét az útválasztó eszközlistájában. Nyissa meg ezt a címet, például `http://192.168.1.50`.

## Az autó töltése

Dugja be az autót, és a **Töltés** képernyőn válassza a **Normál** módot. A töltés automatikusan elindul, amint a feltételek engedik, kivéve, ha úgy döntött, hogy [minden töltést Ön indít el](#minden-töltést-ön-indítson-el). Ha korábban szüneteltette a töltést, koppintson a **Folytatás** gombra.

Keresse a **Töltés folyamatban** feliratot. Ha a képernyő kártyát kér, lásd: [Töltés kártyával](badges.md). Ha az autó vár, vagy lassan tölt, nyissa meg a **Részletek** pontot, vagy nézze meg a [hibaelhárítást](troubleshooting.md).

## Töltési módok

| Szeretném… | Mód |
|---|---|
| Minél előbb tölteni | **Normál** |
| Felesleges napelemes áramot használni | [**Napelem**](solar-charging.md) |
| Meghatározott időpontokban tölteni | [**Ütemezett**](scheduled-charging.md) |
| Áramszünet után is kikapcsolva tartani a töltést | **Ki** |

A **Napelem** és az **Ütemezett** mód akkor jelenik meg, ha be van kapcsolva. Korábban kell elindulnia? Bármelyik módban használhatja a [**Boost**](scheduled-charging.md#most-kell-az-autó) funkciót. A **Ki** módból úgy léphet ki, hogy a **Normál** módot választja.

## Szünet és folytatás

Koppintson a **Szünet** gombra, majd amikor készen áll, a **Folytatás** gombra. A töltő gombjának rövid megnyomása ugyanezt teszi, kivéve, ha a mód **Ki**. A **Napelem** vagy az **Ütemezett** módra váltás is véget vet a szünetnek.

A töltő szünet után legalább 30 másodpercet vár. A **Folytatás … múlva** visszaszámlálás alatt koppintson a **Maradjon szünet** gombra, hogy megszakítsa az újraindítást.

**Újraindítás vagy áramszünet megszünteti a szünetet.** Az autó magától újrakezdheti a töltést, vagy megvárhatja a **Folytatás** gombot. Ha azt szeretné, hogy leállítva maradjon, válassza a **Ki** módot.

## Minden töltést Ön indítson el

Inkább úgy szeretné, hogy az autó várjon, amíg Ön nem szól? Nyissa meg a **Beállítások** > **Autó** oldalt (telepítői jelszóval), pipálja be a **Kézi indítás** négyzetet, majd nyomja meg alatta a **Mentés** gombot. Kezdetben ki van kapcsolva.

Példa: 18 órakor bedugja az autót. A képernyőn ez áll: **A töltéshez nyomja meg az Indítás gombot.** Megkoppintja az **Indítás** gombot, és az autó addig tölt, amíg ki nem húzza a dugaszt. A következő alkalommal újra vár.

- Bekapcsolhatja a **Charge enabled** opciót is a [Home Assistantben](home-assistant.md#parancsok-fogadása), vagy röviden megnyomhatja a töltő gombját, ha a töltőn a gomb szünetelteti a töltést. Ha a töltés azonnal újra leáll, használja az oldalt.
- Csak a **Normál** módban érvényes. A **Napelem**, az **Ütemezett** és a **Boost** nem várnak az **Indítás** gombra. Ha egy autó csak napsütésre vagy idősávra vár, és ezután a **Normál** módot választja, az **Indítás** gombra fog várni.
- Egy **Indítás** elég, amíg ki nem húzza az autót. **Áramszünet után a már elindított töltés magától folytatódik.** Az el nem indított autó továbbra is vár.
- Ha a [terheléskorlátozás](load-shedding.md) tartja vissza a töltést, akkor is megnyomhatja az **Indítás** gombot: a töltés akkor kezdődik, amikor van hely.
- Ha a töltő nem látja az autót, például közvetlenül áramszünet után, az **Indítás** egy percig érvényes. Ha a képernyő újra kéri, nyomja meg újra.
- Az opció bekapcsolása nem állítja le a folyamatban lévő töltést.
- Ahol [kártya szükséges](badges.md), a kártya jelenti az indítást.
- **Másokat nem tart vissza a töltéstől**: bárki a Wi-Fi-hálózatán megnyomhatja az **Indítás** gombot.

## Töltési korlát beállítása

A töltés lassításához nyissa meg a **Töltési korlát** részt (számítógépen a jobb oldalon).

1. Válassza az **Állandó** vagy az **Ideiglenes** lehetőséget.
2. Állítsa be az áramerősséget 6 A és a telepítői maximum között.
3. Ideiglenes korlátnál válasszon időtartamot 5 perctől 24 óráig.
4. Koppintson az **Alkalmazás** gombra.

Az ideiglenes korláthoz a [töltő órája](scheduled-charging.md#idő-és-időzóna) kell. Amikor az idő lejár, vagy megkoppintja a **Korlát törlése** gombot, ismét az állandó korlát érvényes.

## Az adott töltés leállítása idő vagy energia után

Ha csak ezúttal szeretne például 10 kWh-t, vagy két órányi töltést, kövesse ezeket a lépéseket.

1. Nyissa meg a **Töltési korlát** > **Ez a töltés** lehetőséget.
2. Válassza az **Energia** (1–200 kWh) vagy az **Időtartam** (5 perc–24 óra) lehetőséget.
3. Állítsa be a mennyiséget, és koppintson az **Alkalmazás** gombra.

A számlálás most indul, vagy ha az autó nincs bedugva, a következő bedugáskor. A szünetek nem számítanak bele. Az autó hamarabb is abbahagyhatja a töltést.

Amikor elérte a korlátot, várjon 30 másodpercet, mielőtt megkoppintja a **Folytatás korlát nélkül** gombot. Az autó kihúzása általában törli a korlátot. [Mi történik áramszünet után?](troubleshooting.md#munkamenet-korlátok-és-áramszünetek)

Ha a Nova megkapja az autó értékeit, választhatja az **Akkumulátor** vagy a **Hatótáv** lehetőséget is, például 80%-nál való leállításhoz: lásd [Az autóm akkumulátora](vehicle.md).

A Wi-Fi-hálózatán bárki indíthatja (kivéve, ha ehhez [kártya kell](badges.md)) vagy leállíthatja a töltést, és módosíthatja ezt a korlátot. Soha ne számítson rá elektromos biztonság szempontjából.

## A Töltés képernyő

![A Töltés képernyő: a teljesítmény egy zöld sávban, amelyet az autó akkumulátora tölt ki, a megengedett maximum, az akkumulátor, az energia, az idő, a mód és a Szünet gomb](../images/en/charging.png)

A képernyő tetején az látszik, mi történik, például **Nincs autó csatlakoztatva**, **Autó csatlakoztatva**, **Töltés folyamatban** vagy **Töltés szüneteltetve**. Egyéb esetben egy címke, a **Bedugva** vagy a **Nincs bedugva**, az autóról tájékoztat.

Töltés közben ez a blokk úgy telik meg, mint egy szintjelző: az autó akkumulátorával, vagy ha nincs, azzal, amennyit a töltési korlát már felhasznált. A szaggatott vonal jelöli azt az akkumulátorszintet, ahol a töltés megáll. Ha egyik sincs, a blokk egyszínű marad.

| A képernyőn | Jelentése |
|---|---|
| **kW** és **A** | milyen gyorsan tölt az autó, és mekkora áramot vesz fel |
| **Megengedett maximum** | a legnagyobb áram, amelyet az autó most felvehet |
| **Választott korlát** | az Ön által beállított korlát |
| **Akkumulátor** vagy **Hatótáv** | az autó értéke, ha [a Nova megkapja](vehicle.md) |
| **Betöltött energia** | az autó bedugása óta betöltött energia |
| **Töltési idő** | az autó bedugása óta eltöltött töltési idő |

A **Részletek** mutatja az összes korlátot, és azt, ami gátolja a töltést. A szürke érték régi. A vezérlő csak akkor adja meg a levehető kábel névleges értékét, ha az kisebb a saját maximumánál; különben a Nova például **32 A vagy több**-et mutat.

## A töltő fénye

Egyes töltőknek színes fénye van a Wi-Fi-panelen, másoknak nincs. A szín mutatja, mit csinál a töltő.

| Szín | Jelentés |
|---|---|
| **Zöld** | nincs autó bedugva |
| **Sárga** | autó bedugva, nem tölt |
| **Kékeszöld** (zöld-kék) | töltés |
| **Ibolya** | szünet, **Ki**, vagy az Ön jóváhagyására vár: kártya, **Indítás**, ütemterv. Autóval vagy anélkül |
| **Piros** | hiba: lásd a [hibaelhárítást](troubleshooting.md#ha-valami-nem-stimmel) |
| **Fehér** | az állapot még nem ismert, például indítás közvetlenül után, vagy a töltőn belüli kapcsolat megszakadt |

- **Folyamatos**: a töltő az otthoni Wi-Fi-hálózaton van.
- **Lassú villogás**: a töltő saját Wi-Fi-je be van kapcsolva, például a beállítás alatt.
- **Gyors villogás**: a töltő csatlakozik az otthoni Wi-Fi-hez.
- **Egy, kettő vagy három villanás** 2 másodpercenként: valaki a [Wi-Fi-panel gombját](installation.md#a-wi-fi-panel-gombja) használja.
- A hibát mindig folyamatos piros jelzi.

Bekapcsoláskor a fény sorban pirosan, zölden és kéken világít: ez egy teszt.

Ha nincs változás, a fény nyugalomba tér: 1 perc után elhalványul, kivéve, ha mást választott. Egy változás, figyelmeztetés, hiba, vagy autó bedugása vagy kihúzása visszahozza; hiba alatt a piros fény végig világít. A töltő gombjának rövid megnyomása is felébresztheti, de **szünetelteti vagy folytatja is a töltést** (kivéve a **Ki** módban).

A fényerő és a nyugalomba térés előtti késleltetés módosításához nyissa meg a **Beállítások** > **Fény és kijelző** oldalt. Kéri a [telepítői jelszót](installation.md#a-telepítői-jelszó), kivéve, ha az oldal már fel van oldva.

**A fény nem biztonsági jelzés.** Színe soha nem mondja meg, hogy a kábel vagy a dugó érintése biztonságos-e.

## A töltő kijelzője

Ha a töltőjének kétsoros kijelzője van, a Nova írhat rá angolul, franciául, spanyolul, németül, csehül, hollandul, olaszul, portugálul vagy magyarul, ékezetek nélkül. Nem tölt le semmit. A kijelző nem tud kínai, japán és koreai szöveget mutatni. 8.2.3-as vagy újabb vezérlő kell hozzá: lásd a **Vezérlő firmware** sort a **Beállítások** > **Töltő állapota** oldalon.

Nyissa meg a **Beállítások** > **Fény és kijelző** oldalt, a **Kijelző szövege** alatt válasszon nyelvet, például **English**-t, majd nyomja meg alatta a **Mentés** gombot. Az Ön oldalának nyelve kerül a lista elejére, ha a kijelző meg tudja jeleníteni. Ez a választás csak a kijelzőre vonatkozik. A **Maga a töltő** választásával a kijelző újra a töltőé lesz.

Az első sor azt mutatja, mit csinál a töltő, és az áramot. A második sor felváltva mutatja ennek a töltésnek az energiáját, a következő ütemezett indítást vagy leállást, és a Nova oldal címét. Például töltés közben:

    Charging  15.8 A
    Session 12.4 kWh

- A kijelző felveszi a fény színét, villogás nélkül. A nyugalomba térés késleltetése után elsötétül, de töltés közben világít. Ha mindig világítani akarja, vegye ki a pipát a **Kijelző kikapcsolása nyugalomban** mellől.
- **A hibát mindig maga a töltő mutatja**, bármit választ is.
- Ha a Nova leáll, vagy megszakad a kapcsolat a töltővel, az utolsó szöveg és szín a kijelzőn maradhat. Ilyenkor ne számítson rájuk; a töltő megszakítójának ki- és bekapcsolása törli őket.

Ha a töltő a saját szövegét írja ki, a bedugott autó melletti szünet fehéren jelenik meg a kijelzőn, miközben a fény ibolya.

## Energia

A Töltés képernyő az autó bedugása óta az energiát és a töltési időt mutatja. Az adatok kihúzás után is megmaradnak, amíg nincs bedugva a következő autó.

A mérő indítása óta összesített érték a **Beállítások** > **Töltő állapota** oldalon található, az **Összes energia** alatt.

Az energia becslés. Az autó a töltési veszteségek miatt kicsit kevesebbet mutathat.

A téma megváltoztatásához nyissa meg a [Beállításokat](installation.md#beállítások).

## Előzmények

Az **Előzmények** fülön az utolsó 50 töltés látszik, a legújabb elöl: mikor dugta be az autót, a betöltött energia és a töltési idő, a szünetek nélkül. Egy töltés a kihúzáskor jelenik meg. Például:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

Az autót 2027. május 4-én, hajnali 1:30-kor dugta be; az autó 12,4 kWh-t vett fel 2 óra 5 perc töltési idő alatt.

![Az Előzmények fül: egy sor töltésenként, a dátummal, az energiával és az idővel](../images/en/history.png)

- **A 0,1 kWh-nál kisebb töltések nem kerülnek mentésre**, hogy egy hibás dugó, amely folyton csatlakozik és megszakad, ne töltse meg a listát.
- **Ismeretlen dátum**: a Nova nem tudta meg az időt a töltés végéig, például mert az útválasztó áramszünet után kikapcsolva maradt. Az Előzményeket hozó frissítés alatt folyamatban lévő töltésnek sincs dátuma.
- **Áramszünet után** legfeljebb az utolsó 5 perc számlálása vész el. Az áramszünet előtt közvetlenül véget ért töltés hiányozhat a listából, vagy kicsit kevesebb energiát mutathat.
- **Az otthoni hálózaton bárki olvashatja a listát**, jelszó nélkül.
- **Csak a gyári visszaállítás törli**. Az energiaszámláló nullázása nem.

## Válassza ki a nyelvet

Az oldal angol nyelvű. Hozzáadhat franciát, spanyolt, németet, csehet, hollandot, olaszt, portugált, magyart, kínait (egyszerűsített), japánt vagy koreait.

**Az oldal tetejéről.** Ha a telefonja ezen nyelvek egyikére van állítva, és a töltőn még nincs meg ez a nyelv, két gomb jelenik meg felül, például **Magyar** és **English**. A **Magyar** gombra nyomva a töltő letölti a magyart, majd az oldal megváltozik. Az **English** gombbal angolban maradhat: a gombok ezen a böngészőn nem jelennek meg újra.

**A Beállításokból.** Nyissa meg a **Beállítások** oldalt, és a **Nyelv** alatt válasszon. Nyelv eltávolításához nyomja meg közvetlenül alatta a nyelv nevét viselő **… eltávolítása** gombot, például **Deutsch eltávolítása**.

- Egy letöltés elég az egész háznak. Minden telefon vagy számítógép megtartja a saját választását.
- Ha a Wi-Fi-panel memóriája 4 MB, a töltő **három** hozzáadott nyelvet tart meg. Negyedikhez előbb törljön egyet. 16 MB-nál **mindet** megtartja.
- Jelszó nem kell: a Wi-Fi-hálózatán bárki hozzáadhat vagy eltávolíthat nyelvet.
- A töltőnek szüksége van az internetre és az időre, amelyet az internetről kap. Internet nélkül egyelőre angolban marad.
- **Ha az MQTT be van kapcsolva**, két töltés között adjon hozzá nyelvet, ne töltés közben. Az MQTT legfeljebb 30 másodpercig áll le, és magától visszatér.
- A nyelvei frissítés után is megmaradnak. Az első oldal, amelyet az adott nyelven megnyit, frissíti azt, ha nem fut töltés. Addig az új szövegek angolul jelennek meg.

**Franciául volt az oldala, és most angolul van?** Egy korábbi fejlesztői verzió tartalmazta a franciát. Nyomja meg egyszer felül a **Français** gombot.

A „?” súgóablakok és ezek az útmutatók minden ilyen nyelven elérhetők. A képek az oldalt angolul mutatják. Probléma van? Lásd: [Nem érkezik meg a nyelv](troubleshooting.md#nem-érkezik-meg-a-nyelv).

## A Nova frissítése

A töltő maga is le tudja tölteni a Nova közzétett verzióját: ez az **Online frissítés**. A töltőnek és a telefonjának vagy számítógépének is szüksége van internetre. (A **Kézi frissítés**, az oldalon közvetlenül alatta, arra való, hogy [maga küldjön fájlt](installation.md#a-firmware-frissítése).)

1. Nyissa meg a **Beállítások** > **Firmware** oldalt, és ha kéri, oldja fel.
2. Az **Online frissítés** alatt, a **Verziók** részben hagyja meg a megjelenített csatornát, vagy [válasszon másikat](#melyik-csatorna).
3. Koppintson a **Frissítés keresése** gombra. Az oldal megmutatja a **Verzió** sort az **Újdonságok** hivatkozással, vagy ezt írja: **Nincs más verzió ebben a csatornában.**
4. Koppintson a **Telepítés** gombra (a gombon látszik a verzió). Egy ablak megerősítést kér, ismét a telepítői jelszóval, kivéve, ha az oldal már fel van oldva.

A letöltés néhány percig tart. **A töltés a frissítés alatt vár**, ezért akkor tervezze, amikor az autó tud várni. Ha az autó tölt, előbb nyomja meg a **Szünet** gombot.

Bezárhatja az oldalt: a töltő magától folytatja. A haladás megtekintéséhez nyissa meg újra. A végén a töltő újraindul, és a **Futó verzió** alatt megmutatja az új verziót. A beállításai megmaradnak, és ha az új verzió nem indul el rendesen, a korábbi tér vissza.

### Melyik csatorna?

| Csatorna | Mit kap | Kinek |
|---|---|---|
| **Stabil** | A kész verziók, például `v1.2.0` | Mindenkinek. **Ha bizonytalan, ezt válassza** |
| **Béta** | A következő verzió, még a befejezése előtt, például `v1.3.0-beta.2` | Ha korán ki szeretné próbálni, és jelezné a hibákat |
| **Fejlesztői** | A legfrissebb változtatások, 7 karakteres azonosítóval, például `1a2b3c4`. Naponta változhat | Ha például egy javítás tesztelésében segít |

A Béta és a Fejlesztői **tesztverziók**, amelyeket valódi töltőn alig vagy egyáltalán nem próbáltak ki: ezt az oldal is jelzi. Egy fejlesztői verzió még azt sem biztos, hogy átment az összes automatikus teszten. Előfordul, hogy egy csatornán még nincs semmi: ilyenkor az oldal ezt írja: **Nincs más verzió ebben a csatornában.**

Az oldal nem jegyzi meg a választását: a futó verzió csatornáján indul. Egy stabil verzió telepítése után ismét a **Stabil** csatornán lesz, ezért a következő bétához újra válassza a **Béta** csatornát.

### Mielőtt régebbi verziót telepítene

Az oldal ezt írja: **Ez a verzió régebbi lehet**, ha nem tudja megállapítani, hogy a verzió újabb. Fejlesztői verziónál ez mindig így van.

1. **Először töltse le a beállításokat**: **Beállítások** > **Firmware**, **Beállításfájl**, [Beállítások letöltése](installation.md#beállítások-mentése-és-visszaállítása). Egy régebbi verzió elutasíthatja ezt a fájlt. Biztosan csak akkor tudja majd használni, ha már visszatért az újabb verzióra.
2. A telepítés után **ellenőrizze a korlátait és a védelmeit**. Egy régebbi verzió szó nélkül figyelmen kívül hagyja azokat a beállításokat, amelyeket nem ismer.
3. **Ha a Nova Ki módban marad, vagy nem fogadja el a jelszavát**, kapcsolja ki és be a töltőt a megszakítójával: visszatér az újabb verzió. A saját módjával tér vissza, például **Normál** módban, és elkezdhet tölteni. Ha leállítva akarja tartani, nyomja meg újra a **Ki** gombot, mielőtt kikapcsolja a töltőt, vagy húzza ki az autót. Ha az újabb verzió nem tér vissza, telepítse újra ezen az oldalon. Ehhez soha ne használja a [Wi-Fi-panel gombját](installation.md#a-wi-fi-panel-gombja) (a visszaállító gombot): az törli a beállításait.

**Nincs internet, vagy lassú a kapcsolat?** Használja a **Kézi frissítés** lehetőséget: a telefonjáról vagy számítógépéről így is [elküldheti a frissítőfájlt](installation.md#a-firmware-frissítése). A közzétett verziók a projekt [Kiadások oldalán](https://github.com/KipK/openevse-nova/releases) érhetők el. Például otthon töltse le a fájlt, majd küldje el a töltő saját Wi-Fi-hálózatán.

## Ha valami nem stimmel

[Keresse meg az üzenetet, és nézze meg, mit tegyen](troubleshooting.md).
