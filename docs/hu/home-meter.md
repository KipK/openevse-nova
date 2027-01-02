[English](../en/home-meter.md) · [Minden útmutató](README.md)

# A villanyóra csatlakoztatása Novához

Ez az útmutató az okosotthon beállítását végző személynek szól. Ha a töltést a beállítások módosítása nélkül szeretné megérteni, lásd a [Terheléskorlátozás](load-shedding.md) vagy a [Napelemes töltés](solar-charging.md) részt.

> Ellenőrizze az értékeket, mielőtt bekapcsolja a terheléskorlátozást vagy a napelemes töltést.

Az okosotthon-rendszer kétféleképpen küldhet értékeket: **MQTT**-n, vagy **HTTP**-n (broker nélkül). A **Beállítások** oldalon a telepítői jelszóval [csatlakoztassa az MQTT-t](#csatlakozás-a-brokerhez) vagy [hozzon létre tokent a HTTP-hez](#értékek-küldése-http-n), majd [válassza ki a méréseket](#a-mérések-kiválasztása). Ellenőrizze, hogy az értékek rendszeresen érkeznek-e, mielőtt a **Terheléskorlátozás** vagy a **Napelem** oldalra lép.

## Melyik példa illik a beállításához?

- [Mérők, amelyek már MQTT-n számokat küldenek](#magától-küldő-mérők)
- [Linky a Home Assistanttel](#home-assistant-automatizálás) és [változtatások napelemekhez](#linky-napelemekkel)
- [Házi akkumulátor vagy napelemek a Home Assistanttel](#akkumulátor--és-panelértékek-küldése-a-home-assistantből)
- [Napelem nulla betáplálással](#nulla-betáplálás)
- [Küldés HTTP-n, MQTT nélkül](#értékek-küldése-http-n)
- [Mérő, amely „korláttúllépést” jelez](#korláttúllépés-jelzésének-küldése)

Az **MQTT** lehetővé teszi, hogy az eszközök üzeneteket cseréljenek. A **broker** továbbítja azokat. Minden értéknek van neve, a **topicja**, például `nova/meter/grid_power`. A broker a **megőrzött** (retained) üzeneteket tárolja, és kapcsolódáskor újra elküldi őket.

## Csatlakozás a brokerhez

1. Nyissa meg a **Beállítások** > **MQTT** oldalt, és jelölje be az **MQTT bekapcsolása** opciót.
2. Írja be a **Broker címe (IP-cím vagy DNS-név, nem .local)** mezőbe, például `192.168.1.10`, és a **Broker portja** mezőbe (a legtöbb otthonban `1883`). A Mosquitto bővítménynél a cím a Home Assistant címe.
3. Ha a broker kéri, töltse ki a **Felhasználó** és a **Jelszó** mezőt.
4. A többi mezőt hagyja úgy, ahogy van, és nyomja meg a **Mentés** gombot. Később, ha megváltoztatja a broker címét vagy portját, írja be újra a jelszót (vagy törölje): Nova nem küldi el magától az új címre.

A **Kapcsolat** állapota `Csatlakozva` legyen. Ha az **Utolsó hiba** ezt mondja: `A broker válasza nem olvasható.`, válassza az **MQTT 3.1.1** lehetőséget a **Protokoll** alatt.

## A kapcsolat titkosítása

Titkosítás nélkül a hálózaton lévő valaki elolvashatja a broker jelszavát és az értékeket. Kapcsolja be a titkosítást, ha mások is használják a hálózatát, vagy ha a broker nincs az otthonában. Megbízható otthoni hálózaton nélkülözheti. A brokernek **TLS 1.3**-at kell támogatnia. A Home Assistant Mosquitto bővítménye támogatja, amint van tanúsítványa.

Nova a csatlakozás előtt ellenőrzi a broker tanúsítványát. Attól függ, mit adjon meg Novának, honnan származik ez a tanúsítvány:

| A broker tanúsítványa | Novában kiválasztandó fájl |
|---|---|
| Let’s Encrypt | nincs |
| Más nyilvános hitelesítésszolgáltató (ZeroSSL, Sectigo, DigiCert…) | annak a hitelesítésszolgáltatónak a **gyökér** tanúsítványa |
| Saját készítésű | a saját hitelesítésszolgáltatójának tanúsítványa, lent: `ca.crt` |

Ha egyszer megadott tanúsítványt, Nova mást nem fogad el: a Let’s Encrypt tanúsítványokat ekkor elutasítja, amíg el nem távolítja.

**Ha a brokernek már van Let’s Encrypt tanúsítványa** (például a Home Assistant címéé): Novában írja be ezt a nevet a broker címeként, jelölje be a **Titkosított kapcsolat (TLS)** opciót, írja be újra az MQTT-jelszót, ha van (a port megváltozik), és nyomja meg a **Mentés** gombot. Nincs kiválasztandó fájl. Ennek a névnek az otthoni hálózatából is a brokeréhez kell vezetnie.

**Ha a tanúsítványt más nyilvános hitelesítésszolgáltató adta ki**: töltse le a gyökértanúsítványt annak a hitelesítésszolgáltatónak a weboldaláról. Néha a tanúsítvánnyal együtt jár, olyan néven, mint `root` vagy `CA`. Novában járjon el úgy, mint a Let’s Encrypt esetén, és a **Mentés** gomb megnyomása előtt ezt a fájlt is válassza ki. A fájl csak egyetlen tanúsítványt tartalmazhat: például a `fullchain.pem` többet tartalmaz, ezért Nova elutasítja. Ha a broker tanúsítványa megújul, Novában nem változik semmi, amíg a gyökér ugyanaz marad.

**Ha nem, készítsen saját tanúsítványt.** Szükség van egy OpenSSL 3-mal rendelkező számítógépre, például egy Linux-gépre. Windowson a Git for Windows-szal telepített Git Bash-t használja, és először írja be: `export MSYS_NO_PATHCONV=1`. macOS-en telepítse az `openssl@3`-at a Homebrew-val, és az `openssl` helyett írja: `$(brew --prefix openssl@3)/bin/openssl`. Ebben a példában a broker címe `192.168.1.10`: írja be a saját címét. Névhez az `IP:` és a cím helyett írja: `DNS:`, majd a nevet.

1. Egy üres mappában futtassa ezt a két parancsot. Az első a saját **hitelesítésszolgáltatóját** készíti el, a második a broker tanúsítványát, amelyet ez aláír. Mindkettő tíz évig érvényes.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Másolja a `mqtt-cert.pem` és a `mqtt-key.pem` fájlokat a Home Assistant `ssl` mappájába.
3. A Mosquitto bővítmény beállításaiban állítsa a **certfile** értékét `mqtt-cert.pem`-re, a **keyfile** értékét `mqtt-key.pem`-re, majd indítsa újra a bővítményt. Az `ssl` mappa más fájljait ne cserélje le: a Home Assistant használhatja őket.
4. Novában nyissa meg a **Beállítások** > **MQTT** oldalt. A broker címe pontosan az 1. lépésben megadott cím vagy név legyen. Jelölje be a **Titkosított kapcsolat (TLS)** opciót: a port `8883`-ra változik. Emiatt írja be újra az MQTT-jelszót, ha van. Válassza ki a `ca.crt` fájlt, majd nyomja meg a **Mentés** gombot.

A `ca.key` fájlt biztos helyen tartsa, és ne másolja sehová: aki megszerzi, a brokerének adhatja ki magát. A nevében `key`-t tartalmazó fájlok titkosak maradnak, Nova soha nem kéri őket.

**Novának a hitelesítésszolgáltató tanúsítványát adja (`ca.crt`), ne a brokerét.** Ekkor a broker tanúsítványát Nova érintése nélkül megújíthatja. Ha csak olyan broker-tanúsítványa van, amelyet maga írt alá, Nova azt a fájlt is elfogadja, amíg meg nem újítják.

Jó tudni:

- Nova az **ECDSA P-256 vagy P-384** kulcsokat és a 2048–4096 bites **RSA** kulcsokat fogadja el. Fájlonként egy tanúsítványt fogad, PEM vagy DER formátumban.
- A brokernek rövid láncot kell küldenie: a tanúsítványát és egy vagy két hitelesítésszolgáltatót, összesen körülbelül 4000 bájtot. Nova a hosszabb láncot elutasítja.
- A dátumok ellenőrzéséhez Novának szüksége van az időre. Internet nélkül lásd a **Hálózat** oldalon lévő időszervert.
- A tanúsítvány módosításához vagy törléséhez a telepítői jelszó kell, akkor is, ha az MQTT-oldal jelszó nélkül elérhető. A titkosítás kikapcsolásához írja be újra az MQTT-jelszót.
- Ha mindenki számára jelszó nélkül elérhetővé teszi az MQTT-oldalt (**Hozzáférés**), a hálózatán lévő bárki módosíthatja a broker beállításait.
- Ha a titkosítás bekapcsolása után Nova újra meg újra újraindul, állítsa le a brokert, majd kapcsolja ki a titkosítást Novában.

## Mit kell küldeni

**Topiconként egy egyszerű szám** (a [korláttúllépés jelzésének](#korláttúllépés-jelzésének-küldése) kivételével): `1240` vagy `230.5`. Nincs mértékegység, nincs szöveg, nincs JSON, nincs tizedesvessző. Minden más hibaként jelenik meg.

| A **Mérések** egyik sora | Érték |
|---|---|
| **Hálózati teljesítmény** | a teljes ház teljesítménye, az autóval együtt, W-ban vagy VA-ban. Pozitív, ha a hálózatból vételez, negatív, ha oda táplál |
| **Hálózati áram, L1** (egy fázisnál: **A töltő fázisának árama**) | az adott fázis árama amperben, az autóval együtt |
| **Hálózati áram, L2**, **Hálózati áram, L3** | csak háromfázisnál |
| **Akkumulátor teljesítménye** (napelemes töltés házi akkumulátorral) | lásd: [Akkumulátor teljesítménye](#akkumulátor-teljesítménye) |
| **Napenergia az autónak** (napelemes töltés) | lásd: [Napenergia az autónak](#napenergia-az-autónak) |
| **Feszültség** (nem kötelező) | volt, lásd: [Feszültség](#feszültség) |
| **Kapott teljesítménykorlát** (nem kötelező) | lásd: [Kapott teljesítménykorlát](#kapott-teljesítménykorlát) |
| **Korláttúllépés jelzése** (nem kötelező) | `ON` vagy `OFF`, nem szám: lásd [Korláttúllépés jelzésének küldése](#korláttúllépés-jelzésének-küldése) |

Teljesítménykorláthoz a **Hálózati teljesítmény** kell. Áramkorláthoz a töltő által használt minden fázis árama kell. A többi sort hagyja üresen.

**Watt, nem kilowatt.** 1,24 kW esetén küldje: `1240`. Ha `1.24`-et küld, a terheléskorlátozás soha nem lassítja a töltést.

**W vagy VA.** Egyes mérők, például a francia Linky, VA-ben adnak értéket. Küldje úgy, ahogy van: Nova 1 VA-t 1 W-nak számol. A terheléskorlátozásnál ez a biztonság javára tévedés. Napelemes töltésnél nem mindig az: az, amit a hálózatba táplál, nagyobbnak látszhat, mint valójában. Akkumulátor nélkül, vagy **Előbb az autó** módban ez rendben van. **Előbb az akkumulátor** módban Novának W-ban kell értéket kapnia, vagy [a korrekció](#linky-napelemekkel). Ha a mérője W-ban mér, azt részesítse előnyben.

**Rögzített időközönként küldjön**, akkor is, ha az érték nem változik, például 30 másodpercenként. Különben Nova azt hiszi, hogy a mérő leállt.

**Soha ne használjon időzítőt, amely az utolsó értéket újra elküldi.** Egy elhalt mérő élőnek látszana, és Nova régi számokra alapozva tovább tölthetne. Egy időzítő csak akkor biztonságos, ha előbb ellenőrzi, hogy az érzékelő még jelent-e, ahogy [itt](#akkumulátor--és-panelértékek-küldése-a-home-assistantből).

## A mérések kiválasztása

1. Nyissa meg a **Beállítások** > **Mérések** oldalt.
2. Minden szükséges sorban válassza a **Forrás**-t: **MQTT**, majd írja be a topicot az **MQTT-topic** mezőbe pontosan úgy, ahogy küldik; vagy [**HTTP**](#értékek-küldése-http-n). A többit hagyja **Kikapcsolva** állapotban. Egyes sorok az **Egyéb mérések** alatt vannak. Kombinálhatja a kettőt.
3. Nyomja meg a **Mentés** gombot. Nova elfelejti az értékeket, és újakra vár. Ha a terheléskorlátozás be van kapcsolva, addig a töltés szünetelhet vagy 6 A-re csökkenhet.

Ezután minden sor mutatja az utolsó értéket és annak korát, például: `A ház 1240 W teljesítményt vételez a hálózatból`. Ellenőrizze: kapcsoljon be egy vízforralót, a teljesítménynek körülbelül 2000 W-tal kell nőnie. Ha az irány fordított, az előjelet ott változtassa meg, ahol az értéket küldi.

A **Mellőzött üzenetek** közé tartoznak a megőrzött értékek, az ismeretlen topicok és a túl nagy üzenetek. Néhány megőrzött üzenet kapcsolódáskor normális.

## Home Assistant-automatizálás

A Home Assistant nem küld magától értékeket: automatizálás kell hozzá. Ez egy Linky mérőhöz készült, amelyet zigbee2mqtt-n át egy ZLinky olvas. Minden alkalommal lefut, amikor a mérő üzenetet küld, és csak akkor.

Cserélje le a `zigbee2mqtt/zlinky` részt az eszköze topicjára, és ellenőrizze az értékek nevét a zigbee2mqtt eszköz oldalán:

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Előjel és mértékegység**: a `factor` értékét csak a hálózati teljesítménynél változtassa, soha nem a feszültségnél vagy az áramnál. Ha az érték kW-ban van, és az irány is fordított, használjon `-1000`-et.
- **Háromfázisú Linky standard módban**: az `apparent_power` csak az 1. fázist jelenti. Cserélje le `total_apparent_power`-re, különben a terheléskorlátozás a ház fogyasztásának körülbelül egyharmadát látja.
- **Napelemek**: a Linky látszólagos teljesítménye csak azt mutatja, amit vételez. Lásd: [Linky napelemekkel](#linky-napelemekkel).
- **Tartsa meg a `retain: false` beállítást**, és a zigbee2mqtt eszköz `retain` opcióját is hagyja kikapcsolva.
- **Régi értékek**: a zigbee2mqtt `cache_state` opciójával (alapértelmezés szerint be van kapcsolva) minden üzenet megismétli az összes értéket. Ha az egyik már nem frissül, miközben a többi igen, Nova ezt nem veszi észre.
- **Saját érzékelők**: állítsa be a [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) opciót, és `state` triggert használjon, hogy ugyanaz az érték is újra elküldődjön.

## Magától küldő mérők

Az MQTT-n egyszerű számokat küldő mérőhöz nincs szükség okosotthon-automatizálásra: írja be a topicját Novába. Példa egy Shelly Gen1-hez: `shellies/<id>/emeter/0/power`.

A zigbee2mqtt minden értéket külön topicon is küldhet. Ehhez a `configuration.yaml` fájljában:

```yaml
advanced:
  output: attribute_and_json
```

Ezután használjon olyan topicokat, mint a `zigbee2mqtt/zlinky/apparent_power` (háromfázis standard módban: `total_apparent_power`) vagy a `zigbee2mqtt/zlinky/rms_current`. A ZLinky egyes értékeket csak 600 másodpercenként olvas, hacsak nem módosítja a `measurement_poll_interval` értékét: ellenőrizze, hogy a használt értékek körülbelül 30 másodpercenként érkeznek. Ne használja önmagában az `attribute` beállítást: a Home Assistant nem frissülne tovább. Ez a beállítás minden Zigbee-eszközére vonatkozik, és nagyjából megduplázza az üzeneteik számát. Tartsa rövidre a topicokat (legfeljebb 52 karakter): szükség esetén nevezze át az eszközt.

## Linky napelemekkel

Napelemes töltéshez a **Hálózati teljesítmény** egyetlen, előjeles értéket vár: a vételezett **mínusz** a betáplált. Soha ne küldje a kettőt két topicon.

A zigbee2mqtt-s ZLinky esetén a vételezett az `apparent_power`, a betáplált az `injected_v_a`. A [fenti automatizálásban](#home-assistant-automatizálás) törölje az `apparent_power` három sorát (`key`, `topic`, `factor`), hogy csak egy automatizálás küldje a **Hálózati teljesítmény** értéket. Ezután adja hozzá ezt:

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Az eszköz oldalán ellenőrizze, hogy mindkét érték megvan-e. Csak standard módban működő Linkynél léteznek. Mindkettőnek körülbelül 30 másodpercenként kell érkeznie: lásd a `measurement_poll_interval` beállítást [a mérő beállításainál](#magától-küldő-mérők).
- **Háromfázisú Linky**: a vételezetthez a `total_apparent_power` értéket használja. Az `apparent_power` csak az 1. fázist jelenti.
- **Előbb az akkumulátor, W-ban mérő nélkül**: vonjon le 300-at a betáplált értékből. A `payload` sorokat cserélje erre:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Ha az akkumulátor-rendszernek saját hálózati értéke van, W-ban, előjellel, azt küldje inkább **Hálózati teljesítmény** néven.

## Akkumulátor teljesítménye

Egy érték W-ban: **pozitív**, ha az akkumulátor táplálja a házat, **negatív**, ha az akkumulátor töltődik. Ez az előjel egyezik a Home Assistant energia műszerfalának előjelével is. Ha az érzékelője fordítva működik, változtassa meg az előjelet. kW esetén szorozza 1000-rel.

Ha az akkumulátor vagy az inverter maga küld egyszerű számot MQTT-n, egyszerűen írja be a topicját Novába. Ha nem, használja az alábbi automatizálást.

## Napenergia az autónak

Akkor van rá szükség, ha a **Mit kövessen Nova** beállítás **Napenergia az autónak**. Nova az értéket úgy használja, ahogy van: nem vonja le a házat vagy az akkumulátort.

- **A panelek teljesítménye** elegendő, ha a hálózatba táplál, de a mérője nem mutatja. Nova nem vonja le a háztartási fogyasztást, ezért előfordulhat, hogy több hálózati áramot vételez.
- **Korlátozott vagy nulla betáplálásnál** ne küldje a panelek teljesítményét: lásd [Nulla betáplálás](#nulla-betáplálás).

## Akkumulátor- és panelértékek küldése a Home Assistantből

Cserélje le a `sensor.battery_power` és a `sensor.solar_power` részt a saját érzékelőire, és törölje azt a részt, amelyre nincs szüksége.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

Az automatizálás 30 másodpercenként küld, de **csak addig, amíg maga az érzékelő jelent**. Ezt az ellenőrzést ne távolítsa el: nélküle egy elhalt érzékelő élőnek látszik, és az autó a hálózatból tölt.

Próbálja ki: válassza le a forrást, várjon 3 percet, és a **Mérések** oldalon nézze meg, hogy az érték megszűnik-e érkezni. Egyes integrációk régi értéket újként adnak tovább: ilyen érzékelőt ne használjon. Az az érzékelő, amely csak akkor jelent, ha az értéke változik, állandó értéknél nem küld, és a töltés szünetel.

Az éjjel kikapcsoló inverter akkor nem küld semmit. Nova azt jelzi, hogy nincs friss értéke: ez normális.

## Nulla betáplálás

Nulla betáplálásnál a ki nem használt napenergia egyetlen mérőn sem látszik. A Home Assistantnek ki kell számolnia, mennyi teljesítményt használhat az autó, és **Napenergia az autónak** néven kell elküldenie:

**amit a panelek most adhatnának − a ház az autó nélkül − amit az akkumulátornak előbb kell kapnia − egy tartalék**

- **Amit a panelek adhatnának**: az inverter által jelentett lehetséges teljesítmény, a pillanatnyi napelőrejelzés, vagy a tetőn lévő fényérzékelő wattra átszámítva. A panelek most termelt teljesítménye **nem** ez.
- **A ház az autó nélkül**: a mérő számolja az autót is. Vonja ki, különben a töltés újra és újra magától leáll.
- **Az akkumulátor**: vonja le azt, amit előbb kell kapnia. Ha az autó elsőbbséget kap, semmit ne vonjon le. Nova itt figyelmen kívül hagyja a saját **Házi akkumulátor** beállítását.
- **Elfogadott hálózati vételezés**: ne adja hozzá. Nova megteszi.
- **Két töltő**: ossza meg köztük a teljesítményt.

Nova közzéteszi az autó teljesítményét. Adja hozzá a Home Assistanthez a `configuration.yaml` fájlban, majd indítsa újra a Home Assistantet. Cserélje le a `nova/<device id>` részt az **MQTT** oldal **A közzétett értékek alaptopicja** mezőjének értékére:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Tartsa meg a `force_update: true` beállítást: nélküle a Home Assistant nem rögzít olyan értéket, amely nem változik, és az alábbi automatizálás abbahagyja a küldést. Ez a saját MQTT-érzékelőire is vonatkozik.

Ezután ez az automatizálás. Cserélje le a `sensor.solar_possible_power` és a `sensor.house_power` részt a saját érzékelőire, valamint a `sensor.nova_charge_power` részt, ha az autó érzékelőjének más neve van. Mindhárom értéknek W-ban kell lennie.

A `sensor.house_power` **nem** a hálózati mérő értéke. Ez a ház összes készülékének fogyasztása, bárhonnan származzon (panelek, akkumulátor vagy hálózat), az autóval együtt, de **az akkumulátor töltése nélkül**.

Ha egy név téves, semmi nem küldődik el, hibaüzenet nélkül. Ellenőrizze, hogy a **Napenergia az autónak** a **Mérések** oldalon mutat-e értéket. Ha nem, keresse meg minden nevet a Home Assistant állapotainak listájában.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Ha az akkumulátort előbb kell tölteni, a `battery` sor így nézhet ki (2000 W, amíg 95%-ig nincs feltöltve):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Az előrejelzés** ritkábban frissül, mint 90 másodpercenként. Adjon neki saját határt, valamivel többet, mint két frissítés közötti idő (óránkénti frissítésnél `timedelta(minutes=70)`), és vegyen nagyobb tartalékot. Ez továbbra is becslés marad.

## Korláttúllépés jelzésének küldése

Nem kötelező. Akkor használja, ha a mérője jelzi, mikor lépik túl a szerződött teljesítményt. Csak akkor hat, ha a terheléskorlátozás be van kapcsolva. Hogy Nova mit tesz vele: [Korláttúllépés jelzése](load-shedding.md#a-korláttúllépés-jelzése).

1. A **Beállítások** > **Mérések** oldalon nyissa meg az **Egyéb mérések** részt. A **Korláttúllépés jelzése** alatt válassza ki a **Forrást**. MQTT-hez írja be az **MQTT-topic** mezőbe, például: `nova/meter/grid_overrun`. Majd nyomja meg a **Mentés** gombot.
2. MQTT-n küldjön `ON`-t vagy `OFF`-ot (a `true`/`false` és az `1`/`0` is működik). HTTP-n küldjön `true`-t, `false`-t, vagy `null`-t, ha az érték elveszett.
3. Ellenőrizze, hogy a sor **Igen** vagy **Nem** értéket mutat, friss korral.

Szabályok:

- Ugyanabból az üzenetből vegye, mint a mérőértékeket, és **mindegyikkel együtt** küldje, az ON-t és az OFF-ot egyaránt.
- **Soha ne időzítőből**, amely az utolsó állapotot ismétli: egy elhalt mérő élőnek látszana.
- **Nem megőrzött.** Nova figyelmen kívül hagyja a megőrzött jelzést.
- **Csak egy küldő.** Kettő esetén az utolsó üzenet érvényesül.

Home Assistantben adja ezt a [mérő-automatizálás](#home-assistant-automatizálás) `actions` részének végére. Standard módban működő Linkyhez illik, amelyet ZLinky olvas (`status_register_breakout`, `depassement_ref_pow`). Másik mérőhöz mindkét helyen cserélje le a `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` részt erre: `trigger.payload_json.get('name')`, ahol a `name` a mérő üzeneteiben a „korláttúllépés” értékének neve. Ennek az értéknek minden üzenetben benne kell lennie:

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**HTTP-n** a jelzést **saját kérésben** küldje: ha nem olvasható, a teljesítményérték így is megérkezik. A [tokennel](#a-token) és a [Home Assistantből](#home-assistantből) szakaszban szereplő `secrets.yaml`-lel adja ezt a parancsot a `configuration.yaml` fájl `rest_command:` része alá, majd indítsa újra a Home Assistantet:

```yaml
  nova_grid_overrun:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Ezután ez az automatizálás, amely a mérő minden üzenetére lefut:

```yaml
alias: Nova limit exceeded signal over HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Feszültség

Nem kötelező. Pontosabbá teszi az energiaadatokat, a terheléskorlátozás pedig ezzel alakítja át a teljesítménykorlátot amperre. Nélküle Nova a **Beállítások** > **Elektromos bekötés** oldalon beállított **Fázisonkénti feszültséget** használja.

Egy fázis feszültségét küldje **a töltőnél**: Európában körülbelül 230 V, az USA-ban 240 V. Nem a két fázis közötti 400 V-ot, és nem az amerikai fali aljzat 120 V-ját.

A hibás érték veszélyes a főkismegszakítóra nézve. 9000-es korlát és 3000 W házi fogyasztás mellett, egy fázison, 230 V esetén az autó 26 A-t kaphat. Ha a topic `120`-at küld, Nova legfeljebb 50 A-t enged.

Nova a legutóbb kapott feszültséget akkor is megtartja, ha a mérő leáll.

## Kapott teljesítménykorlát

Nem kötelező. Az okosotthon-rendszer csökkentheti a terheléskorlátozás korlátját, például csúcsidőben. A **Kapott teljesítménykorlát** mezőbe azt a **topicot** írja be, amelyet használ, nem számot.

- Nova ezen érték és a saját korlátja közül az alacsonyabbat használja. Soha nem emelheti a korlátot. A `0` szünetelteti a töltést.
- **MQTT-n megőrzött (retained) üzenetként küldje.** Nova minden újraindításkor, valamint az **MQTT** vagy a **Mérések** mentésekor elfelejti, és egy megőrzött üzenetet azonnal visszakap.
- **HTTP-n változásonként egyszer küldje** (`grid_power_limit_w`). Újraindítás vagy mentés után csak a saját korlátja érvényes, amíg újra nem küldik. Időnként újra elküldheti, hogy hamarabb visszakapja.
- Nem jár le: a normál működéshez visszatéréshez küldje el a szokásos korlátját.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

A **Terheléskorlátozás** oldal **Amit Nova lát** részében ekkor az **Érvényes teljesítménykorlát** `4000 W`-ot mutat.

## Értékek küldése HTTP-n

Ezt használja, ha nincs MQTT-brokere, vagy ha a küldője a HTTP-t részesíti előnyben. Az értékek, mértékegységek és előjelek ugyanazok, mint MQTT-n.

1. [Hozzon létre tokent](#a-token).
2. A **Beállítások** > **Mérések** oldalon minden küldött értéknél a **Forrás** mezőben válassza a **HTTP**-t, majd nyomja meg a **Mentés** gombot. Ezután minden sor mutatja a címet és az érték nevét (a *mezőt*).
3. Küldje el az értékeket, az alábbiak szerint.
4. Ellenőrizze a sort: mutatja az értéket és a korát. Kapcsoljon be egy vízforralót: a hálózati teljesítménynek körülbelül 2000 W-tal kell nőnie.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

A `<charger address>` az a cím, amelyet Nova oldalának megnyitásához ír be, lehetőleg az IP-címe. A töltő így válaszol: `{"accepted":true}`.

| Mező | Érték |
|---|---|
| `grid_power_w` | a ház teljesítménye W-ban vagy VA-ban: pozitív, ha a hálózatból veszi, negatív, ha oda táplálja |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | az egyes fázisok árama amperben |
| `grid_voltage_v` | volt, lásd: [Feszültség](#feszültség) |
| `grid_power_limit_w` | lásd: [Kapott teljesítménykorlát](#kapott-teljesítménykorlát) |
| `battery_power_w` | pozitív: az akkumulátor táplálja a házat; negatív: tölti |
| `solar_power_w` | [napenergia az autónak](#napenergia-az-autónak) |
| `grid_overrun` | `true` vagy `false`: a [korláttúllépés jelzése](#korláttúllépés-jelzésének-küldése) |

- **A tizedes értékek rendben vannak**: `2300.5`. Egyszerű szám, ponttal, idézőjel és mértékegység nélkül.
- **W, soha nem kW.** 2,3 kW esetén küldje: `2300`. Ha `2.3`-at küld, Nova azt hiszi, hogy a ház 2 W-ot fogyaszt: a terheléskorlátozás már nem védi a főkismegszakítót.
- **Több érték** is küldhető egy üzenetben: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Ha Nova az egyiket elutasítja, egyiket sem veszi át.
- **Elveszett érték**: küldjön `null`-t, például `{"grid_power_w": null}`. Nova ekkor azonnal reagál, mintha a mérő leállt volna. Az utolsó feszültség és a kapott teljesítménykorlát érvényben marad.
- **Milyen gyakran**: mint MQTT-n, rögzített időközönként, például 30 másodpercenként, és csak friss értékeket. Ha az értékek elmaradnak, Nova a leállt mérőre választott módot alkalmazza, a **Terheléskorlátozás** oldalon beállított késleltetés után.
- **A töltő firmware-frissítése alatt** egy üzenet elutasítható. A következőt friss értékkel küldje. Soha ne tartson vissza régi értéket, hogy később küldje el.

### A token

A token egy hosszú titok, amely lehetővé teszi, hogy a küldő értékeket adjon a töltőnek.

1. Nyissa meg a **Beállítások** > **Hozzáférés** oldalt. A **HTTP token** alatt nyomja meg a **Token létrehozása** gombot.
2. Írja be a telepítői jelszót, és erősítse meg.
3. Azonnal nyomja meg a **Másolás** gombot: a token csak egyszer látható.

- Minden küldőhöz **egy token** tartozik, és nem jár le. Újraindítás vagy jelszóváltoztatás után is megmarad. A gyári visszaállítás törli.
- **Csak értékeket küldhet.** Beállítást nem módosíthat, és nem vezérelheti a töltést.
- **Token cseréje**, ha elveszett, vagy ha úgy gondolja, valaki látta. A régi azonnal érvényét veszti: az újat adja meg minden küldőnek.
- **Token visszavonása**, ha már nem használ HTTP-t. A már beérkezett értékek elöregednek, mintha a küldő leállt volna. Az utolsó feszültség és az utolsó kapott teljesítménykorlát érvényben marad újraindításig vagy a beállítások mentéséig.

A HTTP **nincs titkosítva**: a helyi hálózatán lévő valaki elolvashatja a tokent, újra elküldheti, vagy hamis értékeket küldhet. Csak megbízható hálózaton használja, és soha ne nyissa meg az internet felé.

### Home Assistantből

Ez 30 másodpercenként küld egy érzékelőt, változatlanul. Tegye a tokent a `secrets.yaml` fájlba, a `Bearer` szó után:

```yaml
nova_authorization: "Bearer <token>"
```

A `configuration.yaml` fájlban, majd indítsa újra a Home Assistantet:

```yaml
rest_command:
  nova_grid_power:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Ezután ez az automatizálás:

```yaml
alias: Nova grid power over HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- A parancs a `sensor.grid_power` értékét változatlanul küldi: **W-ban** kell lennie, a táblázat előjelével. Ha nem, a `payload` **teljes utolsó sorát** cserélje le az egyetlen, illő sorra:
  - kW-ban: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - W-ban, fordított előjellel: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - kW-ban **és** fordított előjellel: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- A `unavailable` vagy `unknown` állapotú érzékelő `null`-ként kerül elküldésre.
- Az az érzékelő, amely már nem jelent, **nem kerül elküldésre**: egy régi érték soha nem látszik frissnek. Ezt az ellenőrzést ne távolítsa el.
- A `mode: single` soha nem indít második üzenetet, amíg egy még úton van, a `timeout: 5` pedig 5 másodperc után feladja.
- **Másik értékhez** ugyanígy készítsen második parancsot és második automatizálást, hogy minden érzékelőnek legyen saját ellenőrzése. A teljesítménykorlátra nem: az változásonként egyszer küldődik, nem 30 másodpercenként.

A Home Assistant nem jelez hibát, ha a töltő elutasít egy üzenetet: nézze meg a **Beállítások** > **Rendszer** > **Napló** oldalon a `Status code` sorokat, és lásd a [Hibaelhárítást](troubleshooting.md#http-n-küldött-értékek).

## Késve érkező értékek

Egyes mérők az amperértékeket később küldik, mint a wattokat, ami indok nélkül lassíthatja vagy szüneteltetheti a töltést. Az ellenőrzéshez, amíg az autó nem tölt:

1. Figyelje a teljesítményt és az áramot a **Mérések** oldalon.
2. Kapcsoljon be egy vízforralót, majd egy perccel később kapcsolja ki.
3. Az amperérték körülbelül 230-szorosának a wattokkal együtt kell változnia (háromfázisnál adja össze a három fázist).

Ha az amperérték késik, hagyja üresen az **Áramkorlát fázisonként (A)** mezőt, és csak a teljesítménykorlátot használja. Háromfázisnál ekkor egyik fázis sincs külön védve.

## Ha a beállítások elvesztek

Ha Nova az **MQTT-beállítások nem olvashatók** üzenetet mutatja, az MQTT ki van kapcsolva, és a beállítások elvesztek. Írja be újra az **MQTT** beállításait, és mentse, majd a **Mérések** minden topicját. Ne feledkezzen meg a **Kapott teljesítménykorlátról**: nélküle csak a saját korlát érvényes, és semmi nem jelzi ezt.

## Részletek

**Megőrzött értékek.** Hagyja kikapcsolva a **Megőrzött (retained) értékek használata** opciót. Egy megőrzött üzenet órákkal korábbi is lehet. Kikapcsolt állapotban Nova figyelmen kívül hagyja, és a **Mellőzött üzenetek** közé számolja. Bekapcsolt állapotban Nova így mutatja: `megőrzött, a mérés kora ismeretlen`; a terheléskorlátozás ilyenkor csak csökkentheti az áramot. A **Kapott teljesítménykorlátot** mindkét esetben elfogadja.

**Topicok.** Egy topic nem tartalmazhat `+`-t vagy `#`-t, egyik végén sem lehet `/`, nem kezdődhet `$`-rel, és mindegyik csak egyszer szerepelhet. Nem lehetnek Nova saját **A közzétett értékek alaptopicja** alatt (`nova/<device id>`, hacsak nem módosítja). Nova az `online` vagy `offline` értéket teszi közzé a `<base>/availability` topicon.

**Teszt mérő nélkül.** Ha az L1 sorban a `nova/meter/grid_current_l1` topic áll, ez a `12,5 A` értéket mutatja:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Ha a broker jelszót kér, a tesztparancsokhoz adja hozzá a `-u <user> -P <password>` részt.
