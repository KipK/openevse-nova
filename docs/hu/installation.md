[English](../en/installation.md) · [Minden útmutató](README.md)

# A töltő beállítása és karbantartása

[Mielőtt telepíti](#mielőtt-telepíti-novát) · [Első beállítás](#első-beállítás) · [Frissítések](#a-firmware-frissítése) · [Elveszett jelszó](#elveszett-telepítői-jelszó) · [A Wi-Fi-panel gombja](#a-wi-fi-panel-gombja)

> Az elektromos bekötést szakképzett villanyszerelő végzi. Novában beállított **maximális áramnak** egyeznie kell az áramkörrel: ha túl magas, a vezetékek túlmelegedhetnek.

## Mielőtt telepíti Novát

A töltőn még az eredeti firmware van? Kövesse a [Váltás Novára](switch-to-nova.md) útmutatót.

Új panel, vagy olyan töltő, amely már nem válaszol? Kövesse ezt az útmutatót: [A Nova telepítése USB-n](install-usb.md). A Nova webhelyének egyik oldala a böngészőből telepíti, fájl letöltése nélkül.

A töltőn két program van: Nova, és a **vezérlőé**, a panelé, amely az elektromos biztonságot kezeli. Novának **8.2.3-as vagy újabb** verziójú vezérlő kell. Ha az Öné régebbi, előbb frissíttesse: ezt Nova nem tudja elvégezni. Amint Nova fut, a verzió a **Beállítások** > **Töltő állapota** alatt látszik, a **Vezérlő firmware** sorban, és figyelmeztetés jelzi, ha túl régi.

Régebbi verziónál a töltés blokkolva maradhat. Vagy áramkimaradás után a töltés elindulhat, mielőtt Nova alkalmazná a beállításait: kártya, ütemterv, áramkorlát.

Ha egy régebbi töltő magától kezd tölteni a saját kijelzőjén beállított időzítő miatt, kapcsolja ki az időzítőt. Helyette használja Nova [ütemtervét](scheduled-charging.md).

## Első beállítás

Szükség van a bekapcsolt töltőre, egy telefonra vagy számítógépre, valamint az otthoni Wi-Fi nevére és jelszavára.

Új töltőn a beállítás angolul jelenik meg. Amint a töltő az otthoni Wi-Fi-hálózaton van, az ott megnyitott első oldal felajánlja [az Ön nyelvét](user-guide.md#válassza-ki-a-nyelvet).

1. A telefonja Wi-Fi-listájában válassza azt a hálózatot, amelynek neve `nova-`, majd még hat karakter, például `nova-a1b2c3`. Jelszava `openevse`. Ez a töltő saját Wi-Fi-hálózata, amelyet **access point** (hozzáférési pont) néven hívnak.
2. Gyakran magától megnyílik egy oldal. Nyomja meg az **Open in browser** (megnyitás böngészőben) vagy a **Continue here** (folytatás itt) gombot. Ha semmi nem nyílik meg, írja be a böngészőbe: `http://192.168.4.1`.
3. Nyomja meg a **Start setup** (beállítás indítása) gombot.
4. **Create the installer password** (telepítői jelszó létrehozása): 6 és 32 közötti karakter, ékezetek nélkül. Jegyezze fel: [az elveszett jelszót nehéz visszaállítani](#elveszett-telepítői-jelszó).
5. **Access-point password** (hozzáférési pont jelszava): a `openevse` lecseréléséhez írjon be saját jelszót, legalább 8 karakterből, és nyomja meg a **Confirm password change** (jelszómódosítás megerősítése) gombot. Vagy nyomja meg a **Skip this step** (lépés kihagyása) gombot.
6. **Installer maximum** (telepítői maximum): állítsa be a **Maximum current of the circuit** (az áramkör maximális árama) értéket, például 16 A-re. A **Phase count** (fázisok száma) alatt válassza a **Single-phase** (egyfázisú) vagy a **Three-phase** (háromfázisú) lehetőséget. Ha nem biztos benne, kérdezze meg a villanyszerelőt. Jelölje be az **I confirm commissioning.** (megerősítem az üzembe helyezést) opciót, és nyomja meg a **Save** (mentés) gombot.

   Ha egy autó csatlakoztatva van, a töltés körülbelül 60 másodperc múlva indulhat el.

7. **Connect to Wi-Fi** (csatlakozás Wi-Fi-hez): nyomja meg a **Scan** (keresés) gombot, válassza ki az otthoni hálózatot, írja be a jelszavát, és nyomja meg a **Connect** (csatlakozás) gombot. Ha a töltőt otthoni Wi-Fi nélkül szeretné használni, nyomja meg a **Skip this step** (lépés kihagyása) gombot: ekkor csak a saját Wi-Fi-hálózatán keresztül érheti el.
8. Jegyezze fel a megjelenő két címet. Majd nyomja meg a **Finish: switch off the setup network and open Nova on my network** (befejezés: beállító hálózat ki, Nova megnyitása a saját hálózatomon) gombot.
9. Ha az oldal nem tér vissza magától, csatlakoztassa a telefonját az otthoni Wi-Fi-hez, és nyissa meg a két cím egyikét.

![Az a lépés, ahol beállítja az áramkör maximális áramát és a fázisok számát](../images/en/setup.png)

## A telepítői jelszó

Ez védi a beállításokat. Írja be, és nyomja meg a **Feloldás** gombot. Az oldal újratöltése után is feloldva marad; új lapon újra kéri. Az oldalak 10 perc használat nélkül magától zárolódnak, és mindenképp egy óra után. Ha végzett, koppintson az oldal tetején lévő lakatra (**Zárolás**), különösen megosztott eszközön. 5 hibás jelszó után várnia kell, és minden alkalommal tovább.

## Melyik oldal kérjen jelszót

Kezdetben minden beállítási oldal jelszót kér, kivéve az **Ütemterv** oldalt. Ennek módosításához nyissa meg a **Beállítások** > **Hozzáférés** oldalt, vegye ki a pipát a **Védett oldalak** alatt lévő oldal mellől, írja be a telepítői jelszót, és nyomja meg a **Mentés** gombot. A **Hozzáférés**, az **Elektromos bekötés** és a **Biztonság** mindig kérik a jelszót.

Például hagyja nyitva a **Napelem** oldalt, hogy a családtagok jelszó nélkül is bekapcsolhassák a napelemes funkciót, és módosíthassák a beállításait. A **Töltés** képernyőn a **Napelem** mód kiválasztásához soha nincs szükség jelszóra.

**Bárki használhatja a jelszó nélkül elérhető oldalt**: a házi Wi-Fi-hálózatán vagy a töltő saját Wi-Fi-hálózatán lévő minden eszköz, és bárki az interneten, ha ott elérhetővé tette Novát. Mielőtt egy oldalt jelszó nélkül elérhetővé tesz:

- **Terheléskorlátozás**, **Napelem**, **Mérések**, **MQTT**: a hibás értékek miatt a terheléskorlátozás már nem védheti a főkismegszakítót.
- **Energiaszámláló**: bárki véglegesen nullázhatja az összeget, vagy módosíthatja az [árammérés kalibrálását](charger-settings.md#árammérés-kalibrálása), és a hibás értékek miatt a terheléskorlátozás és a túláram-ellenőrzés nem nyújthat már védelmet.
- **Hálózat**: valaki átkapcsolhatja a töltőt egy másik hálózatra. Ha ott egy gépnek ugyanaz a címe, mint az MQTT-brokerének, akkor az a gép megkapja a broker jelszavát.
- **Firmware**: bárki [újraindíthatja a vezérlőt](charger-settings.md#a-vezérlő-újraindítása), és bármilyen firmware telepíthető. Mindent megváltoztathat, az elektromos korlátokat és a biztonsági ellenőrzéseket is, kiolvashatja a Wi-Fi- és az MQTT-jelszavát, és akkor is megmaradhat, ha az oldalt újra védetté teszi.
- **A töltő saját Wi-Fi-je is számít.** Az otthoni Wi-Fi kiesésekor magától elindul, és bárki megtalálhatja a gyári jelszavát: `openevse`. Először ezt módosítsa a **Hálózat** oldalon.

A gyári visszaállítás az oldalról mindig jelszót kér.

A HTTP-n értékeket küldő mérőnek vagy okosotthon-rendszernek nincs szüksége jelszóra, csak egy [tokenre](home-meter.md#a-token), amelyet a **Beállítások** > **Hozzáférés** oldalon hoz létre.

## A firmware frissítése

A firmware maga Nova. A legegyszerűbb, ha [a töltő letölti](user-guide.md#a-nova-frissítése) (**Online frissítés**). Ha inkább Ön küldi el (**Kézi frissítés**), szükséges a **frissítőfájl** a töltő Wi-Fi-paneljéhez. A közzétett verziók a projekt [Kiadások oldalán](https://github.com/KipK/openevse-nova/releases) találhatók: a `nova-esp32-vX.Y.Z.bin` fájlt, ahol a `vX.Y.Z` a verzió. Minden panelhez ugyanaz a fájl való. Azok a fájlok, amelyek nevében `usb` szerepel, nem erre az oldalra valók. **Csak megbízható forrásból származó Nova-fájlt telepítsen.** Nova ellenőrzi a fájlt, de nem ellenőrzi a kiadó aláírását. Más firmware figyelmen kívül hagyhatja a maximális áramot.

1. Ha az autó tölt, nyomja meg a **Szünet** gombot.
2. Nyissa meg a **Beállítások** > **Firmware** oldalt. Oldja fel az oldalt, ha védett.
3. A **Kézi frissítés** alatt válassza ki a fájlt a **Firmware-fájl** mezőben.
4. Nyomja meg a **Telepítés áttekintése** gombot. A megnyíló ablakban, ha az oldal védett, írja be újra a telepítői jelszót, majd nyomja meg a **Firmware telepítése** gombot.
5. Várja meg, amíg Nova újraindul. Ne szakítsa meg az áramellátást.

A beállításai megmaradnak. Ha az új verzió nem indul el rendesen, a töltő visszavált az előzőre, és ezt mondja: **Sikertelen frissítés. Az előző verzió fut.**

Az eredeti firmware visszaállításához lásd: [Visszatérés az eredeti firmware-hez](switch-to-nova.md#visszatérés-az-eredeti-firmware-hez).

## Beállítások mentése és visszaállítása

A **Beállítások** > **Firmware** oldalon, a **Beállításfájl** alatt a beállításait fájlban tárolhatja a telefonján vagy a számítógépén, például a Wi-Fi-panel cseréje előtt.

**A fájlban van**: az ütemterv, a terheléskorlátozás, a napelem, a mérések, az autó, a fény, a kijelzőszöveg, az ébresztési beállítások és az áramkorlátja. **Nincs benne**: a jelszavak, a token, a hálózat, az MQTT-broker, a kártyák, a jelszót nem kérő oldalak, a vezérlő beállításai, az energiaösszeg és az előzmények. Mindezek ellenére a fájlt tartsa titokban: leírja az otthonát.

**Mentéshez** nyomja meg a **Beállítások letöltése** gombot.

**Visszaállításhoz**:

1. Új panelen először végezze el az [első beállítást](#első-beállítás), ugyanazzal a maximális árammal, fázisokkal és feszültséggel. Ha megváltoztatta a feszültséget, indítsa újra Novát. Ha MQTT-t használ, a brokert is állítsa be.
2. A **Töltés** képernyőn válassza a **Ki** lehetőséget.
3. A **Beállítások** > **Firmware** oldalon válassza ki a fájlt. Még semmi nem változik: az oldal felsorolja, mi fog megváltozni, például `power_limit_w: 9000 → 6000`. Ha nincs eltérés, ezt jelzi, és nincs **Visszaállítás** gomb.
4. Olvassa el a listát, elsősorban a terheléskorlátozást és a méréseket, majd nyomja meg a **Visszaállítás** gombot. Maradjon az oldalon, amíg az nem jelzi, hogy a beállítások visszaálltak.
5. Ha a mérője HTTP-n küldi az értékeket, hozzon létre tokent a **Beállítások** > **Hozzáférés** alatt, és adja oda a küldőnek. Nézze meg a **Beállítások** > **Mérések** oldalt: az értékeknek meg kell érkezniük, és helyesnek kell lenniük. Ha használ [kapott teljesítménykorlátot](home-meter.md#kapott-teljesítménykorlát), küldje el újra: addig csak a saját korlátja érvényes. Az **Érvényes teljesítménykorlát** a **Terheléskorlátozás** alatt mutatja.
6. Válassza ki újra a módot a **Töltés** képernyőn.

**Ha a visszaállítás félúton megáll**, az oldal megmondja, melyik beállításnál. Ami addig elküldődött, megmarad, a többi a régi marad. Ellenőrizze, hogy a töltő még mindig **Ki** módban van, javítsa, amit az üzenet jelez, majd válassza ki újra a fájlt: csak a hiányzó rész küldődik el.

## Újrakezdés

Ha ismeri a jelszót, a **Firmware** oldalon, az **Újraindítás és visszaállítás** alatt található **Gyári visszaállítás** minden beállítást, jelszót, kártyát, energiaösszeget és az [előzményeket](user-guide.md#előzmények) törli. Ehhez meg kell adnia a jelszót, és be kell írnia: `factory-reset`. A hozzáadott nyelvek megmaradnak. Ezután végezze el újra az [első beállítást](#első-beállítás). Ha a **Töltés** képernyőn ezután szünet látszik, koppintson a **Folytatás** gombra.

## Elveszett telepítői jelszó

A jelszót az oldalról nem lehet sem megtekinteni, sem módosítani, és a jelszó nélkül elérhető oldalak sem segítenek: a **Hozzáférés** továbbra is jelszót kér. A töltőt a [Wi-Fi-panelja gombjával](#a-wi-fi-panel-gombja) kell törölni, majd újra el kell végezni az [első beállítást](#első-beállítás). Minden beállítás elveszik.

Ugyanez a gomb segít, ha Nova azt jelzi, hogy a telepítői azonosító adatok nem olvashatók. De ha Nova a **A tárhely csak olvasható** üzenetet is mutatja, ne nyissa ki emiatt a töltőt: a gomb nem tud semmit törölni. Ebben az esetben, vagy ha a gomb nem működik, a Wi-Fi-panelt USB-n számítógéphez kell csatlakoztatni, törölni kell, és [újra telepíteni Novát](install-usb.md).

## A Wi-Fi-panel gombja

A Wi-Fi-panelen külön kis gomb van, gyakran `BOOT` vagy `GPIO0` jelöléssel. Ez nem a töltő elején lévő gomb.

> **Veszély: hálózati feszültség.** Ez a gomb a töltőn belül van, amelyet ki kell nyitni: ezt hagyja képzett villanyszerelőre. Csak akkor működik, ha a töltő be van kapcsolva, így a feszültség alatt álló részek elérhetők.

A panel színes jelzőfénye villogva vezet. Ha [Nova ír a töltő kijelzőjére](user-guide.md#a-töltő-kijelzője), az is megmondja, mit kell tenni.

### A töltő saját Wi-Fi-jének bekapcsolása

Például új routert használ, és a töltő már nincs a hálózatán.

1. Tartsa nyomva a gombot körülbelül 3 másodpercig: a jelzőfény 2 másodpercenként **egy villanást** ad.
2. Engedje el. A `nova-` hálózat néhány másodpercen belül megjelenik, és 5 percig marad. Az otthoni Wi-Fi egy pillanatra megszakadhat.
3. Csatlakozzon hozzá, nyissa meg a `http://192.168.4.1` címet, majd a **Beállítások** > **Hálózat** oldalt.

Semmi nem törlődik, a jelszavak ugyanazok maradnak. Ez alatt az 5 perc alatt bárki a közelben, aki ismeri ennek a Wi-Fi-nek a jelszavát, használhatja a [jelszó nélkül elérhető oldalakat](#melyik-oldal-kérjen-jelszót).

### Minden törlése

Ez minden beállítást, jelszót, kártyát, energiaösszeget és az előzményeket véglegesen törli. Ehhez a töltőnek nincs szüksége a jelszavára. A töltőből kivett, a vezérlője nélkül táplált panelen is működik.

1. Húzza ki az autót.
2. Tartsa nyomva a gombot körülbelül 12 másodpercig, amíg a jelzőfény 2 másodpercenként **két villanást** nem ad, majd engedje el. Még semmi nem törlődik.
3. A jelzőfény **három villanást** ad. 10 másodpercen belül tartsa újra nyomva a gombot 3 másodpercig, majd engedje el. A megszakításhoz ne tegyen semmit.
4. Ne nyúljon újra a gombhoz, amíg a töltő újra nem indult.
5. Végezze el az [első beállítást](#első-beállítás) **azonnal**: addig a töltő Wi-Fi-hálózata a gyári jelszavát, az `openevse`-t használja, és bárki a közelben kiválaszthatja a telepítői jelszót.
6. Ha a **Töltés** képernyőn ezután szünet látszik, koppintson a **Folytatás** gombra az első töltés előtt.

Ha a töltő 2 perc után nem indult újra, kapcsolja ki, majd vissza be a kismegszakítóval. Ha ezután az első beállítást kéri, akkor törlődött. Ha nem, akkor elutasította: az autó be volt dugva, hiba látszott, frissítés futott, a tárhely csak olvasható volt, vagy a töltő vezérlője nem válaszolt. Ekkor **Ki** módban lehet: válassza ki újra a módot, és autó nélkül kezdje elölről. Ha még mindig elutasítja, csak a fent leírt USB-s módszer marad.

## Ha valami nem stimmel

| Mit lát | Valószínű ok | Mit tegyen |
|---|---|---|
| Visszatért a `nova-` Wi-Fi-hálózat | A töltő egy percnél tovább nem éri el az otthoni Wi-Fi-t | Ellenőrizze a routert. Hálózatváltáshoz csatlakozzon a `nova-` hálózathoz, nyissa meg a `http://192.168.4.1` címet, majd a **Beállítások** > **Hálózat** oldalt |
| A töltő nincs a hálózatán, és a `nova-` sincs meg | A töltő másik hálózaton van, vagy nem található | Kapcsolja be a saját Wi-Fi-jét a [Wi-Fi-panel gombjával](#a-töltő-saját-wi-fi-jének-bekapcsolása) |
| Csak egy hiba jelenik meg: `origin_rejected` | Olyan nevet használ, amelyet Nova nem ismer | Nyissa meg Novát az IP-címével, majd a **Beállítások** > **Hálózat** > **További gépnevek** alatt adja hozzá a nevet, és indítsa újra |
| **Telepítői beállítások nem olvashatók** | A tárolt beállítások sérültek | Állítsa be újra az áramkör maximális áramát |

A napi problémákért lásd a [hibaelhárítási útmutatót](troubleshooting.md).

## Beállítások

![A Beállítások képernyő](../images/en/settings.png)

| A Beállítások képernyőn | Mit talál ott | Kér jelszót |
|---|---|---|
| **Töltő állapota** | összes energia, hőmérséklet, [töltődiagnosztika](troubleshooting.md#töltődiagnosztika), hálózat, verziók, figyelmeztetések | nem |
| **Preferenciák** (magán a képernyőn) | **Nyelv** ([nyelv hozzáadása vagy eltávolítása](user-guide.md#válassza-ki-a-nyelvet)) és **Téma**: **Automatikus**, **Világos** vagy **Sötét** | nem |
| **Töltés** > **Ütemterv** | [töltés a kiválasztott órákban](scheduled-charging.md) | kezdetben nem |
| **Töltés** > **Napelem** | [töltés a napelemes többlettel](solar-charging.md) | kezdetben igen |
| **Töltés** > **Terheléskorlátozás** | [a főkismegszakító védelme](load-shedding.md) | kezdetben igen |
| **Töltés** > **Autó** | [az autó akkumulátora és hatótávja](vehicle.md) | kezdetben igen |
| **Kapcsolatok** > **Hálózat** | otthoni Wi-Fi, hozzáférési pont jelszava, a töltő neve (**Gépnév**), **Időszerver (SNTP)**; **További gépnevek** | kezdetben igen; a további gépneveknél mindig |
| **Kapcsolatok** > **MQTT** és **Mérések** | [az otthoni mérő](home-meter.md) | kezdetben igen |
| **Töltő** > **Elektromos bekötés** | [a három maximális áram, a feszültségszint, a kábelérzékelés](charger-settings.md), **Fázisok száma**, **Fázisonkénti feszültség** (Európában 230 V, az USA-ban 240 V) | mindig |
| **Töltő** > **Biztonság** | [a töltő biztonsági ellenőrzései és hibaszámlálói](charger-settings.md#biztonság) | mindig |
| **Töltő** > **Energiaszámláló** | összes energia; a **Vezérlő összegének importálása** átveszi azt, amit a töltő addig számolt; a **Számláló nullázása** véglegesen nullára állítja; [árammérés kalibrálása](charger-settings.md#árammérés-kalibrálása) | kezdetben igen |
| **Töltő** > **Fény és kijelző** | [a töltő fényének fényereje](user-guide.md#a-töltő-fénye) és nyugalmi állapota, [a kijelző szövege](user-guide.md#a-töltő-kijelzője) és [típusa](charger-settings.md#kijelző-típusa) | kezdetben igen |
| **Töltő** > **Firmware** | verziók, [frissítés](#a-firmware-frissítése), [a vezérlő újraindítása](charger-settings.md#a-vezérlő-újraindítása), **Nova újraindítása**, **Gyári visszaállítás**, [beállításfájl](#beállítások-mentése-és-visszaállítása) (mindig kér jelszót) | kezdetben igen |
| **Töltő** > **Hozzáférés** | telepítői jelszó, [melyik oldal kér jelszót](#melyik-oldal-kérjen-jelszót) | mindig |

A feszültség, a nevek és az időszerver az újraindítás után lépnek életbe: a **Nova újraindítása** gomb ugyanazon az oldalon van.

A **Fejlesztő** oldalra a töltő használatához nincs szükség. Az oldal jelszava a [telepítői jelszó](#a-telepítői-jelszó).
