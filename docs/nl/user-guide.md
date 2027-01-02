[English](../en/user-guide.md) · [Alle handleidingen](README.md)

# Je auto laden

## Je laadpaal opnieuw vinden

1. Verbind je telefoon of computer met je thuis-Wi-Fi.
2. Open in je browser het adres dat wordt getoond bij de [eerste installatie](installation.md), bijvoorbeeld `http://nova-a1b2c3.local`.
3. Zet de pagina in je bladwijzers, of [installeer Nova op je telefoon](https-access.md).

Werkt de naam `.local` niet, zoek dan het IP-adres van de laadpaal in de apparatenlijst van je router. Open dat adres, bijvoorbeeld `http://192.168.1.50`.

## Je auto laden

Sluit je auto aan en kies **Normaal** op het scherm **Laden**. Het laden begint vanzelf zodra de omstandigheden het toelaten, tenzij je hebt gekozen om [elke laadbeurt zelf te starten](#elke-laadbeurt-zelf-starten). Heb je het laden eerder gepauzeerd, tik dan op **Hervatten**.

Controleer of er **Nu aan het laden** staat. Vraagt het scherm om een badge, lees dan [Laden met een badge](badges.md). Wacht de auto of laadt hij traag, open dan **Details** of kijk in de [probleemoplossingsgids](troubleshooting.md).

## Laadmodi

| Ik wil… | Modus |
|---|---|
| Zo snel mogelijk laden | **Normaal** |
| Overtollige zonne-energie gebruiken | [**Zon**](solar-charging.md) |
| Op bepaalde tijden laden | [**Gepland**](scheduled-charging.md) |
| Het laden uitgeschakeld houden, ook na een stroomuitval | **Uit** |

**Zon** en **Gepland** verschijnen zodra je ze hebt ingeschakeld. Vertrek je eerder? Gebruik dan [**Boost**](scheduled-charging.md#ik-heb-de-auto-nu-nodig) in een van die twee modi. Om **Uit** te verlaten, kies je **Normaal**.

## Pauzeren en hervatten

Tik op **Pauzeren** en daarna op **Hervatten** wanneer je er klaar voor bent. Een korte druk op de knop van de laadpaal doet hetzelfde, tenzij de modus **Uit** is. Overschakelen naar **Zon** of **Gepland** beëindigt de pauze ook.

De laadpaal wacht minstens 30 seconden na een pauze. Tik tijdens het aftellen van **Hervat over** op **Blijf gepauzeerd** om het herstarten te annuleren.

**Een herstart of stroomuitval annuleert een pauze.** De auto kan vanzelf weer gaan laden, of wachten op **Hervatten**. Kies **Uit** om hem gestopt te houden.

## Elke laadbeurt zelf starten

Wil je dat de auto wacht tot jij het zegt? Open **Instellingen** > **Auto** (installateurswachtwoord), vink **Handmatig starten** aan en tik daarna op **Opslaan** net eronder. Bij het begin staat het uit.

Voorbeeld: je sluit de auto aan om 18:00. Het scherm zegt **Druk op Start om te laden.** Je tikt op **Start** en de auto laadt tot je hem losmaakt. De volgende keer wacht hij weer.

- Je kunt ook **Charge enabled** aanzetten in [Home Assistant](home-assistant.md#commandos-accepteren), of kort op de knop van de laadpaal drukken, op laadpalen waar die het laden pauzeert. Stopt het laden meteen weer, gebruik dan de pagina zelf.
- Dit geldt alleen in de modus **Normaal**. **Zon**, **Gepland** en **Boost** wachten niet op **Start**. Een auto die alleen op zon of een tijdvak wacht, wacht op **Start** als je daarna **Normaal** kiest.
- Eén **Start** is genoeg tot je de auto losmaakt. **Na een stroomuitval gaat een laadbeurt die al was begonnen vanzelf door.** Een auto die nog niet is gestart, blijft wachten.
- Houdt [belastingbeperking](load-shedding.md) het laden tegen, dan kun je toch op **Start** drukken: het laden begint zodra er ruimte is.
- Ziet de laadpaal de auto niet, bijvoorbeeld kort na een stroomuitval, dan geldt **Start** één minuut. Vraagt het scherm weer, druk dan nog eens op **Start**.
- Het aanzetten van deze optie stopt een lopende laadbeurt niet.
- Waar [een badge nodig is](badges.md), is de badge de start.
- **Het houdt anderen niet tegen om te laden**: iedereen op je Wi-Fi kan op **Start** drukken.

## Een laadlimiet instellen

Wil je het laden vertragen, open dan **Laadlimiet** (op een computer rechts).

1. Kies **Vast** of **Tijdelijk**.
2. Stel de stroom in tussen 6 A en het installatiemaximum.
3. Kies bij een tijdelijke limiet een duur van 5 minuten tot 24 uur.
4. Tik op **Limiet toepassen**.

Een tijdelijke limiet heeft de [klok van de laadpaal](scheduled-charging.md#tijd-en-tijdzone) nodig. Als de tijd om is, of je tikt op **Limiet verwijderen**, geldt de vaste limiet weer.

## Deze laadbeurt stoppen na een tijd of energie

Wil je eenmalig 10 kWh of twee uur laden, volg dan deze stappen.

1. Open **Laadlimiet** > **Deze laadbeurt**.
2. Kies **Energie** (1 tot 200 kWh) of **Duur** (5 minuten tot 24 uur).
3. Stel de hoeveelheid in en tik op **Limiet toepassen**.

De telling begint nu, of de volgende keer dat je aansluit als de auto niet is aangesloten. Pauzes tellen niet mee. De auto kan eerder stoppen.

Wacht na het bereiken van de limiet 30 seconden voordat je op **Hervatten zonder limiet** tikt. Losmaken haalt de limiet normaal gesproken weg. [Wat gebeurt er na een stroomuitval?](troubleshooting.md#limieten-van-de-laadbeurt-en-stroomuitval)

Ontvangt Nova de waarden van je auto, dan kun je ook **Batterij** of **Actieradius** kiezen, bijvoorbeeld om te stoppen bij 80 %: zie [De batterij van mijn auto](vehicle.md).

Iedereen op je Wi-Fi kan het laden starten (tenzij daarvoor [een badge nodig is](badges.md)) of stoppen, en deze limiet wijzigen. Vertrouw er nooit op voor de elektrische veiligheid.

## Het scherm Laden

![Het scherm Laden: het vermogen in een groen blok gevuld met de batterij van de auto, toegestaan maximum, batterij, energie, tijd, modus en de knop Pauzeren](../images/en/charging.png)

Bovenaan het scherm staat wat er gebeurt, bijvoorbeeld **Geen auto aangesloten**, **Auto aangesloten**, **Nu aan het laden** of **Laden gepauzeerd**. In de andere gevallen vertelt een label, **Aangesloten** of **Losgekoppeld**, iets over de auto.

Tijdens een laadbeurt vult dit blok zich als een vulmeter: met de batterij van je auto, of anders met wat een laadlimiet al heeft gebruikt. De stippellijn geeft het batterijniveau aan waar het laden stopt. Zonder een van beide is het blok één effen kleur.

| Op het scherm | Wat het betekent |
|---|---|
| **kW** en **A** | hoe snel de auto laadt, en de stroom die hij opneemt |
| **Toegestaan maximum** | de meeste stroom die de auto op dit moment mag nemen |
| **Gekozen limiet** | de limiet die je hebt gekozen |
| **Batterij** of **Actieradius** | de waarde van je auto, als [Nova die ontvangt](vehicle.md) |
| **Energie van deze laadbeurt** | energie geleverd sinds de auto is aangesloten |
| **Laadtijd** | tijd besteed aan laden sinds de auto is aangesloten |

**Details** toont elke limiet en wat het laden tegenhoudt. Een grijze waarde is oud. De controller geeft de stroomwaarde van een losse kabel alleen als die lager is dan zijn eigen maximum; anders toont Nova bijvoorbeeld **32 A of meer**.

## Het lampje op de laadpaal

Sommige laadpalen hebben een gekleurd lampje op hun Wi-Fi-board; andere hebben er geen. De kleur laat zien wat de laadpaal doet.

| Kleur | Betekenis |
|---|---|
| **Groen** | geen auto aangesloten |
| **Geel** | auto aangesloten, niet aan het laden |
| **Turquoise** (blauwgroen) | aan het laden |
| **Violet** | gepauzeerd, **Uit**, of wacht op jouw akkoord: badge, **Start**, planning. Met of zonder auto |
| **Rood** | storing: zie [probleemoplossing](troubleshooting.md#als-er-iets-niet-klopt) |
| **Wit** | status nog niet bekend, bijvoorbeeld net na het opstarten, of het contact binnen in de laadpaal is verbroken |

- **Brandt constant**: de laadpaal zit op je thuis-Wi-Fi.
- **Langzaam knipperend**: het eigen Wi-Fi van de laadpaal staat aan, bijvoorbeeld tijdens de installatie.
- **Snel knipperend**: de laadpaal maakt verbinding met je thuis-Wi-Fi.
- **Eén, twee of drie flitsen** elke 2 seconden: iemand gebruikt [de knop van het Wi-Fi-board](installation.md#de-knop-van-het-wi-fi-board).
- Een storing is altijd constant rood.

Bij het inschakelen toont het lampje om de beurt rood, groen en blauw: dit is een test.

Als er niets verandert, gaat het lampje rusten: na 1 minuut wordt het minder fel, tenzij je anders hebt gekozen. Bij een verandering, een waarschuwing of een storing, of wanneer een auto wordt aangesloten of losgemaakt, wordt het weer feller; tijdens een storing blijft rood branden. Een korte druk op de knop van de laadpaal kan het ook wekken, maar **die pauzeert of hervat ook het laden** (behalve in **Uit**).

Om de helderheid en de wachttijd voordat het lampje rust te wijzigen, open je **Instellingen** > **Lampje en scherm**. Dit vraagt om het [installateurswachtwoord](installation.md#het-installateurswachtwoord), tenzij de pagina zonder wachtwoord openstaat.

**Het lampje is geen veiligheidssignaal.** Zijn kleur zegt nooit dat een kabel of stekker veilig is om aan te raken.

## Het scherm van de laadpaal

Heeft je laadpaal een scherm met twee regels, dan kan Nova erop schrijven, in het Engels, Frans, Spaans, Duits, Tsjechisch, Nederlands, Italiaans, Portugees of Hongaars, zonder accenten. Er wordt niets gedownload. Het scherm kan geen Chinees, Japans of Koreaans tonen. Hiervoor is een controller van versie 8.2.3 of nieuwer nodig: zie **Firmware controller** onder **Instellingen** > **Status laadpaal**.

Open **Instellingen** > **Lampje en scherm**, kies een taal onder **Schermtekst**, bijvoorbeeld **English**, en tik daarna op **Opslaan** net eronder. De taal van je pagina staat bovenaan de lijst, als het scherm die kan tonen. Deze keuze geldt alleen voor het scherm. Met **De laadpaal zelf** krijgt de laadpaal het scherm terug.

De eerste regel zegt wat de laadpaal doet, en de stroom. De tweede toont om de beurt de energie van deze laadbeurt, het volgende geplande begin of einde, en het adres van de Nova-pagina. Bijvoorbeeld tijdens een laadbeurt:

    Charging  15.8 A
    Session 12.4 kWh

- Het scherm neemt de kleur van het lampje over, zonder te knipperen. Het wordt donker na de wachttijd voordat het rust, maar blijft aan tijdens een laadbeurt. Om het altijd aan te houden, haal je het vinkje weg bij **Scherm uitschakelen in rust**.
- **Een storing toont de laadpaal altijd zelf**, wat je ook kiest.
- Als Nova stopt of het contact met de laadpaal verliest, kunnen de laatste tekst en kleur op het scherm blijven staan. Vertrouw er dan niet op; de laadpaal uit- en weer aanzetten bij de automaat wist ze.

Met de eigen tekst van de laadpaal verschijnt een pauze met een auto aangesloten in wit op het scherm, terwijl het lampje violet is.

## Energie

Het scherm Laden toont de energie en laadtijd sinds de auto is aangesloten. De cijfers blijven staan na het losmaken, tot de volgende auto wordt aangesloten.

Het totaal sinds de meter is gestart, staat in **Instellingen** > **Status laadpaal**, onder **Totale energie**.

Energie is een schatting. Je auto kan door laadverliezen iets minder tonen.

Om het thema te wijzigen, open je [Instellingen](installation.md#instellingen).

## Geschiedenis

Het tabblad **Geschiedenis** toont je laatste 50 laadbeurten, de nieuwste eerst: het moment waarop je de auto aansloot, de geleverde energie en de laadtijd, zonder de pauzes. Een laadbeurt verschijnt zodra je de auto losmaakt. Bijvoorbeeld:

    04-05-2027, 01:30    12,4 kWh    2:05:10

Op 4 mei 2027 om 1:30 ’s nachts heb je aangesloten; de auto nam 12,4 kWh op in 2 uur en 5 minuten laden.

![Het tabblad Geschiedenis: één regel per laadbeurt, met de datum, de energie en de tijd](../images/en/history.png)

- **Laadbeurten onder 0,1 kWh worden niet bewaard**, zodat een kapotte stekker die steeds in- en uitschakelt de lijst niet vult.
- **Onbekende datum**: Nova heeft de tijd nooit gekregen voordat de laadbeurt eindigde, bijvoorbeeld omdat je router na een stroomuitval uit bleef. De laadbeurt die bezig was tijdens de update waarmee de geschiedenis erbij kwam, heeft ook geen datum.
- **Na een stroomuitval** gaan hooguit de laatste 5 minuten van de telling verloren. Een laadbeurt die vlak voor de uitval eindigde, kan ontbreken in de lijst, of iets minder energie tonen.
- **Iedereen op je thuisnetwerk kan de lijst lezen**, zonder wachtwoord.
- **Alleen een fabrieksreset wist hem.** Het resetten van de energieteller doet dat niet.

## Kies je taal

De pagina is in het Engels. Je kunt Frans, Spaans, Duits, Tsjechisch, Nederlands, Italiaans, Portugees, Hongaars, Chinees (vereenvoudigd), Japans of Koreaans toevoegen.

**Vanaf de bovenkant van de pagina.** Is je telefoon ingesteld op een van deze talen en heeft de laadpaal die nog niet, dan verschijnen bovenaan twee knoppen, bijvoorbeeld **Nederlands** en **English**. Druk op **Nederlands**: de laadpaal downloadt het Nederlands, daarna verandert de pagina. Druk op **English** om in het Engels te blijven: de knoppen komen in deze browser niet meer terug.

**Via Instellingen.** Open **Instellingen** en kies onder **Taal**. Om een taal te verwijderen, druk je net eronder op **Verwijderen** bij de naam van die taal, bijvoorbeeld **Deutsch verwijderen**.

- Één download is genoeg voor het hele huis. Elke telefoon of computer houdt zijn eigen keuze.
- Heeft het Wi-Fi-board 4 MB geheugen, dan bewaart de laadpaal **drie** extra talen. Voor een vierde verwijder je er eerst één. Met 16 MB bewaart hij **ze allemaal**.
- Geen wachtwoord nodig: iedereen op je Wi-Fi kan een taal toevoegen of verwijderen.
- De laadpaal heeft internet nodig, en de tijd, die hij via internet krijgt. Zonder internet blijft hij voorlopig in het Engels.
- **Als MQTT aan staat**, voeg je een taal toe tussen twee laadbeurten, niet tijdens een laadbeurt. MQTT stopt hoogstens 30 seconden en komt vanzelf terug.
- Je talen blijven bewaard na een update. De eerste pagina die in een taal wordt geopend, werkt die bij, als er geen laadbeurt loopt. Tot dan staan nieuwe teksten in het Engels.

**Stond je pagina in het Frans en is die nu in het Engels?** Een eerdere ontwikkelversie had Frans ingebouwd. Druk één keer bovenaan op **Frans**.

De hulpvensters met "?" en deze handleidingen bestaan in al deze talen. De afbeeldingen tonen de pagina in het Engels. Een probleem? Zie [Een taal komt niet aan](troubleshooting.md#een-taal-komt-niet-aan).

## Nova bijwerken

Je laadpaal kan zelf een gepubliceerde versie van Nova ophalen: dat is **Online bijwerken**. De laadpaal en je telefoon of computer hebben allebei internet nodig. (**Handmatig bijwerken**, net eronder op de pagina, is voor [zelf een bestand sturen](installation.md#de-firmware-bijwerken).)

1. Open **Instellingen** > **Firmware** en ontgrendel de pagina als daarom wordt gevraagd.
2. Laat onder **Online bijwerken**, bij **Versies**, het getoonde kanaal staan, of [kies een ander](#welk-kanaal).
3. Tik op **Updates zoeken**. De pagina toont **Versie** met een link **Wat is nieuw**, of zegt **Geen andere versie in dit kanaal.**
4. Tik op **Installeren** (de knop toont de versie). Een venster vraagt om bevestiging, met het installateurswachtwoord opnieuw, tenzij de pagina zonder wachtwoord openstaat.

Het downloaden duurt een paar minuten. **Het laden wacht tijdens de update**, plan die dus wanneer de auto kan wachten. Laadt de auto, tik dan eerst op **Pauzeren**.

Je kunt de pagina sluiten: de laadpaal gaat vanzelf verder. Open hem opnieuw om de voortgang te zien. Aan het eind herstart de laadpaal en toont hij de nieuwe versie onder **Draaiende versie**. Je instellingen blijven bewaard, en als de nieuwe versie niet goed start, komt de vorige terug.

### Welk kanaal?

| Kanaal | Wat je krijgt | Voor wie |
|---|---|---|
| **Stabiele versie** | De afgeronde versies, bijvoorbeeld `v1.2.0` | Iedereen. **Twijfel je, kies dan deze** |
| **Bètaversie** | De volgende versie voordat ze klaar is, bijvoorbeeld `v1.3.0-beta.2` | Je wilt hem vroeg proberen en problemen melden |
| **Ontwikkelversie** | De nieuwste wijzigingen, genoemd naar 7 tekens, bijvoorbeeld `1a2b3c4`. Hij kan elke dag veranderen | Je helpt bijvoorbeeld mee een oplossing te testen |

Bètaversie en Ontwikkelversie zijn **testversies**, die weinig of nooit op een echte laadpaal zijn getest: de pagina zegt dat. Een ontwikkelversie is misschien niet eens door alle automatische tests gekomen. Een kanaal kan nog niets hebben: de pagina zegt dan **Geen andere versie in dit kanaal.**

De pagina onthoudt je keuze niet: hij start op het kanaal van de versie die draait. Na het installeren van een stabiele versie staat hij weer op **Stabiele versie**, dus kies opnieuw **Bètaversie** voor de volgende bèta.

### Voordat je een oudere versie installeert

De pagina zegt **Deze versie is misschien ouder** als ze niet kan zien dat de versie nieuwer is. Bij een ontwikkelversie is dat altijd het geval.

1. **Download eerst de instellingen**: **Instellingen** > **Firmware**, **Instellingenbestand**, [Instellingen downloaden](installation.md#instellingen-opslaan-en-terugzetten). Een oudere versie kan dit bestand weigeren: je bent er pas zeker van dat je het kunt gebruiken als je weer op de nieuwere versie zit.
2. Controleer na de installatie **je limieten en beveiligingen**. Een oudere versie negeert zonder het te zeggen de instellingen die ze niet kent.
3. **Blijft Nova op Uit staan of weigert hij je wachtwoord**, zet de laadpaal dan uit en weer aan bij de automaat: de nieuwere versie komt dan terug. Hij komt terug met zijn eigen modus, bijvoorbeeld **Normaal**, en kan gaan laden. Wil je dat het laden gestopt blijft, druk dan opnieuw op **Uit** voordat je de laadpaal uitzet, of maak de auto los. Komt de nieuwere versie niet terug, installeer hem dan opnieuw vanaf deze pagina. Gebruik daarvoor nooit de [resetknop van het Wi-Fi-board](installation.md#de-knop-van-het-wi-fi-board): die wist je instellingen.

**Geen internet, of een trage verbinding?** Gebruik **Handmatig bijwerken**: je kunt dan nog steeds [het updatebestand sturen](installation.md#de-firmware-bijwerken) vanaf je telefoon of computer. Gepubliceerde versies staan op de [Releases-pagina](https://github.com/KipK/openevse-nova/releases) van het project. Download het bestand bijvoorbeeld thuis, en stuur het daarna via het eigen Wi-Fi van de laadpaal.

## Als er iets niet klopt

[Zoek je melding op en lees wat je daarna moet doen](troubleshooting.md).
