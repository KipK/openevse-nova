[English](../en/troubleshooting.md) · [Alle handleidingen](README.md)

# Probleemoplossing

Tik op het scherm **Laden** op een waarschuwing, of open **Details** om te zien wat het laden tegenhoudt.

- [De pagina opent niet, of de laadpaal toont een storing](#als-er-iets-niet-klopt)
- [Het laden gaat traag of pauzeert](#waarom-wordt-het-laden-beperkt-of-gepauzeerd)
- [De laadpaal is heet](#de-laadpaal-is-heet) of [een veiligheidscontrole staat uit](#staat-van-de-laadpaal)
- [Waarden via HTTP worden geweigerd of ontbreken](#waarden-verstuurd-via-http)
- [Een update werkt niet](#een-update-werkt-niet)
- [Een taal komt niet aan](#een-taal-komt-niet-aan)
- [Mijn auto wacht op zon](solar-charging.md#berichten-op-het-scherm-laden) of [op een gepland tijdvak](scheduled-charging.md#tijd-en-tijdzone)
- [De laadpaal wacht op meterwaarden](load-shedding.md#als-er-iets-niet-klopt)
- [De volgende auto laadt niet](#limieten-van-de-laadbeurt-en-stroomuitval)
- [De batterijwaarde van mijn auto ontbreekt of het laden stopt niet](vehicle.md#wanneer-een-limiet-niet-stopt-of-te-laat-stopt)
- [Ik ben het installateurswachtwoord vergeten](installation.md#je-installateurswachtwoord-kwijt)

## Als er iets niet klopt

| Wat je ziet | Waarschijnlijke oorzaak | Wat je moet doen |
|---|---|---|
| De pagina opent niet | Telefoon op een ander netwerk, of het IP-adres van de laadpaal is veranderd | Verbind met je thuis-Wi-Fi. Zoek het IP-adres in de apparatenlijst van je router. Controleer of de laadpaal stroom heeft |
| **Geen verbinding met de laadpaal. Opnieuw verbinden…** | Wi-Fi is zwak of de laadpaal staat uit | Ga dichter bij je router en controleer de stroom |
| **De laadpaal heeft de live verbinding geweigerd.** | Er staan te veel pagina's of apparaten open | Sluit andere pagina's |
| **Laden uit** | De modus is **Uit** | Tik op **Terug naar Normaal** |
| **Gepauzeerd. Druk op Hervatten om te laden.** | Iemand heeft het laden gepauzeerd, of de laadpaal stond al stil toen Nova opnieuw startte | Druk op **Hervatten** |
| **Druk op Start om te laden.** | Je hebt gekozen om [elke laadbeurt zelf te starten](user-guide.md#elke-laadbeurt-zelf-starten) | Druk op **Start**. Geen knop? Controleer of de auto is aangesloten |
| Laden start niet volgens planning | De auto kan in slaap zijn gevallen terwijl hij wachtte | Controleer de [klok van de laadpaal en de geplande dagen](scheduled-charging.md). Zijn die juist, controleer dan of de auto slaapt |
| **Stel eerst de klok van de laadpaal in.** | De laadpaal kent de tijd niet | Controleer of je Wi-Fi internet heeft |
| **De laadcontroller reageert niet** | De twee delen van de laadpaal praten niet meer met elkaar | Zet de automaat van de laadpaal een minuut uit en weer aan. Dit annuleert een pauze. Blijft de melding staan, bel dan je installateur |
| **Storing van de laadpaal** | De laadpaal heeft een elektrisch probleem gevonden | Zie hieronder |

**Storing van de laadpaal.** Open **Details** en noteer de naam en de code van de storing. Zet de automaat van de laadpaal uit en maak daarna de auto los. Raak een beschadigde kabel niet aan. Ziet er niets verbrand uit, zet de automaat dan één keer weer aan. Komt de storing terug, laat de automaat dan uit en bel een elektricien.

Voor al het andere (een ander Wi-Fi-netwerk, een kwijtgeraakt wachtwoord, een update), zie de [installatiehandleiding](installation.md).

## Waarden verstuurd via HTTP

De laadpaal antwoordt op elk bericht. `{"accepted":true}` betekent dat hij de waarden heeft. Anders:

| Antwoord | Wat je moet doen |
|---|---|
| `401` | Het token is fout, vervangen of ingetrokken. Controleer de regel `Bearer`, of [maak een nieuw token aan](home-meter.md#het-token) |
| `403` | Gebruik het IP-adres van de laadpaal in het adres van de verzender |
| `409` `inputs_changed` | De instellingen zijn opgeslagen terwijl het bericht binnenkwam. Stuur het opnieuw met een verse waarde |
| `400` | Het bericht is geen gewone lijst van velden en getallen: geen eenheid, geen aanhalingstekens rond een getal, geen tijd |
| `422` met een veldnaam | Die waarde staat op de pagina niet op **HTTP**, valt buiten de toegestane grenzen (bijvoorbeeld mA in plaats van A), of de actieradius staat in de andere eenheid |
| `503` | De laadpaal is bezig, bijvoorbeeld tijdens een reset. Het volgende bericht volstaat |

**De rij zegt "De zender heeft geen waarde gemeld":** de zender heeft `null` gestuurd. Kijk naar zijn sensor. **"Nog niets ontvangen van de zender."**: er is niets binnengekomen sinds de laatste start of het laatste opslaan. Test met het [`curl`-voorbeeld](home-meter.md#de-waarden-via-http-versturen).

## Waarom wordt het laden beperkt of gepauzeerd?

De laagste limiet wint altijd. De melding op het scherm Laden noemt hem.

| Melding | Wat het betekent |
|---|---|
| **Gestopt na …, zoals gevraagd.** | [De limiet van deze laadbeurt](user-guide.md#deze-laadbeurt-stoppen-na-een-tijd-of-energie) is bereikt |
| **Gestopt bij …, zoals gevraagd.** | [Het batterijniveau of de actieradius die je hebt gekozen](vehicle.md#stoppen-bij-een-batterijniveau-of-een-actieradius) is bereikt |
| **Wachten op een nieuwe waarde van de auto.** | [Nova stopt bij de volgende nieuwe waarde van de auto](vehicle.md#wanneer-een-limiet-niet-stopt-of-te-laat-stopt) |
| **Jouw limiet is het maximum.** | Je hebt deze limiet gekozen. Verhoog hem als je wilt |
| **Installatielimiet** | Het maximum dat de installateur heeft ingesteld |
| **De kabel beperkt het laden** | Je laadkabel kan niet meer dragen: [kabeldetectie](charger-settings.md#kabeldetectie) |
| **Laadpaal warm: stroom verlaagd** | [De laadpaal beschermt zichzelf tegen hitte](#de-laadpaal-is-heet) |
| **Limiet van de controller** | Het [maximum van de controller](charger-settings.md#de-drie-maximale-stromen) |
| **Limiet door de verbinding met de controller** | Een veiligheidslimiet wanneer Nova het contact met de controller verliest |
| **Houd je badge voor om te laden.** | De laadpaal [vraagt om een badge](badges.md) |
| Een melding over de **zon** | Modus **Zon**: zie [Laden met zonne-energie](solar-charging.md#berichten-op-het-scherm-laden) |
| Een melding over de **planning**, een tijdvak of een **doel** | Modus **Gepland**: zie [Laden tegen daltarief](scheduled-charging.md) |
| Een melding over je **huis** of je **meter** | [Belastingbeperking](load-shedding.md) beschermt je hoofdzekering |
| **Storing van de laadpaal** | De laadpaal is gestopt uit veiligheid. Zie [de tabel hierboven](#als-er-iets-niet-klopt) |

Een label **Waarschuwingen** bovenaan het scherm Laden betekent dat iets je aandacht nodig heeft. Tik erop om meer te lezen.

## Een update werkt niet

Open **Instellingen** > **Firmware**. De draaiende versie verandert alleen als de update is gelukt.

| Wat de pagina zegt | Wat je moet doen |
|---|---|
| **Updates zoeken lukt niet. Je kunt een bestand versturen.** | Controleer of je telefoon of computer internet heeft. Of stuur het updatebestand |
| **De laadpaal kan GitHub niet bereiken, of de verbinding is te traag** | Controleer of je router internet heeft en of het Wi-Fi goed bij de laadpaal komt. Of stuur het updatebestand |
| **Deze versie is nog niet klaar. Probeer het over tien minuten opnieuw.** | Wacht tien minuten en controleer opnieuw |
| **Er is een laadbeurt bezig** | Tik op **Pauzeren** op het scherm **Laden**, en probeer dan opnieuw |
| **Er is geen update bezig. Probeer opnieuw.** | Het verzoek heeft de laadpaal niet bereikt. Probeer opnieuw |
| **De update is niet voltooid** of **Downloaden mislukt.** | Probeer het later opnieuw, of stuur het updatebestand |

[Zo werk je bij](user-guide.md#nova-bijwerken) · [Een bestand sturen](installation.md#de-firmware-bijwerken)

## Een taal komt niet aan

[Zo werken talen](user-guide.md#kies-je-taal)

| Wat je ziet | Wat je moet doen |
|---|---|
| Geen taalknop bovenaan | De knoppen verschijnen alleen als de laadpaal op je thuis-Wi-Fi zit en het eigen netwerk `nova-` uit staat. Heb je ooit op **English** gedrukt, kies dan onder **Instellingen** > **Taal** |
| **De laadpaal kan internet niet bereiken.** | Controleer of je router internet heeft. Wacht net na het starten van de laadpaal een minuut. Zonder internet blijft hij in het Engels |
| **Probeer het na het laden opnieuw.** | MQTT staat aan en de auto laadt. Wacht tot het einde, of tik op **Pauzeren** en kies daarna opnieuw de taal |
| **Verwijder eerst een taal.** | Een Wi-Fi-board met 4 MB geheugen houdt er drie. Verwijder er een onder **Instellingen** |
| **Te veel pogingen. Probeer het later opnieuw.** | Wacht maximaal een uur |
| **De laadpaal is bezig. Probeer opnieuw.** of **Downloaden mislukt.** | Wacht een paar minuten, en loopt er een update, wacht dan tot die klaar is. Probeer dan opnieuw |
| Sommige teksten staan na een update in het Engels | Open de pagina wanneer er geen laadbeurt loopt, met internet op de laadpaal |

## De laadpaal is heet

Boven ongeveer 65 °C binnenin verlaagt de laadpaal de stroom vanzelf, indien nodig tot 6 A. Het laden gaat door, maar langzamer. De normale stroom komt terug zodra hij is afgekoeld tot ongeveer 60 °C. Wordt het nog heter, dan stopt het laden met een storing.

- Bij fel zonlicht of in een gesloten kast: zorg voor schaduw en ventilatie.
- Een lagere [laadlimiet](user-guide.md#een-laadlimiet-instellen) vermindert de warmte ook.
- Gebeurt het bij koel weer, of ruik je brand, of zie je een verkleuring op de kabel of de stekker, zet dan de automaat uit en bel een elektricien. Een losse draad warmt op.

## Staat van de laadpaal

**Instellingen** > **Status laadpaal** toont **Staat van de laadpaal**: hoeveel storingen de laadpaal heeft geteld sinds hij is gemaakt, en welke veiligheidscontroles aan staan.

| Teller | Wat hij telt |
|---|---|
| **Gedetecteerde stroomlekken** | Er ontsnapte stroom ergens anders dan via de auto, en de laadpaal schakelde de stroom uit |
| **Aardingsstoringen** | De laadpaal vond de aardverbinding van het huis niet |
| **Storingen vastgelopen relais** | De schakelaar in de laadpaal ging niet open toen hij moest |

Deze tellers dalen nooit vanzelf en stoppen bij ongeveer 250. Een oud getal is op zich geen probleem: bij sommige laadpalen telt een gewone stroomuitval een ontbrekende aarding erbij. Let erop of een getal **omhoog gaat**. Gebeurt dat, bel dan een elektricien. Bij een vastgelopen relais zet je eerst de automaat uit.

**Een veiligheidscontrole staat uit.** Een van de beveiligingen van de laadpaal is in de instellingen uitgezet. Vraag je installateur waarom, en laat die weer aanzetten ([wat elke controle doet](charger-settings.md#beveiliging)). De GFCI-zelftest kan zonder waarschuwing uit staan: hij is niet nodig als het circuit al een eigen GFCI heeft.

**Niet gemeld** betekent dat de laadpaal deze controle niet heeft, of dat Nova het niet kan zien.

## Limieten van de laadbeurt en stroomuitval

**Om door te laden** wacht je 30 seconden en tik je op **Hervatten zonder limiet** of druk je kort op de knop van de laadpaal. Je kunt ook een nieuwe limiet instellen. Het laden hervat dan, tenzij je het hebt gepauzeerd.

Losmaken, of kiezen voor **Laadlimiet** > **Deze laadbeurt** > **Limiet verwijderen**, wist de limiet. Een bereikte limiet verwijderen kan het laden opnieuw starten. **Hervatten**, **Boost** of het verlaten van **Uit** wist ook een bereikte limiet.

Een pauze, een andere modus of een storing laat een actieve limiet staan tot hij is bereikt.

**Na een stroomuitval of een herstart**

- De limiet is er nog. Een bereikte limiet wordt meteen bewaard, en het laden blijft gestopt.
- Een nog niet bereikte limiet telt mogelijk opnieuw tot 5 minuten laden: de auto krijgt dan iets meer.
- Een limiet die in de laatste 30 seconden voor de uitval is ingesteld of verwijderd, kan verloren gaan of terugkomen.
- Heb je tijdens de uitval van auto gewisseld, dan kan de laadpaal dat niet altijd zien.

**Als de volgende auto niet laadt.** Normaal is losmaken genoeg. Na een stroomuitval of herstart heeft de laadpaal misschien niet gezien dat de auto is weggereden, bijvoorbeeld als er een vertragingstimer op de laadpaal zelf is ingesteld. Druk op **Hervatten zonder limiet** of **Hervatten**.

## Planning na een stroomuitval

Het laden kan het doel met maximaal vijf minuten laden overschrijden. Heb je tijdens de uitval van auto gewisseld en bleef het laden stilstaan, dan telt Nova misschien nog steeds energie van de vorige auto mee. Controleer het doel voordat je het verhoogt of een **Boost** start.
