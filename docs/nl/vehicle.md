[English](../en/vehicle.md) · [Alle handleidingen](README.md)

# De batterij van mijn auto

[Gaat het laden niet verder na een pauze?](#laden-hervat-niet) De twee opties hiervoor werken zonder MQTT.

Nova kan het batterijniveau of de actieradius van je auto tonen, en een laadbeurt stoppen bij 80 % of bij 300 km.

Nova praat niet met de auto. Iets in je huis moet deze waarden al kennen, bijvoorbeeld de Home Assistant-integratie van je auto of TeslaMate, en ze via MQTT of [via HTTP](#waarden-via-http-versturen) sturen.

## Wat je nodig hebt

- Nova [verbonden met je MQTT-broker](home-meter.md#verbinden-met-de-broker), of een [token voor HTTP](home-meter.md#het-token).
- Via MQTT één **topic** (een berichtnaam) voor elke waarde die je hebt. Elk bericht bevat alleen een getal.

| Waarde | Versturen | Voorbeeld |
|---|---|---|
| Batterijniveau | procent, 0 tot 100 | `62` |
| Actieradius | km of mijl, 0 tot 2000 | `312.5` |
| Resterende laadtijd | **seconden** | `5400` voor 1 uur 30 |
| De eigen laadlimiet van de auto | procent, 0 tot 100 | `90` |

Alle vier zijn optioneel. Stuur geen tekst, geen eenheid en geen JSON: `62 %` en `{"level": 62}` worden niet gelezen.

## De topics instellen

1. Open in Nova **Instellingen** > **Auto** met het installateurswachtwoord.
2. Kies voor elke waarde die je hebt **Bron** > **MQTT** en vul het topic in, bijvoorbeeld `car/soc` en `car/range`. Kies voor HTTP **HTTP** en zie [hieronder](#waarden-via-http-versturen).
3. Kies voor de actieradius **km** of **mi**, de eenheid die je verzender gebruikt. Nova rekent niets om.
4. Tik op **Opslaan**.

Staat MQTT aan, dan verbindt Nova bij het opslaan opnieuw met de broker. Staat belastingbeperking aan en wordt de meter via MQTT gelezen, dan kan het laden even pauzeren.

## Waarden versturen vanuit Home Assistant

Maak een nieuwe automatisering, open die als YAML en plak dit. Vervang de twee sensornamen door die van je auto.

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

- Ze stuurt een waarde als die verandert, en slaat `unavailable` en `unknown` over.
- `retain: true` laat de broker de laatste waarde bewaren, zodat Nova die na een herstart toont.

### Resterende tijd

Nova toont die alleen **tijdens een laadbeurt**, zodra je auto een nieuwe waarde stuurt. De rest van de tijd is ze in Home Assistant onbekend, ook als de broker een oude waarde bewaart: die zou niet meer kloppen.

Nova verwacht **seconden**. Geeft je auto **uren**, maak dan een **tweede** automatisering alleen voor de resterende tijd, en wijzig de eerste niet:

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

Vul dan `car/time_left` in Nova in.

### Met TeslaMate

TeslaMate stuurt al `battery_level`, `est_battery_range_km` en `charge_limit_soc` als getallen: vul de topics ervan in Nova in. De waarde `time_to_full_charge` staat in uren. Reken dat om met deze automatisering, en vul daarna `car/time_left` in Nova in:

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

## Waarden via HTTP versturen

Maak eerst [een token aan](home-meter.md#het-token), kies daarna **HTTP** voor elke waarde onder **Instellingen** > **Auto** en tik op **Opslaan**. Lees de waarschuwing over HTTP met het token.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

De velden zijn `soc_pct` (batterij, %), `range_km` of `range_mi` (de eenheid die op de pagina is gekozen), `charge_time_left_s` (**seconden**) en `charge_limit_pct` (%). Decimalen worden geaccepteerd. Stuur `null` wanneer de auto geen waarde meer geeft: Nova toont die dan meteen niet meer.

**Stuur een waarde alleen als ze verandert.** Een herhaalde oude waarde lijkt nieuw en kan een laadbeurt ook te vroeg stoppen. Controleer de waarde en hoe oud ze is op de pagina.

### Vanuit Home Assistant

Zet het token in `secrets.yaml`, zoals [voor de meter](home-meter.md#vanuit-home-assistant), en voeg dit toe aan `configuration.yaml`:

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

Heb je al een regel `rest_command:`, voeg dan alleen toe wat eronder staat. Herstart Home Assistant, en maak daarna deze automatisering met je twee sensoren:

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

Ze stuurt een waarde als die verandert, `null` wanneer die `unavailable` of `unknown` wordt, en het ene bericht na het andere. Voor mijl schrijf je `range_mi`.

Na een herstart van de laadpaal of een opslag van de instellingen komt een waarde terug bij de volgende wijziging.

## Wat je ziet

Zodra een auto is aangesloten, toont het scherm **Laden** het batterijniveau, of anders de actieradius. **Details** toont elke waarde en wanneer ze binnenkwam.

Een grijze waarde is ouder dan een uur, of van onbekende leeftijd. Na 24 uur zonder nieuws toont Nova ze niet meer. Losmaken wist de waarden niet.

**Eén auto per laadpaal.** Nova kan niet zien welke auto is aangesloten. Bij twee auto’s moeten de topics gaan over degene die laadt.

## Stoppen bij een batterijniveau of een actieradius

1. Open **Laadlimiet** > **Deze laadbeurt**.
2. Kies **Batterij** of **Actieradius**. Ze verschijnen alleen zolang Nova de waarde heeft.
3. Stel de hoeveelheid in en tik op **Limiet toepassen**.

Het scherm toont bijvoorbeeld **62 / 80 %**. Losmaken haalt de limiet weg. Staat de eigen limiet van de auto lager, dan stopt de auto eerder.

Als de auto niets meer laat horen, **gaat het laden door**. Een limiet is een hulpmiddel: je auto beschermt zijn batterij ook zelf.

## Wanneer een limiet niet stopt, of te laat stopt

Nova stopt alleen bij een **nieuwe** waarde die de auto stuurt nadat je hem hebt aangesloten.

- **De auto meldt zich zelden**, of slaapt. Het laden stopt bij het volgende bericht, misschien ruim boven je limiet.
- **De auto herhaalt de waarde van eerder.** Aangesloten op 85 % met een limiet van 80 %, stopt het laden pas als de auto een ander getal meldt, zoals 86 %. Het scherm zegt **Wachten op een nieuwe waarde van de auto**.
- **Nova heeft net opnieuw verbinding gemaakt met de broker.** De waarde die de broker dan teruggeeft (bewaard dankzij `retain: true`) wordt getoond, maar stopt nooit een laadbeurt. Nieuwe berichten wel.
- **De eenheid van de actieradius is gewijzigd.** Verwijder de limiet en stel hem opnieuw in.

Na **Hervatten zonder limiet** is er geen limiet meer. Als een automatisering van jou de limiet steeds opnieuw instelt, stopt ze het laden opnieuw.

Een automatisering moet **één limiet** herhalen. Herhaalt ze zowel 80 % als 300 km, dan vervangt elk het andere: een gestopte laadbeurt start weer en stopt opnieuw.

## Wanneer de broker weigert

Heeft je broker toegangsregels, sta Nova dan toe elk voertuigtopic te **lezen**. Voor een Mosquitto-toegangsbestand:

```text
user nova
topic read car/soc
topic read car/range
```

Een geweigerd topic wordt gemarkeerd op zijn rij in **Instellingen** > **Auto**.

Met MQTT 3.1.1 verbreekt een bericht van meer dan 512 bytes de verbinding, en belastingbeperking vertraagt of pauzeert het laden dan. Was het bericht bewaard, verwijder het dan bij de broker, of maak het topic leeg in Nova.

## Laden hervat niet

De derde schakelaar daar, **Handmatig starten**, is iets anders: zie [Elke laadbeurt zelf starten](user-guide.md#elke-laadbeurt-zelf-starten).

Hervat het laden normaal, laat dan beide opties uit. Zo niet, controleer dan eerst de eigen timer en laadlimiet van de auto. Start de auto pas weer als je hem ontgrendelt of opnieuw aansluit, dan is hij misschien in slaap gevallen.

Probeer in **Instellingen** > **Auto** één optie tegelijk. Tik op **Opslaan** net onder de schakelaars. Wijzigingen gelden meteen, zonder MQTT.

- **De auto wakker maken**. Als Nova het laden hervat en de auto een minuut geen stroom vraagt, pauzeert Nova, onderbreekt kort het signaal naar de auto en biedt daarna weer stroom aan. De onderbreking duurt 10 seconden bij de eerste poging en 30 seconden bij de tweede. De laadpaal kan tijdens elke onderbreking "Disabled" of "Uitgeschakeld" tonen. In de modus Zon wacht elke poging opnieuw op genoeg zon.
- **Korte laadbeurt bij aansluiten**. Zou de auto moeten wachten op zon of op een gepland tijdvak, dan laat Nova hem eerst 30 seconden laden, op maximaal 8 A. Daarna wacht hij. **Dit kan stroom uit het net gebruiken**, ook buiten je gebruikelijke uren. Probeer deze optie de volgende keer dat je de auto aansluit. Een handmatige pauze en belastingbeperking blijven gelden.

Resultaten hangen af van de auto. Na twee mislukte pogingen zegt het scherm **Laden** dat de auto geen stroom vraagt. Hij is misschien vol, wacht op zijn eigen timer of slaapt.

[Meld je resultaten op GitHub](https://github.com/KipK/openevse-nova/issues), ook als geen van beide opties heeft geholpen. Vermeld het model en het bouwjaar van de auto, de laadmodus, wat het laden heeft gepauzeerd en hoe lang, welke opties je hebt ingeschakeld, en of het laden bij de eerste poging, bij de tweede of helemaal niet hervatte.
