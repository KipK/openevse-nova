[English](../en/home-meter.md) · [Alle handleidingen](README.md)

# Je elektriciteitsmeter aan Nova koppelen

Deze handleiding is bedoeld voor wie de domotica instelt. Om het laden te begrijpen zonder instellingen te wijzigen, zie [Belastingbeperking](load-shedding.md) of [Laden met zonne-energie](solar-charging.md).

> Controleer de meetwaarden voordat je belastingbeperking of zonneladen inschakelt.

Je domotica kan meetwaarden op twee manieren sturen: via **MQTT**, of via **HTTP** (zonder broker). Gebruik in **Instellingen** het installateurswachtwoord om [MQTT te koppelen](#verbinden-met-de-broker) of [een token voor HTTP aan te maken](#de-waarden-via-http-versturen), en [kies daarna de metingen](#metingen-kiezen). Controleer dat de meetwaarden regelmatig binnenkomen voordat je verdergaat naar **Belastingbeperking** of **Zon**.

## Welk voorbeeld past bij je installatie?

- [Meters die al getallen via MQTT publiceren](#meters-die-zelf-sturen)
- [Linky met Home Assistant](#home-assistant-automatisering) en [aanpassingen voor zonnepanelen](#linky-met-zonnepanelen)
- [Thuisbatterij of zonnepanelen met Home Assistant](#batterij--en-paneelwaarden-vanuit-home-assistant-sturen)
- [Zon met nulteruglevering](#nulteruglevering)
- [Versturen via HTTP, zonder MQTT](#de-waarden-via-http-versturen)
- [Een meter die “limit exceeded” zegt](#het-signaal-limiet-overschreden-sturen)

**MQTT** laat apparaten berichten uitwisselen. De **broker** stuurt ze door. Elke meting heeft een naam, het **topic**, zoals `nova/meter/grid_power`. De broker bewaart **bewaarde** berichten en stuurt ze bij een nieuwe verbinding opnieuw.

## Verbinden met de broker

1. Open **Instellingen** > **MQTT** en vink **MQTT inschakelen** aan.
2. Typ de **Broker-host (IP-adres of DNS-naam, niet .local)**, bijvoorbeeld `192.168.1.10`, en de **Brokerpoort** (`1883` in de meeste huizen). Met de Mosquitto-add-on is de host het adres van Home Assistant.
3. Vul **Gebruiker** en **Wachtwoord** in als de broker daarom vraagt.
4. Laat de andere velden zoals ze zijn en tik op **Opslaan**. Wijzig je later het adres of de poort van de broker, typ dan het wachtwoord opnieuw (of wis het): Nova stuurt het niet zelf naar een nieuw adres.

**Verbinding** moet **Verbonden** tonen. Zegt **Laatste fout** `Het antwoord van de broker kon niet worden gelezen.`, kies dan **MQTT 3.1.1** bij **Protocol**.

## Versleutel de verbinding

Zonder versleuteling kan iemand op je netwerk het wachtwoord van de broker en je meetwaarden lezen. Zet versleuteling aan als andere mensen je netwerk gebruiken, of als de broker niet in je huis staat. In een thuisnetwerk dat je vertrouwt, kun je het zonder doen. De broker moet **TLS 1.3** aanbieden. De Mosquitto-add-on van Home Assistant doet dat, zodra die een certificaat heeft.

Nova controleert het certificaat van de broker voordat er verbinding wordt gemaakt. Wat je aan Nova geeft, hangt af van waar dat certificaat vandaan komt:

| Het certificaat van de broker | Bestand dat je in Nova kiest |
|---|---|
| Let’s Encrypt | geen |
| Een andere publieke instantie (ZeroSSL, Sectigo, DigiCert…) | het **root**-certificaat van die instantie |
| Zelf gemaakt | het certificaat van je eigen instantie, `ca.crt` hieronder |

Zodra je een certificaat hebt opgegeven, accepteert Nova niets anders: Let’s Encrypt-certificaten worden dan geweigerd, tot je het verwijdert.

**Heeft je broker al een Let’s Encrypt-certificaat** (bijvoorbeeld dat van je Home Assistant-adres): typ in Nova die naam als broker-host, vink **Versleutelde verbinding (TLS)** aan, typ het MQTT-wachtwoord opnieuw als je er een hebt (de poort verandert), en tik op **Opslaan**. Er is geen bestand om te kiezen. Die naam moet ook vanuit je thuisnetwerk naar je broker leiden.

**Komt het certificaat van een andere publieke instantie**: download het root-certificaat van de website van die instantie. Het zit soms bij je certificaat, onder een naam zoals `root` of `CA`. Doe in Nova hetzelfde als bij Let’s Encrypt, en kies ook dit bestand voordat je op **Opslaan** tikt. Het moet maar één certificaat bevatten: `fullchain.pem` bijvoorbeeld bevat er meerdere en wordt geweigerd. Als je het certificaat van de broker vernieuwt, verandert er in Nova niets zolang het root-certificaat hetzelfde blijft.

**Zo niet, maak dan je eigen certificaat.** Je hebt een computer met OpenSSL 3 nodig, bijvoorbeeld een Linux-computer. Op Windows gebruik je Git Bash, geïnstalleerd met Git for Windows, en typ je eerst `export MSYS_NO_PATHCONV=1`. Op macOS installeer je `openssl@3` met Homebrew en schrijf je `$(brew --prefix openssl@3)/bin/openssl` in plaats van `openssl`. In dit voorbeeld staat de broker op `192.168.1.10`: vul je eigen adres in. Voor een naam schrijf je `DNS:` en de naam in plaats van `IP:` en het adres.

1. Voer in een lege map deze twee commando’s uit. Het eerste maakt je eigen **instantie**, het tweede het certificaat van de broker, ondertekend door die instantie. Beide zijn tien jaar geldig.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Kopieer `mqtt-cert.pem` en `mqtt-key.pem` naar de map `ssl` van Home Assistant.
3. Zet in de instellingen van de Mosquitto-add-on **certfile** op `mqtt-cert.pem` en **keyfile** op `mqtt-key.pem`, en herstart daarna de add-on. Vervang geen andere bestanden in de map `ssl`: Home Assistant gebruikt ze misschien.
4. Open in Nova **Instellingen** > **MQTT**. De broker-host moet precies het adres of de naam uit stap 1 zijn. Vink **Versleutelde verbinding (TLS)** aan: de poort verandert naar `8883`. Typ daarom het MQTT-wachtwoord opnieuw als je er een hebt. Kies het bestand `ca.crt` en tik daarna op **Opslaan**.

Bewaar `ca.key` op een veilige plek en kopieer het nergens naartoe: wie het heeft, kan je broker nabootsen. De bestanden waarvan de naam `key` bevat, blijven geheim, en Nova vraagt er nooit naar.

**Geef Nova de instantie (`ca.crt`), niet het certificaat van de broker.** Dan kun je het certificaat van de broker vernieuwen zonder Nova aan te raken. Heb je alleen een certificaat van de broker dat zichzelf heeft ondertekend, dan accepteert Nova ook dat bestand, tot het wordt vernieuwd.

Goed om te weten:

- Nova accepteert **ECDSA P-256- of P-384-sleutels** en **RSA-sleutels** van 2048 tot 4096 bits. Elk bestand bevat één certificaat, in PEM of DER.
- De broker moet een korte keten sturen: zijn certificaat en één of twee instanties, samen ongeveer 4.000 bytes. Nova weigert een langere keten.
- Om datums te controleren, heeft Nova de tijd nodig. Zonder internet: zie de tijdserver op de pagina **Netwerk**.
- Het wijzigen of verwijderen van het certificaat vraagt om het installateurswachtwoord, ook als de MQTT-pagina open is. Om versleuteling uit te zetten, typ je het MQTT-wachtwoord opnieuw.
- Als je iedereen de MQTT-pagina laat openen (**Toegang**), kan iedereen op je netwerk de broker-instellingen wijzigen.
- Blijft Nova steeds opnieuw opstarten nadat je versleuteling hebt aangezet, stop dan de broker en zet daarna versleuteling in Nova uit.

## Wat je moet sturen

**Eén gewoon getal per topic** (behalve het [signaal limiet overschreden](#het-signaal-limiet-overschreden-sturen)): `1240` of `230.5`. Geen eenheid, geen tekst, geen JSON en geen decimale komma. Al het andere wordt als fout getoond.

| Rij in **Metingen** | Waarde |
|---|---|
| **Netvermogen** | vermogen van het hele huis, inclusief de auto, in W of VA. Positief als je stroom uit het net haalt, negatief als je die erin stuurt |
| **Netstroom L1** (bij één fase: **Stroom van de fase waarop de laadpaal zit**) | ampère op die fase, inclusief de auto |
| **Netstroom L2**, **Netstroom L3** | alleen bij drie fasen |
| **Batterijvermogen** (zonneladen met een thuisbatterij) | zie [Batterijvermogen](#batterijvermogen) |
| **Zonne-energie voor de auto** (zonneladen) | zie [Zonne-energie voor de auto](#zonne-energie-voor-de-auto) |
| **Spanning** (optioneel) | volt, zie [Spanning](#spanning) |
| **Ontvangen vermogenslimiet** (optioneel) | zie [Ontvangen vermogenslimiet](#ontvangen-vermogenslimiet) |
| **Signaal limiet overschreden** (optioneel) | `ON` of `OFF`, geen getal: zie [Het signaal limiet overschreden sturen](#het-signaal-limiet-overschreden-sturen) |

Een vermogenslimiet heeft **Netvermogen** nodig. Een stroomlimiet heeft de stroom van elke fase die de laadpaal gebruikt nodig. Laat de andere rijen leeg.

**Watt, geen kilowatt.** Voor 1,24 kW stuur je `1240`. Stuur je `1.24`, dan vertraagt de belastingbeperking het laden nooit.

**W of VA.** Sommige meters, zoals de Franse Linky, geven VA. Stuur dat zoals het is: Nova telt 1 VA als 1 W. Voor de belastingbeperking is dit aan de veilige kant. Bij zonneladen is dat niet altijd zo: wat je naar het net stuurt, kan groter lijken dan het is. Zonder batterij, of bij **Eerst de auto**, is dit prima. Bij **Eerst de batterij** heeft Nova een waarde in W nodig, of [de correctie](#linky-met-zonnepanelen). Heb je een meter in W, geef die dan de voorkeur.

**Stuur met een vast interval**, ook als de waarde niet verandert, bijvoorbeeld elke 30 seconden. Anders denkt Nova dat de meter is gestopt.

**Gebruik nooit een timer die de laatste waarde opnieuw stuurt.** Een dode meter zou dan levend lijken, en Nova zou blijven laden op oude getallen. Een timer is alleen veilig als hij eerst controleert of de sensor nog meldt, zoals [hier](#batterij--en-paneelwaarden-vanuit-home-assistant-sturen).

## Metingen kiezen

1. Open **Instellingen** > **Metingen**.
2. Kies in elke rij die je nodig hebt de **Bron**: **MQTT**, en typ daarna het topic in **MQTT-topic**, precies zoals het wordt verstuurd; of [**HTTP**](#de-waarden-via-http-versturen). Laat de andere op **Uitgeschakeld**. Sommige rijen staan onder **Andere metingen**. Je kunt beide door elkaar gebruiken.
3. Tik op **Opslaan**. Nova vergeet de waarden en wacht op nieuwe. Staat belastingbeperking aan, dan pauzeert het laden of gaat het ondertussen naar 6 A.

Elke rij toont daarna de laatste waarde en hoe oud die is, bijvoorbeeld `Het huis neemt 1.240 W van het net`. Controleer dat: zet een waterkoker aan, dan moet het vermogen met ongeveer 2.000 W stijgen. Is de richting omgekeerd, verander dan het teken waar de waarde wordt verstuurd.

**Genegeerde berichten** telt bewaarde meetwaarden, onbekende topics en te grote berichten. Een paar bewaarde berichten bij het verbinden zijn normaal.

## Home Assistant-automatisering

Home Assistant stuurt zelf geen waarden: het heeft een automatisering nodig. Deze is voor een Linky-meter die door een ZLinky wordt uitgelezen via zigbee2mqtt. Ze draait elke keer dat de meter een bericht stuurt, en alleen dan.

Vervang `zigbee2mqtt/zlinky` door het topic van je apparaat, en controleer de namen van de waarden op de pagina van het apparaat in zigbee2mqtt:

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

- **Teken en eenheid**: verander `factor` alleen bij het netvermogen, nooit bij spanning of stroom. Gebruik `-1000` bij zowel kW als een omgekeerde richting.
- **Driefasige Linky in standaardmodus**: `apparent_power` is alleen fase 1. Vervang het door `total_apparent_power`, anders ziet de belastingbeperking ongeveer een derde van wat het huis gebruikt.
- **Zonnepanelen**: het schijnbare vermogen van een Linky toont alleen wat je afneemt. Zie [Linky met zonnepanelen](#linky-met-zonnepanelen).
- **Houd `retain: false`**, en laat de optie `retain` van het zigbee2mqtt-apparaat uit.
- **Oude waarden**: met de optie `cache_state` van zigbee2mqtt (standaard aan) herhaalt elk bericht alle waarden. Als één waarde niet meer wordt bijgewerkt terwijl de andere doorgaan, kan Nova dat niet zien.
- **Eigen sensoren**: stel [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) in en gebruik een `state`-trigger, zodat dezelfde waarde opnieuw wordt verstuurd.

## Meters die zelf sturen

Een meter die gewone getallen via MQTT stuurt, heeft geen domotica nodig: typ het topic in Nova. Voorbeeld voor een Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt kan ook elke waarde op een eigen topic sturen. In zijn `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Gebruik dan topics zoals `zigbee2mqtt/zlinky/apparent_power` (driefasig in standaardmodus: `total_apparent_power`) of `zigbee2mqtt/zlinky/rms_current`. Een ZLinky leest sommige waarden alleen elke 600 seconden, tenzij je zijn `measurement_poll_interval` wijzigt: controleer dat elke waarde die je gebruikt ongeveer elke 30 seconden binnenkomt. Stel niet enkel `attribute` in: Home Assistant zou dan stoppen met bijwerken. Deze instelling geldt voor al je Zigbee-apparaten en verdubbelt ongeveer hun berichten. Houd topics kort (hooguit 52 tekens): hernoem het apparaat indien nodig.

## Linky met zonnepanelen

Voor zonneladen heeft **Netvermogen** één waarde met een teken nodig: wat je afneemt **min** wat je teruglevert. Stuur de twee nooit op twee topics.

Met een ZLinky in zigbee2mqtt is wat je afneemt `apparent_power` en wat je teruglevert `injected_v_a`. Verwijder in de [automatisering hierboven](#home-assistant-automatisering) de drie regels van `apparent_power` (`key`, `topic`, `factor`), zodat maar één automatisering **Netvermogen** stuurt. Voeg daarna deze toe:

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

- Controleer op de pagina van het apparaat dat beide waarden bestaan. Ze bestaan alleen bij de Linky in standaardmodus. Beide moeten ongeveer elke 30 seconden binnenkomen: zie `measurement_poll_interval` [in de instellingen van de meter](#meters-die-zelf-sturen).
- **Driefasige Linky**: gebruik `total_apparent_power` voor wat je afneemt. `apparent_power` is alleen fase 1.
- **Eerst de batterij, zonder meter in W**: trek 300 af van wat je teruglevert. Vervang de regels `payload` door:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Heeft het batterijsysteem een eigen netmeting, in W met een teken, stuur die dan als **Netvermogen**.

## Batterijvermogen

Eén waarde in W: **positief** wanneer de batterij het huis voedt, **negatief** wanneer ze laadt. Dit is ook het teken dat Home Assistant voor zijn energiedashboard gebruikt. Doet je sensor het omgekeerde, verander dan het teken. Voor kW vermenigvuldig je met 1000.

Stuurt je batterij of omvormer zelf een gewoon getal via MQTT, typ dan gewoon het topic in Nova. Zo niet, gebruik dan de automatisering hieronder.

## Zonne-energie voor de auto

Wordt gebruikt wanneer **Wat Nova volgt** op **Zonne-energie voor de auto** staat. Nova gebruikt de waarde zoals ze is en trekt het verbruik van het huis en de batterij er niet van af.

- **Het vermogen van je panelen** is genoeg als je aan het net levert, maar je meter dat niet toont. Nova trekt het huisverbruik niet af, dus er kan meer stroom van het net komen.
- **Is de teruglevering beperkt of nul**, stuur dan niet het vermogen van de panelen: zie [Nulteruglevering](#nulteruglevering).

## Batterij- en paneelwaarden vanuit Home Assistant sturen

Vervang `sensor.battery_power` en `sensor.solar_power` door je eigen sensoren, en verwijder het deel dat je niet nodig hebt.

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

De automatisering stuurt elke 30 seconden, maar **alleen zolang de sensor zelf nog meldt**. Verwijder deze controle niet: zonder die controle lijkt een dode sensor levend, en laadt de auto van het net.

Test het: haal de bron los, wacht 3 minuten, en controleer onder **Metingen** dat de waarde niet meer binnenkomt. Sommige integraties blijven een oude waarde als nieuw geven; gebruik zo’n sensor niet. Een sensor die alleen meldt wanneer zijn waarde verandert, wordt niet meer verstuurd zolang die gelijk blijft, en dan pauzeert het laden.

Een omvormer die ’s nachts uitschakelt, stuurt dan niets. Nova meldt dat er geen recente waarde is: dat is normaal.

## Nulteruglevering

Bij nulteruglevering staat de ongebruikte zon op geen enkele meter. Home Assistant moet het vermogen uitrekenen dat de auto mag gebruiken, en dat versturen als **Zonne-energie voor de auto**:

**wat de panelen nu zouden kunnen geven − het huis zonder de auto − wat de batterij eerst nodig heeft − een marge**

- **Wat de panelen zouden kunnen geven**: het potentiële vermogen dat je omvormer meldt, een zonneprognose voor dit moment, of een lichtsensor op het dak omgerekend naar watt. Het vermogen dat je panelen nu opwekken, is **niet** dat.
- **Het huis zonder de auto**: je meter telt de auto mee. Trek hem eraf, anders stopt het laden steeds opnieuw vanzelf.
- **De batterij**: trek af wat die eerst moet krijgen. Trek niets af als de auto voorrang moet hebben. Nova negeert hier de eigen instelling **Thuisbatterij**.
- **Geaccepteerd netvermogen**: tel dat niet op. Nova doet dat.
- **Twee laadpalen**: verdeel het vermogen tussen hen.

Nova publiceert het vermogen van de auto. Voeg het toe aan Home Assistant in `configuration.yaml`, en herstart daarna Home Assistant. Vervang `nova/<device id>` door het **Basistopic voor gepubliceerde waarden** van de pagina **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Houd `force_update: true`: zonder die optie slaat Home Assistant een waarde die gelijk blijft niet op, en stopt de automatisering hieronder met versturen. Hetzelfde geldt voor je eigen MQTT-sensoren.

Dan deze automatisering. Vervang `sensor.solar_possible_power` en `sensor.house_power` door je eigen sensoren, en `sensor.nova_charge_power` als de sensor van de auto een andere naam heeft. Alle drie moeten in W zijn.

`sensor.house_power` is **niet** de waarde van de netmeter. Het is alles wat de apparaten van het huis gebruiken, ongeacht de bron (panelen, batterij of net), inclusief de auto, maar **zonder** wat de batterij oplaadt.

Is een naam fout, dan wordt er niets verstuurd, zonder foutmelding. Controleer of **Zonne-energie voor de auto** een waarde toont bij **Metingen**. Zo niet, zoek dan elke naam op in de lijst met statussen van Home Assistant.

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

Voor een batterij die eerst moet worden geladen, kan de regel `battery` er zo uitzien (2.000 W tot ze 95 % vol is):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Een prognose** verandert minder vaak dan elke 90 seconden. Geef de regel ervan een eigen limiet, iets meer dan de tijd tussen twee updates (bij updates per uur `timedelta(minutes=70)`), en neem een grotere marge. Het blijft een schatting.

## Het signaal limiet overschreden sturen

Optioneel. Gebruik dit als je meter aangeeft wanneer je afgesproken vermogen wordt overschreden. Het werkt alleen als belastingbeperking aan staat. Wat Nova ermee doet: [Het signaal limiet overschreden](load-shedding.md#het-signaal-limiet-overschreden).

1. Open in **Instellingen** > **Metingen** de **Andere metingen**. Kies bij **Signaal limiet overschreden** de **Bron**. Voor MQTT vul je het **MQTT-topic** in, bijvoorbeeld `nova/meter/grid_overrun`. Tik daarna op **Opslaan**.
2. Via MQTT stuur je `ON` of `OFF` (`true`/`false` en `1`/`0` werken ook). Via HTTP stuur je `true`, `false`, of `null` als de waarde verloren is.
3. Controleer dat de rij **Ja** of **Nee** toont, en dat die waarde recent is.

Regels:

- Neem het **uit hetzelfde bericht** als de meterwaarden, en stuur het **bij elk bericht**, zowel aan als uit.
- **Nooit uit een timer** die de laatste status herhaalt: een dode meter zou dan levend lijken.
- **Niet bewaard.** Nova negeert een bewaard signaal.
- **Slechts één verzender.** Bij twee wint het laatste bericht.

Met Home Assistant voeg je dit toe aan het einde van de `actions` van de [meterautomatisering](#home-assistant-automatisering). Het past bij een Linky in standaardmodus die door een ZLinky wordt uitgelezen (`status_register_breakout`, `depassement_ref_pow`). Voor een andere meter vervang je `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`, op beide plaatsen, door `trigger.payload_json.get('name')`, waarbij `name` de naam is van de waarde “limit exceeded” in de berichten van je meter. Die waarde moet in elk bericht staan:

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

**Via HTTP** stuur je het signaal **in een eigen verzoek**: kan het niet worden gelezen, dan komt de vermogenswaarde toch binnen. Met het [token](#het-token) en `secrets.yaml` van [Vanuit Home Assistant](#vanuit-home-assistant) voeg je dit commando toe onder `rest_command:` in `configuration.yaml`, en herstart daarna Home Assistant:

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

Dan deze automatisering, die draait bij elk bericht van de meter:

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

## Spanning

Optioneel. Het maakt de energiecijfers nauwkeuriger, en de belastingbeperking gebruikt het om je vermogenslimiet om te rekenen naar ampère. Zonder deze meting gebruikt Nova de **Spanning per fase** uit **Instellingen** > **Elektrische installatie**.

Stuur de spanning van **één fase bij de laadpaal**: ongeveer 230 V in Europa, 240 V in de VS. Niet de 400 V tussen twee fasen, en niet de 120 V van een Amerikaans stopcontact.

Een verkeerde waarde is gevaarlijk voor je hoofdzekering. Met een limiet van 9000 en 3000 W verbruik door het huis, op één fase, krijgt de auto bij 230 V hooguit 26 A. Stuurt het topic `120`, dan staat Nova tot 50 A toe.

Nova bewaart de laatst ontvangen spanning, ook als de meter stopt.

## Ontvangen vermogenslimiet

Optioneel. Je domotica kan de limiet van de belastingbeperking verlagen, bijvoorbeeld tijdens piekuren. Typ bij **Ontvangen vermogenslimiet** het **topic** dat het gebruikt, geen getal.

- Nova gebruikt de laagste van deze waarde en je eigen limiet. Deze waarde kan je limiet nooit verhogen. `0` pauzeert het laden.
- **Via MQTT stuur je hem bewaard.** Nova vergeet hem bij elke herstart en elke opslag van **MQTT** of **Metingen**, en krijgt direct weer een bewaarde terug.
- **Via HTTP stuur je hem één keer per wijziging** (`grid_power_limit_w`). Na een herstart of een opslag geldt alleen je eigen limiet tot hij opnieuw wordt verstuurd. Je mag hem af en toe opnieuw sturen om hem sneller terug te krijgen.
- Hij verloopt nooit: om terug te gaan naar normaal, stuur je je normale limiet.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Onder **Wat Nova ziet** bij **Belastingbeperking** toont **Toegepaste vermogenslimiet** dan `4.000 W`.

## De waarden via HTTP versturen

Gebruik dit als je geen MQTT-broker hebt, of als je verzender HTTP verkiest. De waarden, eenheden en tekens zijn hetzelfde als via MQTT.

1. [Maak een token aan](#het-token).
2. Kies in **Instellingen** > **Metingen** **HTTP** als **Bron** voor elke waarde die je stuurt, en tik daarna op **Opslaan**. Elke rij toont dan het adres en de naam van de waarde (het *veld*).
3. Stuur de waarden, zoals hieronder.
4. Controleer de rij: die toont de waarde en hoe oud ze is. Zet een waterkoker aan: het netvermogen moet met ongeveer 2.000 W stijgen.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` is het adres dat je intypt om de Nova-pagina te openen, bij voorkeur het IP-adres. De laadpaal antwoordt `{"accepted":true}`.

| Veld | Waarde |
|---|---|
| `grid_power_w` | vermogen van het huis in W of VA: positief als het uit het net wordt genomen, negatief als het erin wordt gestuurd |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | ampère per fase |
| `grid_voltage_v` | volt, zie [Spanning](#spanning) |
| `grid_power_limit_w` | zie [Ontvangen vermogenslimiet](#ontvangen-vermogenslimiet) |
| `battery_power_w` | positief: de batterij voedt het huis; negatief: ze laadt |
| `solar_power_w` | [zonne-energie voor de auto](#zonne-energie-voor-de-auto) |
| `grid_overrun` | `true` of `false`: het [signaal limiet overschreden](#het-signaal-limiet-overschreden-sturen) |

- **Decimalen zijn prima**: `2300.5`. Een gewoon getal, met een punt, zonder aanhalingstekens en zonder eenheid.
- **W, nooit kW.** Voor 2,3 kW stuur je `2300`. Stuur je `2.3`, dan denkt Nova dat het huis 2 W gebruikt: de belastingbeperking beschermt je hoofdzekering dan niet meer.
- **Meerdere waarden** kunnen in één bericht: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Wordt één ervan geweigerd, dan wordt geen enkele overgenomen.
- **Een verloren waarde**: stuur `null`, bijvoorbeeld `{"grid_power_w": null}`. Nova reageert dan meteen, alsof de meter was gestopt. De laatste spanning en de ontvangen vermogenslimiet blijven in gebruik.
- **Hoe vaak**: zoals via MQTT, met een vast interval, bijvoorbeeld elke 30 seconden, en alleen verse waarden. Stoppen de waarden, dan past Nova toe wat je hebt gekozen voor een gestopte meter, na de vertraging die bij **Belastingbeperking** is ingesteld.
- **Tijdens een firmware-update** van de laadpaal kan een bericht worden geweigerd. Stuur het volgende bericht met een verse waarde. Bewaar nooit een oude waarde om die later te sturen.

### Het token

Het token is een lang geheim waarmee een verzender waarden aan de laadpaal kan geven.

1. Open **Instellingen** > **Toegang**. Tik onder **HTTP-token** op **Token aanmaken**.
2. Typ het installateurswachtwoord en bevestig.
3. Tik meteen op **Kopiëren**: het token wordt maar één keer getoond.

- Er is **één token** voor alle verzenders, en het verloopt niet. Het blijft na een herstart of een wachtwoordwijziging. Een fabrieksreset verwijdert het.
- Het kan **alleen waarden sturen**. Het kan geen instelling wijzigen en het laden niet bedienen.
- **Token vervangen** als je het kwijt bent of denkt dat iemand het heeft gezien. Het oude stopt meteen: geef het nieuwe aan elke verzender.
- **Token intrekken** als je HTTP niet meer gebruikt. Ontvangen waarden verouderen dan, alsof de verzender was gestopt. De laatste spanning en de laatst ontvangen vermogenslimiet blijven in gebruik tot een herstart of een opslag van de instellingen.

HTTP is **niet versleuteld**: iemand op je lokale netwerk kan het token lezen, het opnieuw sturen, of valse waarden sturen. Gebruik het alleen op een netwerk dat je vertrouwt, en open het nooit voor internet.

### Vanuit Home Assistant

Dit stuurt elke 30 seconden één sensor, ongewijzigd. Zet het token in `secrets.yaml`, na het woord `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

In `configuration.yaml`, en herstart daarna Home Assistant:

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

Dan deze automatisering:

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

- Het commando stuurt `sensor.grid_power` zoals die is: die moet **in W** zijn, met het teken uit de tabel. Is dat niet zo, vervang dan de **hele laatste regel** van `payload` door de ene regel die past:
  - in kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - in W, met het omgekeerde teken: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - in kW **en** met het omgekeerde teken: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Een sensor die `unavailable` of `unknown` is, wordt als `null` verstuurd.
- Een sensor die niet meer meldt, wordt **niet verstuurd**, zodat een oude waarde nooit als nieuw geldt. Verwijder deze controle niet.
- `mode: single` start nooit een tweede bericht zolang er nog één onderweg is, en `timeout: 5` geeft op na 5 seconden.
- **Voor een andere waarde** maak je op dezelfde manier een tweede commando en een tweede automatisering, zodat elke sensor zijn eigen controle heeft. Niet voor de vermogenslimiet: die wordt één keer per wijziging verstuurd, niet elke 30 seconden.

Home Assistant toont geen fout wanneer de laadpaal een bericht weigert: kijk onder **Instellingen** > **Systeem** > **Logboeken** naar `Status code`, en zie [Probleemoplossing](troubleshooting.md#waarden-verstuurd-via-http).

## Late waarden

Sommige meters sturen hun ampère later dan hun watt, waardoor het laden zonder reden vertraagt of pauzeert. Om dit te controleren, terwijl de auto niet laadt:

1. Volg vermogen en stroom in **Metingen**.
2. Zet een waterkoker aan, en een minuut later weer uit.
3. Ampère maal ongeveer 230 moet samen met de watt bewegen (bij drie fasen tel je de drie op).

Blijven de ampère achter, laat dan **Stroomlimiet per fase (A)** leeg en gebruik alleen de vermogenslimiet. Bij drie fasen is dan geen enkele fase beschermd.

## Als de instellingen verloren zijn

Toont Nova **MQTT-instellingen onleesbaar**, dan staat MQTT uit en zijn de instellingen weg. Vul **MQTT** opnieuw in en sla op, en daarna elk topic in **Metingen**. Vergeet **Ontvangen vermogenslimiet** niet: zonder die geldt alleen je eigen limiet, en niets laat je dat weten.

## Meer details

**Bewaarde waarden.** Laat **Bewaarde waarden gebruiken** uit. Een bewaard bericht kan uren oud zijn. Staat het uit, dan negeert Nova het en telt het onder **Genegeerde berichten**. Staat het aan, dan toont Nova het als `bewaard, leeftijd van de meting onbekend`; voor de belastingbeperking kan het de stroom alleen verlagen. **Ontvangen vermogenslimiet** wordt in beide gevallen geaccepteerd.

**Topics.** Geen `+` of `#`, geen `/` aan een van de uiteinden, geen `$` aan het begin, en elk maar één keer gebruikt. Ze mogen niet onder het eigen **Basistopic voor gepubliceerde waarden** van Nova vallen (`nova/<device id>`, tenzij je dat wijzigt). Nova publiceert `online` of `offline` op `<base>/availability`.

**Testen zonder meter.** Met `nova/meter/grid_current_l1` in de rij L1 toont dit `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Vraagt de broker om een wachtwoord, voeg dan `-u <user> -P <password>` toe aan de testcommando’s.
