[English](../en/solar-charging.md) · [Alle handleidingen](README.md)

# Laden met zonne-energie

Sluit de auto aan en kies **Zon** op het scherm **Laden**. Nova past het laden aan, zodat alleen het vermogen wordt gebruikt dat overblijft nadat het huishouden is voorzien. Zie je **Zon** niet? Bekijk de [installatie](#snelle-installatie).

## Waarom wacht mijn auto?

Het laden begint na ongeveer één tot twee minuten van een gestaag overschot. Bij de gebruikelijke instellingen is voor het minimum van 6 A ongeveer **1.400 W op één fase** nodig, of **4.100 W op drie fasen**. Als je de thuisbatterij voorrang geeft, gaat die drempel omhoog.

Zelfs nadat je op **Hervatten** hebt getikt, wacht de auto op genoeg zon.

## Gebruik ik stroom van het net?

Dat kan. Wanneer een wolk voorbijtrekt, blijft Nova standaard vijf minuten op 6 A laden. Het net kan het verschil leveren. Blijft de wolk hangen, dan pauzeert het laden en hervat het vanzelf zodra er genoeg overtollig vermogen is.

Je instellingen kunnen ook [extra netvermogen toestaan](#geaccepteerd-netvermogen), zelfs ’s nachts.

## Vroeg weg?

- Om nu te laden, tik je op [**Boost**](scheduled-charging.md#ik-heb-de-auto-nu-nodig).
- Om ’s nachts bij te vullen, [plan je laden op het daltarief](scheduled-charging.md#zon-overdag-bijvullen-s-nachts).
- Wil je dat er na een stroomuitval niet wordt geladen, kies dan **Uit**.

## Berichten op het scherm Laden

![Het scherm Laden in de modus Zon: 2,5 kW, volgt de zon tot 11 A](../images/en/solar.png)

| Wat je ziet | Wat het betekent |
|---|---|
| `Volgt de zon: tot …` | De auto laadt met het overschot |
| `Niet genoeg zon: nog … op 6 A, daarna pauze.` | Een wolk |
| `Er wordt niet geladen. Start vanzelf bij genoeg zon. Boost laadt meteen.` | Wachten. Om nu te laden, tik je op **Boost**, of kies je **Normaal** |
| `Op 6 A, pauze over …` of `Laden gepauzeerd:` gevolgd door een reden | Er komt geen bruikbare waarde binnen. Controleer je meter of domotica, en **Instellingen** > **Metingen** |
| `Zonneladen staat uit: kies Normaal of Uit.` | De instelling **Zon** staat uit |

---

## Zonneladen instellen voor installateurs

### Snelle installatie

De instellingenpagina’s vragen om het installateurswachtwoord, tenzij je ze [open hebt gelaten](installation.md#kies-welke-paginas-om-het-wachtwoord-vragen).

1. [Sluit je elektriciteitsmeter aan op Nova](home-meter.md), via MQTT of [via HTTP](home-meter.md#de-waarden-via-http-versturen). Om het overschot bij te houden, moet de meting zowel afname als teruglevering tonen.
2. **Controleer de limieten van de laadpaal.** Controleer onder **Instellingen** > **Elektrische installatie** de **Maximale stroom van het circuit** en het **Aantal fasen**, en tik daarna op **Opslaan**.
3. Open **Instellingen** > **Zon** en zet **Zonneladen inschakelen** aan.
4. Kies **Wat Nova volgt**: zie [Welke keuze voor je huis](#welke-keuze-voor-je-huis).
5. Heb je een thuisbatterij, stel dan **Thuisbatterij** in: zie [Thuisbatterij](#thuisbatterij). Laat de andere instellingen zoals ze zijn en tik op **Opslaan**.
6. **Controleer de richting.** De pagina toont een regel zoals `Nu: 1.200 W gaat naar het net`. Vergelijk die met je meter.
7. **Controleer of de meter de auto ziet.** Sluit de auto aan en laad in de modus **Normaal**. Wacht bij gestage zon op een nieuwe waarde op de pagina **Zon**: er moet minder naar het net gaan, of er moet meer uit het net komen.
   - Beweegt de waarde de andere kant op, dan klopt het teken niet. Verander het op de plek waar de waarde wordt verstuurd. Bij de [Linky-automatisering voor zonnepanelen](home-meter.md#linky-met-zonnepanelen) wissel je `apparent_power` en `injected_v_a` om in de `payload`.
   - Blijft de waarde gelijk, controleer dan of de thuisbatterij de auto voedt. Anders mist de meter misschien het verbruik van de auto. Los dit op voordat je **Zon** gebruikt.
8. Kies op het scherm **Laden** de modus **Zon**.

Met **Zonne-energie voor de auto** is er geen netcijfer. Controleer dan of de waarde op de pagina **Zon** overeenkomt met de bron. Berekent je domotica die waarde, dan mag ze niet dalen alleen omdat de auto laadt.

### Welke keuze voor je huis

Sommige huizen leveren weinig of niets aan het net: het zonnesysteem knijpt de panelen dan af. Vraag je zonne-installateur als je het niet zeker weet.

| Je huis | **Wat Nova volgt** |
|---|---|
| Je meter toont het overschot dat naar het net gaat | **Vermogen dat naar het net gaat** (de gebruikelijke keuze) |
| Je levert aan het net, maar de meter die je naar Nova stuurt toont dat niet | **Zonne-energie voor de auto**, met het vermogen van je panelen. Nova trekt niet af wat het huis gebruikt |
| Je teruglevering is beperkt tot minder dan 1.380 W (4.140 W op drie fasen) | **Vermogen dat naar het net gaat**, met genoeg [geaccepteerd netvermogen](#geaccepteerd-netvermogen) om het verschil op te vullen. Voorbeeld op één fase: teruglevering beperkt tot 1.000 W, 400 W accepteren. Niet met **Eerst de batterij** |
| Er wordt nooit iets aan het net geleverd (nulteruglevering), geen batterij | **Zonne-energie voor de auto**, [berekend door je domotica](home-meter.md#nulteruglevering) |
| Nulteruglevering met een thuisbatterij | Hetzelfde. Trek af wat de batterij eerst moet krijgen |

Bij **Eerst de batterij** is een teruglevering die beperkt is tot minder dan 1.580 W (4.340 W op drie fasen) te laag.

Is de teruglevering beperkt of nul, stuur Nova dan niet het vermogen dat je panelen opwekken: de panelen worden afgeknepen, dus dit cijfer laat niet zien wat ze zouden kunnen leveren.

### Thuisbatterij

Deze instelling bestaat alleen bij **Vermogen dat naar het net gaat**.

- **Geen**: je hebt geen batterij.
- **Eerst de batterij**: de batterij laadt vóór de auto. Nova laat daarvoor ongeveer 200 W naar het net gaan. De auto start wanneer ongeveer 1.580 W naar het net gaat (4.340 W op drie fasen). De waarde **Batterijvermogen** is optioneel; met die waarde reageert Nova sneller wanneer de batterij het huis voedt.
- **Eerst de auto**: het vermogen dat de batterij laadt, telt mee voor de auto. Nova heeft de waarde **Batterijvermogen** nodig. De batterij mag ook het [geaccepteerde netvermogen](#geaccepteerd-netvermogen) leveren.

Om de batterijwaarde te versturen, zie [Batterijvermogen](home-meter.md#batterijvermogen).

**Een boiler die je overschot gebruikt** (een zonnediverter): met **Eerst de batterij** houdt die voorrang op de auto totdat het water warm is.

**Is de thuisbatterij op zonnige dagen nog steeds leeg?** Kies **Uit**, zodat de batterij de tijd krijgt om op te laden.

**Meter in VA**, zoals een Linky: met **Eerst de batterij** heeft Nova een netwaarde in W nodig, anders kan de auto de lading van de batterij opmaken. Als **Netvermogen** stuur je de netmeting van het batterijsysteem, als het er een heeft (in W). Zo niet, zie [de correctie voor een Linky](home-meter.md#linky-met-zonnepanelen). Zonder batterij, of bij **Eerst de auto**, werkt VA zoals het is.

### Geaccepteerd netvermogen

**Geaccepteerd netvermogen (W of VA)** is het vermogen dat je van het net wilt kopen, zodat de auto 6 A kan halen. Het staat op 0, tenzij je het wijzigt.

Boven 6 A verhoogt alleen extra zonne-energie de laadstroom. Zo werkt het als je 700 W toestaat, op één fase.

| Overschot | De auto krijgt |
|---|---|
| 500 W | niets: 500 + 700 W is minder dan 6 A nodig heeft |
| 900 W | 6 A, met bijvullen uit het net |
| 2.300 W | 10 A, alleen van de zon |

**Vanaf 1.380 W geaccepteerd** (4.140 W op drie fasen) laadt de auto op 6 A zonder zon, **ook ’s nachts**.

Om met zon én net op 16 A te laden, gebruik je de modus **Normaal** met een [laadlimiet](user-guide.md#een-laadlimiet-instellen) van 16 A. De beschikbare zonne-energie wordt nog steeds gebruikt, en het net levert de rest. Een thuisbatterij kan de auto ook voeden en zo leegraken.

Deze instelling wordt niet gebruikt bij **Eerst de batterij**.

### Wolken, stops en dagen zonder zon

Als de meterwaarden stoppen, houdt Nova 6 A vast voor de tijd hieronder, en pauzeert daarna. De belastingbeperking kan het laden meteen pauzeren.

**Blijven laden als de zon zakt (seconden)** bepaalt hoe lang het laden op 6 A doorgaat: standaard 300 (5 minuten), bij 0 helemaal niet. Bij 300 schakelt de laadpaal hooguit 10 keer per uur in. **Bij 0 kan hij tot 40 keer per uur aan- en uitgaan.** Bij **Eerst de auto** houd je 300 aan: onder de 240 kan een klein overschot het laden steeds opnieuw stoppen en starten. Sommige auto’s geven het laden op na meerdere pauzes: verhoog de waarde dan.

### Pauzeren, hervatten en stoppen

Overschakelen naar **Zon** tijdens het laden kan de stroom meteen verlagen. Een timer op de laadpaal zelf kan het laden ook stoppen, zonder dat Nova dat merkt. [Pauzeren en hervatten](user-guide.md#pauzeren-en-hervatten)

Nadat je zonneladen hebt uitgezet, controleer je op het scherm **Laden** of de auto nog laadt, of tik je op **Hervatten**: een laadbeurt die net begon, kan gepauzeerd blijven.

### Goed om te weten

- **Drie fasen**: er is ongeveer 4.100 W overschot nodig om te starten, ook voor een auto die op één fase laadt.
- **Sommige auto’s hebben meer dan 6 A nodig** om te laden. De Renault Zoe bijvoorbeeld heeft 8 tot 10 A nodig.
- **Belastingbeperking** kan ook aanstaan: dan geldt de lagere van de twee limieten.
- **Twee laadpalen op één meter**: gebruik de modus **Zon** op maar één laadpaal tegelijk, of laat je domotica het overschot verdelen, met **Zonne-energie voor de auto**.
- **Meterwaarde te oud na (seconden)** wordt gedeeld met de belastingbeperking. Een langere waarde zorgt dat de belastingbeperking later reageert wanneer de meter stopt.
- **Je meter** moet zijn huidige waarden met een vast interval sturen. Een gemiddelde over één minuut is prima. Een gemiddelde over twee minuten of langer niet.
- **W of VA**: Nova telt 1 VA als 1 W. Heb je een meter in W, dan heeft die de voorkeur.
