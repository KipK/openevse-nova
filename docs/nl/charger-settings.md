[English](../en/charger-settings.md) · [Alle handleidingen](README.md)

# De instellingen van de controller

De **controller** is het onderdeel van de laadpaal dat het laden uitvoert en de veiligheidscontroles doet; Nova stuurt hem aan. Deze handleiding legt zijn instellingen uit. Ze is bedoeld voor de installateur, of voor wie het installateurswachtwoord kent.

[Maximale stromen](#de-drie-maximale-stromen) · [Spanning](#spanningsniveau) · [Kabel](#kabeldetectie) · [Veiligheid](#beveiliging) · [Kalibratie](#kalibratie-van-de-stroom) · [Herstart](#de-controller-herstarten)

Elke instelling wordt op zichzelf opgeslagen, en de pagina toont daarna de waarde die van de laadpaal wordt teruggelezen. Maak de auto los voordat je een instelling van de controller wijzigt: zolang de auto is aangesloten, zijn die grijs. **Niet beschikbaar op deze laadpaal** of **Deze laadpaal kan deze instelling niet wijzigen.**: je laadpaal heeft die instelling niet.

## De drie maximale stromen

Ze staan onder **Instellingen** > **Elektrische installatie**: de eerste onder **Instellingen van Nova**, de andere twee onder **Instellingen van de controller (EVSE-module)**. Voorbeeld: een circuit van 20 A en een laadpaal van 32 A.

| Instelling | Wat ze beschermt | In het voorbeeld |
|---|---|---|
| **Maximale stroom van het circuit** | de bedrading en de automaat: Nova vraagt nooit meer. Dit is de waarde die je wijzigt als het circuit verandert | 20 |
| **Maximum van de controller** | het circuit altijd, ook wanneer Nova de laadpaal niet aanstuurt, bijvoorbeeld direct na een herstart | 20 of lager |
| **Maximum van de hardware** | de laadpaal zelf | 32 |

- De schuif van het circuit stopt bij het maximum van de hardware: de laadpaal kan niet meer geven. Die van de controller stopt bij het laagste van de twee. Om die te verhogen, verhoog je eerst die van het circuit, als de bedrading en de automaat dat toelaten.
- Houd het maximum van de controller niet hoger dan dat van het circuit. Is het lager, dan beperkt ook dit maximum het laden. Is het hoger, dan waarschuwt de pagina je.
- Het maximum van de hardware is de waarde die op de laadpaal is aangegeven, **niet die van het circuit**. Het kan **maar één keer** worden ingesteld, en alleen als het nog nooit is ingesteld: anders toont de pagina het zonder dat je het kunt wijzigen. **Opslaan** werkt pas nadat je de schuif hebt verplaatst, ook als je hem terugzet naar dezelfde waarde. Een waarde die te laag is, kan nooit meer worden rechtgezet.

## Spanningsniveau

**120 V** of **208 tot 240 V** (het geval in Europa). Om dit te wijzigen, kies je eerst de modus **Uit** op het scherm **Laden**. Controleer daarna het maximum van de controller voordat je **Uit** verlaat.

## Kabeldetectie

De laadpaal leest dan hoeveel stroom de laadkabel aankan.

- **Zet dit aan** voor een stopcontact dat een losse kabel accepteert.
- **Laat dit uit** als de kabel aan de laadpaal vastzit: hij kan weigeren te laden, met de storing **Kabelcapaciteit niet gevonden**. Maak dan de auto los en zet het uit.

Wanneer de kabel minder aankan dan de andere limieten, toont het scherm **Laden** **De kabel beperkt tot …**. De laagste limiet wint altijd ([de meldingen](troubleshooting.md#waarom-wordt-het-laden-beperkt-of-gepauzeerd)).

## Beveiliging

**Instellingen** > **Beveiliging** vraagt altijd om het wachtwoord. Laat elke controle aan. **Een controle die steeds faalt, is een reden om een elektricien te bellen, niet om die uit te zetten.**

| Controle | Wat ze doet | Zonder deze controle |
|---|---|---|
| **GFCI-zelftest** | controleert of de beveiliging van de laadpaal tegen lekstroom werkt | die beveiliging wordt niet meer gecontroleerd |
| **Diodecontrole** | controleert of er echt een voertuig aan het eind van de kabel zit | de laadpaal controleert dat niet meer |
| **Ventilatiecontrole** | weigert een voertuig te laden dat om een geventileerde ruimte vraagt | hij laadt het wel |
| **Aardingscontrole** | controleert de aardverbinding | de laadpaal kan laden zonder aarding |
| **Controle vastgelopen relais** | controleert of de interne schakelaar van de laadpaal opent | de stekker kan zonder voertuig onder spanning blijven staan, en niets meldt dat |
| **Temperatuurcontrole** | verlaagt of stopt het laden als de laadpaal te heet wordt | dat gebeurt niet meer |
| **Overstroomcontrole** | stopt een voertuig dat meer trekt dan is toegestaan | het wordt niet meer gestopt |
| **Vergrendeling bij opstarten** | na een herstart wacht de laadpaal op Nova voordat hij laadt | de laadpaal kan zelf een laadbeurt starten, ook in **Uit** of gepauzeerd, op zijn eigen maximum, tot Nova het overneemt |

Om een controle uit te zetten, lees je de zin die wordt getoond en tik je daarna op **Uitzetten**. De laadpaal toont daarna de waarschuwing **Een beveiliging staat uit**, behalve bij de GFCI-zelftest. Om de **Vergrendeling bij opstarten** uit te zetten, kan de pagina je vragen eerst de modus **Uit** te kiezen.

- **GFCI-zelftest**: zet dit alleen uit als het circuit een eigen GFCI heeft. Herstart daarna de [controller](#de-controller-herstarten) vóór de volgende laadbeurt.
- **Relais vastgelopen**: als het relais vastzit, kan de stekker nu onder spanning staan. Zet het circuit uit bij de automaat en laat het relais controleren.
- **Temperatuur en overstroom**: op sommige controllers is dit één instelling. Als je er één uitzet of aanzet, gebeurt hetzelfde met de andere, en de pagina toont beide. Gaat de overstroomcontrole niet weer aan, zet dan eerst de temperatuurcontrole aan.
- Blijft de laadpaal een storing melden nadat een controle is uitgezet, dan vraagt de pagina je om de controller te herstarten.

**Storingstellers**: een getal dat omhooggaat, betekent een probleem: bel een elektricien ([wat ze tellen](troubleshooting.md#staat-van-de-laadpaal)). **Op nul zetten** wist ook het eigen energietotaal van de controller; dat van Nova blijft bewaard.

## Kalibratie van de stroom

Onder **Instellingen** > **Energieteller**. De gemeten energie, de belastingbeperking en de overstroomcontrole steunen op deze meting: wijzig haar alleen als een stroomtang een verschil laat zien.

- **Schaalfactor**: hoe hoger die is, hoe groter de gemeten stroom.
- **Offset (mA)**: een vaste correctie in milliampère, die van de gemeten stroom wordt afgetrokken. Laat de getoonde waarde meestal staan.

Een stroomtang meet één draad, in een meterkast of behuizing: laat dat over aan een elektricien.

1. **Noteer beide getoonde waarden**, bijvoorbeeld 220 en 0.
2. Start een laadbeurt. Vergelijk de **Gemeten stroom** (scherm Laden, **Details**) met de stroomtang: bijvoorbeeld Nova 15 A, stroomtang 16 A.
3. Maak de auto los. Hier meet Nova te laag: verhoog de factor een beetje, bijvoorbeeld naar 230. Meet Nova te hoog, verlaag hem dan. Tik op **Opslaan**.
4. Sluit de auto weer aan, vergelijk opnieuw en pas aan tot de twee waarden dicht bij elkaar liggen.

**Om terug te gaan**, typ je de waarden die je had genoteerd en sla je op. Sommige oudere controllers slaan een negatieve offset verkeerd op: de waarde die na het opslaan wordt getoond, is dan niet die je typte. Typ dan 0 als offset en sla op.

## Schermtype

Onder **Instellingen** > **Lampje en scherm**, bij **Schermtype**: kies **Kleur** of **Zwart-wit**, naargelang het scherm van je laadpaal.

## De controller herstarten

Onder **Instellingen** > **Firmware** tik je op **De controller herstarten**, daarna op **Herstart bevestigen**. Reken op maximaal 25 seconden.

Dit is nuttig na een mislukte GFCI-zelftest, of nadat een controle is uitgezet. Nova wordt er niet door herstart, er verandert geen instelling en er wordt niets hersteld: blijft de oorzaak bestaan, dan komt de storing terug. Een gepauzeerde laadbeurt blijft gepauzeerd.

| Melding | Wat je moet doen |
|---|---|
| **Pauzeer eerst het laden.** | Tik op **Pauzeren** op het scherm Laden |
| **Maak eerst de auto los.** | Maak hem los. Bij een storing van een vastgelopen relais zet je het circuit uit bij de automaat voordat je aan de stekker komt |
| **Wacht een minuut en probeer het dan opnieuw.** | Wacht |
| **Zet het circuit uit bij de automaat en laat het relais controleren.** | Doe dat, en probeer niet opnieuw |
| **Zet de laadpaal uit en weer aan bij de automaat.** | Doe dat. Dit heft een pauze op |
| **Het antwoord is verloren gegaan.** | De herstart kan wel zijn gebeurd. Kijk op het scherm Laden voordat je opnieuw probeert |
| **Hij meldt een storing: …** | De controller is herstart, maar er blijft een storing: zie [probleemoplossing](troubleshooting.md#als-er-iets-niet-klopt) |
