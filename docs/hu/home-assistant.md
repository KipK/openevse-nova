[English](../en/home-assistant.md) · [Minden útmutató](README.md)

# Nova a Home Assistantben

A Home Assistant megjelenítheti a töltőt, és vezérelheti, ha engedélyezi. Semmi nem kerül hozzáadásra, amíg be nem kapcsolja.

Ez az oldal arról szól, hogyan jelenítse meg a töltőt a Home Assistantben. Ha csak mérő- vagy autóadatokat szeretne küldeni MQTT nélkül, lásd: [Értékek küldése HTTP-n](home-meter.md#értékek-küldése-http-n).

## Bekapcsolás

Szükséges a Home Assistant **MQTT** integrációja, és Nova [ugyanahhoz a brokerhez csatlakoztatva](home-meter.md#csatlakozás-a-brokerhez).

1. Novában nyissa meg a **Beállítások** > **MQTT** oldalt a telepítői jelszóval.
2. Jelölje be a **Home Assistant** opciót, és nyomja meg a **Mentés** gombot.
3. 30 másodpercen belül a Home Assistant egy új eszközt mutat a **Beállítások** > **Eszközök és szolgáltatások** > **MQTT** alatt. Neve megegyezik a töltőjének nevével.

Ha a töltőt a Home Assistantből is vezérelni szeretné, jelölje be a **Parancsok fogadása** opciót is. **Aki közzé tud tenni a brokeren, vezérelheti a töltést.** Tartsa a brokert a házi hálózatán, jelszóval védve. A kapcsolatot [titkosíthatja](home-meter.md#a-kapcsolat-titkosítása) is.

Ha a terheléskorlátozás vagy a napelemes töltés be van kapcsolva, mentés előtt olvassa el [ezt](#mielőtt-módosít-egy-beállítást).

## A műszerfal-kártya

A [**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) a töltőt mutatja, és egy műszerfalról vezérli: állapot, teljesítmény, áramkorlát, mód, Boost, töltési korlát. Ön választja ki a töltőt, a kártya a többit megtalálja.

<img src="../images/home-assistant-card.png" alt="A kártya: napelemes töltés 2,5 kW-tal, akkumulátor 64%-on 80%-os korláttal, áramcsúszka, mód, szünet és Boost" width="320">

Home Assistant 2026.11 vagy újabb verzió kell hozzá, és a telepítéshez rendszergazda-fiók.

1. A Home Assistantben nyissa meg a **Beállítások** > **Marketplace** > **Hozzáadás hivatkozásból** menüpontot.
2. Illessze be a `https://github.com/KipK/openevse-nova-card` címet, adja hozzá, majd telepítse az **OpenEVSE Nova Card** kártyát.
3. Töltse újra az oldalt. A műszerfalon adja hozzá az **OpenEVSE Nova** kártyát, és válassza ki a töltőjét.

A **Parancsok fogadása** nélkül a kártya csak megjelenít. A kártya értelmezéséhez, vagy ha valami nem működik, lásd [a kártya útmutatóját](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Mi jelenik meg

Az elnevezések angolul vannak, a Home Assistant nyelvétől függetlenül. Ha a töltőnek nincs áramellátása vagy hálózata, mindegyik nem elérhetőnek látszik.

- **Töltés**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Korlátok és módok**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Ha a napelemes töltés be van kapcsolva**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Ha a terheléskorlátozás be van kapcsolva**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **A kettő bármelyike esetén**: Grid power.
- **[Autó-topicokkal](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, továbbá a két beállítás: Session battery limit és Session range limit.
- **Ha [kártya szükséges](badges.md)**: Badge access, Start without badge allowed. A kártya nevét vagy számát soha nem adja meg.
- **Ha az ütemterv be van kapcsolva**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Az idősávokat Novában kell módosítani, nem a Home Assistantben.

A **Charge enabled** ki van kapcsolva, ha a töltés addig áll, amíg Ön nem lép közbe: **Ki** mód, szünet, más általi leállítás, elért töltési korlát, vagy olyan autó, amely [az Indításra vár](user-guide.md#minden-töltést-ön-indítson-el). Bekapcsolva marad, amíg Nova csak várakozik, például az ütemtervre vagy a napsütésre.

A **Current limit** az Ön által beállított érték. A **Permitted current** az, amit Nova most megenged, a **Limited by** pedig megmondja, miért. A **Current** az, amennyit az autó ténylegesen felvesz.

A **Total energy** hozzáadható az Energia műszerfalhoz.

## Példa: értesítés, amikor leáll a töltés

Hozzon létre új automatizálást, nyissa meg YAML-ként, és illessze be ezt. Cserélje le a két entitásazonosítót a sajátjára: az eszköz oldalán kattintson a **Charging** elemre, majd a fogaskerékre, és másolja ki az **Entitás azonosító** értékét. Ugyanezt tegye a **Session energy** elemmel. Cserélje le a `notify.mobile_app_my_phone` részt a telefonjára.

```yaml
alias: Car stopped charging
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charging stopped: {{ states('sensor.nova_a1b2c3_session_energy') }} kWh added.
```

## Parancsok fogadása

A **Parancsok fogadása** bejelölésével ezek is megjelennek:

- A **Charge enabled** kapcsolóvá válik: a kikapcsolás szünetelteti, a bekapcsolás folytatja. Ha Nova nem hajlandó folytatni, a kapcsoló kikapcsolt marad, és a **Command refused** megmondja, miért. Ne használjon olyan automatizálást, amely folyamatosan bekapcsolja: az eltörölné az elért töltési korlátot, és a töltés újra elindulna. Ha a töltőnek hibája van, a **Status** értékére hagyatkozzon, ne erre a kapcsolóra. Ha a töltőhöz kártya kell, a töltés csak akkor indul, ha engedélyezett az [indítás kártya nélkül](badges.md#indítás-kártya-nélkül).
- **Boost until unplugged**, **Stop Boost**, **Clear session limit**: gombok.
- **Temporary limit command**: áramerősség mA-ben, egy szóköz, majd az időtartam másodpercben (1 perctől 24 óráig). A `8000 7200` 8 A-t jelent 2 órára. A `0` törli. A töltő óráját be kell állítani. Ez a mező akkor is mutathatja az utoljára elküldött parancsot, ha azt elutasították: az eredményt a **Temporary limit** és a **Temporary limit left** mezőben nézze meg.
- **Command refused**: esemény, amely megmondja, miért nem lett alkalmazva egy parancs.

Öt értékből módosítható beállítás lesz: **Charging mode** (lista), **Current limit** (6 A-től a telepítői maximumig), **Boost time**, **Session energy limit** és **Session time limit**. Az utolsó háromnál a `0` azt jelenti, hogy nincs korlát. Egyébként a Boostnál legalább 15 percet, az energiánál 1 kWh-t, az időnél 5 percet használjon. Ha a telepítői maximum 6 A alatt van, a **Current limit** nem módosítható.

Az [autó-topicokkal](vehicle.md) a **Session battery limit** (%) és a **Session range limit** (km vagy mérföld) az adott értéknél állítja le a töltést. A `0` azt jelenti, hogy nincs korlát. Korlátot nem lehet beállítani, amíg Nova nem kapja meg az autó értékét. A **Parancsok fogadása** bejelölése vagy kivétele ezt a két beállítást is lecseréli.

Nova és a telepítő korlátai továbbra is érvényesek. Telepítői beállítás nem módosítható.

**Ha bejelöli vagy kiveszi a Parancsok fogadása jelölést**, ez az öt érték és a **Charge enabled** új entitásokkal helyettesítődik. Az Ön által adott nevek és az őket használó automatizálások elvesznek: utána ellenőrizze az automatizálásait. Ezért döntsön még az elején.

### Ideiglenes korlát két csúszkával

Hozzon létre egy szkriptet, nyissa meg YAML-ként, és illessze be ezt. Cserélje le az azonosítót a **Temporary limit command** entitás azonosítójára, a `16`-ot pedig a saját maximumára.

```yaml
alias: Nova temporary limit
fields:
  current:
    name: Current
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Duration
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Futtatáskor a Home Assistant az áramerősséget és az időtartamot kéri.

## Jó szokások

- **Egy parancs elveszhet**, üzenet nélkül, például az **MQTT** beállítások mentése közben. Fontos parancs után ellenőrizze a **Status** értékét. Rossz hálózaton a parancs akár 45 másodperccel később is megérkezhet.
- A [nyelv hozzáadása](user-guide.md#válassza-ki-a-nyelvet) legfeljebb 30 másodpercre megállítja az MQTT-t. A töltő ekkor nem elérhetőnek látszik, és az ekkor küldött parancs elvész.
- **Ne küldje újra és újra ugyanazt a töltési korlátot.** Minden alkalommal nullától indul a számlálás, így előfordulhat, hogy a töltés soha nem éri el a korlátot.
- **Ne módosítsa folyamatosan a módot vagy az áramkorlátot** (néhány másodpercenként vagy percenként, egész nap). Minden változtatás a töltő memóriájába íródhat, amely elhasználódik.
- **Ha a leállítást elutasítják** (a **Command refused** `busy` vagy `outcome_unknown` üzenetet mutat), ellenőrizze a **Status** értékét. Ha az autó még tölt, küldje el újra.
- Ha maga küld parancsokat, soha ne állítsa be a `retain` jelölést. Nova figyelmen kívül hagyja a megőrzött parancsokat, de MQTT 3.1.1 esetén egy régi parancs újnak látszva visszatérhet, például két összekapcsolt broker esetén.

## Mielőtt módosít egy beállítást

Az **MQTT** beállítások mentésekor (ez a két jelölőnégyzet is ide tartozik) Nova elfelejti a mérőértékeket, és újracsatlakozik. Ha a terheléskorlátozás be van kapcsolva, a töltés a beállításai szerint szünetel vagy 6 A-re csökken, amíg új értékek nem érkeznek. Ez egy percnél is tovább tarthat. Ugyanez történik a napelemes töltéssel is. Válasszon olyan időpontot, amikor ez nem számít.

## Ha a brokernek hozzáférési szabályai vannak

Ezt a részt kihagyhatja, ha a Mosquitto bővítményt az alapértelmezett beállításaival használja.

Cserélje le a `nova/garage` részt az **MQTT** oldal **A közzétett értékek alaptopicja** mezőjének értékére. Novának a következőkre van szüksége:

- írnia kell a `nova/garage/#` és a `homeassistant/#` topicba;
- olvasnia kell a `nova/garage/set/+` (parancsok) és a `homeassistant/status` topicot;
- olvasnia kell a [mérési topicokat](home-meter.md#a-mérések-kiválasztása) és az [autóra vonatkozó topicokat](vehicle.md#ha-a-broker-elutasít) is, ha használja őket.

Egy Mosquitto hozzáférési fájlhoz:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Ha a parancsok nem hatnak, ellenőrizze, hogy a `set/+` olvasása engedélyezett-e. A Mosquitto erre nem ad üzenetet; más brokerek esetén Nova oldalán ez jelenhet meg: `A broker nem engedi át a parancsokat.` A mérések továbbra is működnek. Ha ehelyett a kapcsolat folyamatosan bomlik, vegye ki a pipát a két jelölőnégyzetből, vagy javítsa a szabályokat.

MQTT 3.1.1 esetén a parancs-topicon 512 bájtnál nagyobb üzenet megszakítja a kapcsolatot. Ha megőrzött üzenet volt, törölje a brokeren.

A parancs-topicok a `nova/garage/set/` alatt: `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (küldje `ON`-t a folytatáshoz, `OFF`-ot a szüneteltetéshez), valamint `boost`, `stop_boost`, `clear_session_limit` (küldje `PRESS`-t). A `mode` a `normal`, `off`, `solar` vagy `scheduled` értéket veszi fel. A többi a nevében szereplő mértékegységben (mA, s, Wh, %) egész számot vesz fel, a `session_limit_range` pedig a hatótávnál választott mértékegységben (km vagy mérföld); a `temporary_limit` mA-t, egy szóközt, majd másodperceket vesz fel.

## Minden eltávolítása

1. Tartsa bekapcsolva az MQTT-t. A **Beállítások** > **MQTT** oldalon vegye ki a pipát a **Home Assistant** (és a **Parancsok fogadása**) mellől, majd nyomja meg a **Mentés** gombot.
2. Várjon 30 másodpercet: az eszköz eltűnik a Home Assistantből.

Ha marad (közben a töltő újraindult), jelölje be a **Home Assistant** opciót, mentsen, majd vegye ki a pipát, és mentsen újra.

Ha előbb kikapcsolta az MQTT-t, másik brokerre váltott, kicserélte a töltőt vagy visszaállította, törölje az eszközt a Home Assistantben: **Beállítások** > **Eszközök és szolgáltatások** > **MQTT**, nyissa meg az eszközt, majd a menüjében a **Törlés** lehetőséget.
