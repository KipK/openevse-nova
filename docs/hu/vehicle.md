[English](../en/vehicle.md) · [Minden útmutató](README.md)

# Az autóm akkumulátora

[Nem folytatódik a töltés szünet után?](#a-töltés-nem-folytatódik) A két lehetőség MQTT nélkül is működik.

Nova meg tudja mutatni az autó akkumulátorának töltöttségét vagy hatótávját, és a töltést 80%-nál vagy 300 km-nél le tudja állítani.

Nova nem beszél az autóval. Az értékeket valaminek otthon már ismernie kell, például az autó Home Assistant-integrációjának vagy a TeslaMate-nek, és ezeket MQTT-n vagy [HTTP-n keresztül](#értékek-küldése-http-n) kell elküldenie.

## Mire van szükség

- Nova [csatlakoztatva az MQTT-brokerhez](home-meter.md#csatlakozás-a-brokerhez), vagy [token a HTTP-hez](home-meter.md#a-token).
- MQTT-n minden meglévő értékhez egy **topic** (üzenetnév). Minden üzenet csak egy számot tartalmaz.

| Érték | Küldje | Példa |
|---|---|---|
| Akkumulátor töltöttsége | százalék, 0 és 100 között | `62` |
| Hatótáv | km vagy mérföld, 0 és 2000 között | `312.5` |
| Hátralévő töltési idő | **másodperc** | `5400` 1 óra 30 percre |
| Az autó saját töltési korlátja | százalék, 0 és 100 között | `90` |

Mind a négy opcionális. Ne küldjön szöveget, mértékegységet vagy JSON-t: a `62 %` és a `{"level": 62}` nem olvasható be.

## Topicok beállítása

1. Novában nyissa meg a **Beállítások** > **Autó** oldalt a telepítői jelszóval.
2. Minden meglévő értéknél válassza a **Forrás** > **MQTT** lehetőséget, és adja meg a topicot, például `car/soc` és `car/range`. HTTP-hez válassza a **HTTP**-t, lásd [lentebb](#értékek-küldése-http-n).
3. Hatótávnál válassza a **km**-t vagy a **mi**-t, attól függően, melyik mértékegységet használja a küldője. Nova nem vált át.
4. Nyomja meg a **Mentés** gombot.

Ha az MQTT be van kapcsolva, a mentés után Nova újracsatlakozik a brokerhez. Ha a terheléskorlátozás be van kapcsolva, és a mérő MQTT-n küld értékeket, a töltés rövid időre szünetelhet.

## Értékek küldése a Home Assistantből

Hozzon létre új automatizálást, nyissa meg YAML-ként, és illessze be ezt. Cserélje le a két érzékelő nevét az autójáéra.

```yaml
alias: Send my car to Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.my_car_battery' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Akkor küld értéket, amikor az megváltozik, és kihagyja az `unavailable` és az `unknown` állapotot.
- A `retain: true` lehetővé teszi, hogy a broker megőrizze az utolsó értéket, így Nova újraindítás után is megmutatja.

### Hátralévő idő

Nova csak **töltés közben** mutatja, amint az autó új értéket küld. Egyébként a Home Assistantben ismeretlen, még akkor is, ha a broker megtartott egy régi értéket: az már nem lenne helyes.

Nova **másodperceket** vár. Ha az autó **órákat** ad, hozzon létre egy **második** automatizálást csak a hátralévő időre, az elsőt pedig ne módosítsa:

```yaml
alias: Send my car’s time left to Nova
triggers:
  - trigger: state
    entity_id: sensor.my_car_time_to_full
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Ezután adja meg a `car/time_left` topicot Novában.

### TeslaMate-tel

A TeslaMate már számként küldi a `battery_level`, az `est_battery_range_km` és a `charge_limit_soc` értékeket: ezek topicjait adja meg Novában. A `time_to_full_charge` órában van. Ezt az alábbi automatizálással alakítsa át, majd adja meg a `car/time_left` topicot Novában:

```yaml
alias: Send TeslaMate time left to Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Értékek küldése HTTP-n

Először [hozzon létre tokent](home-meter.md#a-token), majd a **Beállítások** > **Autó** oldalon minden értéknél válassza a **HTTP**-t, és nyomja meg a **Mentés** gombot. Olvassa el a HTTP-ről és a tokenről szóló figyelmeztetést.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

A mezők: `soc_pct` (akkumulátor, %), `range_km` vagy `range_mi` (az oldalon választott mértékegység), `charge_time_left_s` (**másodperc**) és `charge_limit_pct` (%). Tizedes értékek is elfogadottak. Ha az autó már nem ad értéket, küldjön `null`-t: Nova azonnal megszünteti a megjelenítését.

**Csak változáskor küldjön értéket.** Az ismételt régi érték újnak látszik, és túl korán leállíthatja a töltést. Az oldalon ellenőrizze az értéket és a korát.

### Home Assistantből

Tegye a tokent a `secrets.yaml` fájlba, ahogy [a mérőnél](home-meter.md#home-assistantből), és ezt adja a `configuration.yaml` fájlhoz:

```yaml
rest_command:
  nova_car:
    url: "http://<charger address>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Ha már van `rest_command:` sora, csak az alatta lévő részt adja hozzá. Indítsa újra a Home Assistantet, majd hozza létre ezt az automatizálást a két érzékelőjével:

```yaml
alias: Send my car to Nova over HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.my_car_battery' else 'range_km' }}"
mode: queued
```

Akkor küld értéket, amikor az megváltozik, `null`-t, amikor `unavailable` vagy `unknown` lesz, és az üzeneteket egymás után küldi. Mérföld esetén írjon `range_mi`-t.

A töltő újraindítása vagy a beállításai mentése után az érték a következő változáskor tér vissza.

## Mit lát

Amíg az autó csatlakoztatva van, a **Töltés** képernyő az akkumulátor töltöttségét mutatja, ha pedig nincs, a hatótávot. A **Részletek** minden értéket és annak érkezési idejét mutatja.

A szürkített érték egy óránál régebbi, vagy ismeretlen korú. Ha 24 órán át nem érkezik új adat, Nova már nem mutatja. A kihúzás nem törli az értékeket.

**Egy autó töltőnként.** Nova nem tudja megkülönböztetni, melyik autó van csatlakoztatva. Két autó esetén a topicoknak annak az autónak kell szólniuk, amelyik tölt.

## Leállás akkumulátor-töltöttségnél vagy hatótávnál

1. Nyissa meg a **Töltési korlát** > **Ez a töltés** lehetőséget.
2. Válassza az **Akkumulátor** vagy a **Hatótáv** lehetőséget. Csak akkor jelennek meg, ha Novának van értéke.
3. Adja meg az értéket, és koppintson az **Alkalmazás** gombra.

A képernyőn például **62 / 80%** látszik. A kihúzás törli a korlátot. Ha az autó saját korlátja alacsonyabb, akkor az autó áll le előbb.

Ha az autó elhallgat, **a töltés folytatódik**. A korlát kényelmi funkció: az autó az akkumulátorát akkor is védi.

## Amikor a korlát nem állítja le a töltést, vagy későn

Nova csak a csatlakoztatás után küldött **új** értékre állítja le a töltést.

- **Az autó ritkán jelent**, vagy alszik. A töltés a következő jelentésnél áll le, ami akár jóval a korlát fölött lehet.
- **Az autó a régi értéket ismétli.** 85%-os állapotban csatlakoztatva, 80%-os korláttal a töltés csak akkor áll le, ha az autó másik számot jelent, például 86%-ot. A képernyőn ez áll: **Várakozás az autó új adatára**.
- **Nova most csatlakozott újra a brokerhez.** A broker ekkor visszaadott értéke (a `retain: true` miatt megőrzött) megjelenik, de soha nem állítja le a töltést. Az új üzenetek igen.
- **A hatótáv mértékegységét megváltoztatták.** Törölje a korlátot, és állítsa be újra.

A **Folytatás korlát nélkül** után nem marad korlát. Ha egy automatizálás újra és újra beállítja a korlátot, az újra leállítja a töltést.

Egy automatizálás csak **egy korlátot** ismételgessen. Ha 80%-ot és 300 km-t is ismétel, mindkettő felülírja a másikat: a leállt töltés újra elindul, majd újra leáll.

## Ha a broker elutasít

Ha a brokernek hozzáférési szabályai vannak, engedélyezze Novának, hogy minden autó-topicot **olvasson**. Egy Mosquitto hozzáférési fájlhoz:

```text
user nova
topic read car/soc
topic read car/range
```

Az elutasított topicot a **Beállítások** > **Autó** oldalon, a saját sorában jelöli meg a rendszer.

MQTT 3.1.1 esetén az 512 bájtnál nagyobb üzenet megszakítja a kapcsolatot, és a terheléskorlátozás ekkor lassíthatja vagy szüneteltetheti a töltést. Ha megőrzött üzenet volt, törölje a brokeren, vagy ürítse ki a topicot Novában.

## A töltés nem folytatódik

Az ottani harmadik kapcsoló, a **Kézi indítás**, más dolog: lásd [Indítsa el maga a töltéseket](user-guide.md#minden-töltést-ön-indítson-el).

Ha a töltés rendesen folytatódik, hagyja mindkét opciót kikapcsolva. Egyébként először nézze meg az autó saját időzítőjét és töltési korlátját. Ha az autó csak akkor indul újra, amikor feloldja vagy újra bedugja, lehet, hogy elaludt.

A **Beállítások** > **Autó** oldalon egyszerre csak egy opciót próbáljon ki. Nyomja meg a **Mentés** gombot a kapcsolók alatt. A változtatások azonnal érvényesek lesznek, MQTT nélkül is.

- **Autó felébresztése**. Ha Nova folytatni próbálja a töltést, az autó pedig egy percig nem kér áramot, Nova szünetet tart, rövid időre megszakítja a jelet az autó felé, majd újra áramot kínál. A megszakítás az első próbánál 10 másodpercig, a másodiknál 30 másodpercig tart. A töltő minden megszakítás alatt „Disabled” (magyar nyelvű kijelzőn „Letiltva”) szöveget mutathat. Napelem módban minden próba újra megvárja az elegendő napsütést.
- **Rövid töltés bedugáskor**. Ha az autónak napsütésre vagy ütemezett idősávra kellene várnia, Nova a várakozás előtt 30 másodpercre legfeljebb 8 A-t kínál. **Ez hálózati áramot is igénybe vehet**, akár a megszokott időn kívül is. A következő bedugásnál próbálja ki ezt a lehetőséget. A kézi szünet és a terheléskorlátozás továbbra is érvényes.

Az eredmény az autótól függ. Két sikertelen próba után a **Töltés** képernyőn ez áll: „Az autó nem kér áramot: lehet, hogy tele van, alszik, vagy saját időzítője fut.” Lehet, hogy teljesen fel van töltve, a saját időzítőjére vár, vagy alszik.

Kérjük, [jelentse eredményeit a GitHubon](https://github.com/KipK/openevse-nova/issues), akkor is, ha egyik lehetőség sem segített. Írja le az autó típusát és évjáratát, a töltési módot, azt, ami szüneteltette a töltést, és meddig, a bekapcsolt lehetőségeket, valamint azt, hogy a töltés az első, a második próbálkozásra vagy egyáltalán nem folytatódott-e.
