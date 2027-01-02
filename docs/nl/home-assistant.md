[English](../en/home-assistant.md) · [Alle handleidingen](README.md)

# Nova in Home Assistant

Home Assistant kan je laadpaal tonen, en hem bedienen als je dat toestaat. Er wordt niets toegevoegd tot je het aanzet.

Deze pagina gaat over het tonen van de laadpaal in Home Assistant. Om alleen meter- of autowaarden te sturen zonder MQTT, zie [Waarden via HTTP versturen](home-meter.md#de-waarden-via-http-versturen).

## Inschakelen

Je hebt Home Assistant nodig met de integratie **MQTT**, en Nova [verbonden met dezelfde broker](home-meter.md#verbinden-met-de-broker).

1. Open in Nova **Instellingen** > **MQTT** met het installateurswachtwoord.
2. Vink **Home Assistant** aan en tik op **Opslaan**.
3. Binnen 30 seconden toont Home Assistant één nieuw apparaat onder **Instellingen** > **Apparaten en diensten** > **MQTT**. Het heeft de naam van je laadpaal.

Om de laadpaal vanuit Home Assistant te bedienen, vink je ook **Commando’s accepteren** aan. **Iedereen die op de broker kan publiceren, kan dan het laden sturen.** Houd de broker op je thuisnetwerk, met een wachtwoord. Je kunt ook [de verbinding versleutelen](home-meter.md#versleutel-de-verbinding).

Staat belastingbeperking of zonneladen aan, lees dan [dit](#voordat-je-een-optie-wijzigt) voordat je opslaat.

## De kaart voor je dashboard

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) toont je laadpaal en bedient hem vanaf een dashboard: status, vermogen, stroomlimiet, modus, Boost, laadlimiet. Je kiest de laadpaal, de kaart vindt de rest.

<img src="../images/home-assistant-card.png" alt="De kaart: zonneladen op 2,5 kW, batterij op 64% met een limiet van 80%, stroomschuif, modus, pauze en Boost" width="320">

Je hebt Home Assistant 2026.11 of nieuwer nodig, en een beheerdersaccount om de kaart te installeren.

1. Open in Home Assistant **Instellingen** > **Marketplace** > **Via link toevoegen**.
2. Plak `https://github.com/KipK/openevse-nova-card`, voeg hem toe en installeer daarna **OpenEVSE Nova Card**.
3. Laad de pagina opnieuw. Voeg op je dashboard de kaart **OpenEVSE Nova** toe en kies je laadpaal.

Zonder **Commando’s accepteren** toont de kaart alleen gegevens. Hoe je de kaart afleest, of wat je doet als er iets misgaat, staat in [de handleiding van de kaart](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Wat er verschijnt

De namen staan in het Engels, wat de taal van Home Assistant ook is. Heeft de laadpaal geen stroom of geen netwerk, dan worden ze allemaal als niet beschikbaar getoond.

- **Laden**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Limieten en modi**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Met zonneladen aan**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Met belastingbeperking aan**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Met een van beide**: Grid power.
- **Met [voertuigtopics](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, en de twee instellingen Session battery limit en Session range limit.
- **Wanneer [een badge vereist is](badges.md)**: Badge access, Start without badge allowed. Nooit de naam of het nummer van een badge.
- **Met de planning aan**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Tijdvakken wijzig je in Nova, niet in Home Assistant.

**Charge enabled** staat uit wanneer het laden stilligt tot jij ingrijpt: modus Uit, een pauze, een stop door iets anders, een laadlimiet van deze laadbeurt die is bereikt, of een auto die [wacht op Start](user-guide.md#start-each-charge-yourself). Hij blijft aan terwijl Nova alleen wacht, bijvoorbeeld op de planning of de zon.

**Current limit** is de waarde die je koos. **Permitted current** is wat Nova nu toestaat, en **Limited by** zegt waarom. **Current** is wat de auto echt opneemt.

**Total energy** kun je toevoegen aan het energiedashboard.

## Een voorbeeld: een melding wanneer het laden stopt

Maak een nieuwe automatisering, open die als YAML en plak dit. Vervang de twee entiteits-ID’s door die van jou: klik op de apparaatpagina op **Charging**, daarna op het tandwiel, en kopieer de **Entiteits-ID**. Doe hetzelfde voor **Session energy**. Vervang `notify.mobile_app_my_phone` door je telefoon.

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

## Commando’s accepteren

Met **Commando’s accepteren** aan krijg je ook:

- **Charge enabled** wordt een schakelaar: uit pauzeert, aan hervat. Weigert Nova om te hervatten, dan blijft de schakelaar uit en zegt **Command refused** waarom. Gebruik geen automatisering die hem steeds weer aanzet: die zou een bereikte laadlimiet van de laadbeurt wissen, en het laden begint opnieuw. Heeft de laadpaal een storing, vertrouw dan **Status**, niet deze schakelaar. Vraagt de laadpaal om een badge, dan start het laden alleen als [starten zonder badge](badges.md#starten-zonder-badge) is toegestaan.
- Knoppen: **Boost until unplugged** (Boost tot het losmaken), **Stop Boost** (Boost stoppen), **Clear session limit** (limiet van de laadbeurt wissen).
- **Temporary limit command**: een stroom in mA, een spatie, en een duur in seconden (1 minuut tot 24 uur). `8000 7200` betekent 8 A gedurende 2 uur. `0` verwijdert hem. De klok van de laadpaal moet ingesteld zijn. Dit veld kan het laatst verstuurde commando tonen, ook als het is geweigerd: lees het resultaat bij **Temporary limit** en **Temporary limit left**.
- **Command refused**: een gebeurtenis die zegt waarom een commando niet is toegepast.

Vijf waarden worden instellingen die je kunt wijzigen: **Charging mode** (een lijst), **Current limit** (van 6 A tot het installateursmaximum), **Boost time**, **Session energy limit** en **Session time limit**. Bij de laatste drie betekent `0`: geen. Gebruik anders minstens 15 minuten voor Boost, 1 kWh voor energie en 5 minuten voor tijd. Ligt het installateursmaximum onder 6 A, dan kun je **Current limit** niet wijzigen.

Met [voertuigtopics](vehicle.md) stoppen **Session battery limit** (%) en **Session range limit** (km of mi) het laden bij die waarde. `0` betekent geen limiet. Een limiet wordt geweigerd zolang Nova de waarde van de auto niet heeft. Het aan- of uitvinken van **Commando’s accepteren** vervangt deze twee ook.

De limieten van Nova en van de installateur blijven gelden. Geen enkele instelling van de installateur kan worden gewijzigd.

**Wanneer je Commando’s accepteren aan- of uitvinkt**, worden deze vijf en **Charge enabled** vervangen door nieuwe entiteiten. De namen die je eraan gaf en de automatiseringen die ze gebruiken, gaan verloren: controleer daarna je automatiseringen. Beslis daarom vroeg.

### Een tijdelijke limiet met twee schuiven

Maak een script, open het in YAML en plak dit. Vervang de ID door die van je entiteit **Temporary limit command**, en `16` door je maximum.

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

Bij het starten vraagt Home Assistant naar de stroom en de duur.

## Goede gewoonten

- **Een commando kan verloren gaan**, zonder melding, bijvoorbeeld terwijl de **MQTT**-instellingen worden opgeslagen. Controleer **Status** na een belangrijk commando. Bij een slecht netwerk kan een commando ook tot 45 seconden te laat aankomen.
- **[Een taal toevoegen](user-guide.md#choose-your-language) stopt MQTT** hooguit 30 seconden. De laadpaal toont dan als niet beschikbaar, en een commando dat dan wordt verstuurd, gaat verloren.
- **Stuur dezelfde laadlimiet niet steeds opnieuw.** Elke keer begint de telling opnieuw op nul, zodat de limiet misschien nooit wordt bereikt.
- **Wijzig de modus of de stroomlimiet niet voortdurend** (elke paar seconden of minuten, de hele dag). Elke wijziging kan worden weggeschreven naar het geheugen van de laadpaal, dat slijt.
- **Wordt een stop geweigerd** (**Command refused** zegt `busy` of `outcome_unknown`), controleer dan **Status**. Laadt de auto nog, verstuur het dan opnieuw.
- Publiceer je zelf commando’s, stel dan nooit `retain` in. Nova negeert bewaarde commando’s, maar met MQTT 3.1.1 kan een oud commando als nieuw terugkomen, bijvoorbeeld als twee brokers aan elkaar zijn gekoppeld.

## Voordat je een optie wijzigt

Het opslaan van de MQTT-instellingen, ook van deze twee vakjes, zorgt dat Nova de meterwaarden vergeet en opnieuw verbindt. Met belastingbeperking aan pauzeert het laden, of gaat het naar 6 A zoals je instellingen zeggen, tot er nieuwe waarden binnenkomen. Dat kan meer dan een minuut duren. Hetzelfde geldt voor een laadbeurt met zonneladen. Kies een moment waarop dat niet uitmaakt.

## Als je broker toegangsregels heeft

Sla dit over met de Mosquitto-add-on en de standaardinstellingen.

Vervang `nova/garage` door het **Basistopic voor gepubliceerde waarden** op de pagina **MQTT**. Nova moet:

- schrijven naar `nova/garage/#` en `homeassistant/#`;
- `nova/garage/set/+` (commando’s) en `homeassistant/status` lezen;
- je [meettopics](home-meter.md#metingen-kiezen) en [voertuigtopics](vehicle.md#wanneer-de-broker-weigert) lezen, als je die gebruikt.

Voor een Mosquitto-toegangsbestand:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Doen commando’s niets, controleer dan of lezen van `set/+` is toegestaan. Mosquitto geeft hiervoor geen melding; sommige andere brokers laten op de Nova-pagina `De broker laat geen commando’s door.` zien. Metingen werken nog steeds. Blijft de verbinding juist wegvallen, vink dan de twee vakjes uit of corrigeer de regels.

Met MQTT 3.1.1 verbreekt een bericht van meer dan 512 bytes op een commando-topic de verbinding. Was het bewaard, verwijder het dan bij de broker.

De commando-topics, onder `nova/garage/set/`, zijn `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (stuur `ON` om te hervatten, `OFF` om te pauzeren), en `boost`, `stop_boost`, `clear_session_limit` (stuur `PRESS`). `mode` accepteert `normal`, `off`, `solar` of `scheduled`. De andere verwachten een geheel getal in de eenheid waarmee hun naam eindigt (mA, s, Wh, %), en `session_limit_range` in de eenheid die voor het bereik is gekozen (km of mijl); `temporary_limit` verwacht mA, een spatie en seconden.

## Alles verwijderen

1. Laat MQTT aan. Vink in **Instellingen** > **MQTT** **Home Assistant** (en **Commando’s accepteren**) uit en tik op **Opslaan**.
2. Wacht 30 seconden: het apparaat verdwijnt uit Home Assistant.

Blijft het staan (de laadpaal is in de tussentijd herstart), vink dan **Home Assistant** aan, sla op, haal het vinkje daarna weg en sla opnieuw op.

Heb je MQTT eerst uitgezet, de broker veranderd, de laadpaal vervangen of gereset, verwijder dan het apparaat in Home Assistant: **Instellingen** > **Apparaten en diensten** > **MQTT**, open het apparaat, en kies daarna **Verwijderen** in het menu.
