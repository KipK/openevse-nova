[English](../en/installation.md) · [Alle handleidingen](README.md)

# Je laadpaal instellen en onderhouden

[Vóór de installatie](#vóór-je-nova-installeert) · [Eerste installatie](#eerste-installatie) · [Updates](#de-firmware-bijwerken) · [Wachtwoord kwijt](#je-installateurswachtwoord-kwijt) · [Knop van het Wi-Fi-board](#de-knop-van-het-wi-fi-board)

> Een gekwalificeerde elektricien doet de elektrische installatie. De **maximale stroom** die in Nova is ingesteld, moet overeenkomen met het circuit: te hoog kan de bedrading oververhitten.

## Vóór je Nova installeert

Heeft je laadpaal nog de originele firmware? Volg dan [Overstappen naar Nova](switch-to-nova.md).

Een nieuw board, of een laadpaal die niet meer antwoordt? Volg [Nova installeren via USB](install-usb.md): een pagina van de Nova-site installeert het vanuit je browser, zonder bestand te downloaden.

Je laadpaal bevat twee programma’s: Nova, en dat van de **controller**, de printplaat die de elektrische veiligheid regelt. Nova heeft een controller van **versie 8.2.3 of nieuwer** nodig. Is die van jou ouder, laat hem dan eerst bijwerken: Nova kan dat niet. Zodra Nova draait, staat de versie onder **Firmware controller** in **Instellingen** > **Status laadpaal**, met een waarschuwing als hij te oud is.

Met een oudere versie kan het laden geblokkeerd blijven. Of het kan na een stroomuitval starten voordat Nova je instellingen toepast: badge, planning, stroomlimiet.

Start een oudere laadpaal uit zichzelf een laadbeurt door een timer die op zijn eigen scherm is ingesteld, zet die timer dan uit. Gebruik in plaats daarvan de [planning](scheduled-charging.md) van Nova.

## Eerste installatie

Je hebt de laadpaal onder spanning nodig, een telefoon of computer, en de naam en het wachtwoord van je thuis-Wi-Fi.

Op een nieuwe laadpaal is de installatie in het Engels. De stappen hieronder geven de woorden die op het scherm staan, met hun betekenis tussen haakjes. Zodra de laadpaal op je thuis-Wi-Fi zit, biedt de eerste pagina die je op zijn adres opent [je taal](user-guide.md#kies-je-taal) aan.

1. Kies in de Wi-Fi-lijst van je telefoon het netwerk met de naam `nova-` gevolgd door zes tekens, bijvoorbeeld `nova-a1b2c3`. Het wachtwoord is `openevse`. Dit is het eigen Wi-Fi van de laadpaal, het **access point** (toegangspunt).
2. Vaak opent zich vanzelf een pagina. Tik op **Open in browser** (openen in browser) of **Continue here** (hier doorgaan). Opent er niets, typ dan `http://192.168.4.1` in je browser.
3. Tik op **Start setup** (installatie starten).
4. **Create the installer password** (installateurswachtwoord aanmaken): kies er een van 6 tot 32 tekens, zonder accenten. Noteer het: [een kwijt wachtwoord is moeilijk te herstellen](#je-installateurswachtwoord-kwijt).
5. **Access-point password** (wachtwoord toegangspunt): om `openevse` te vervangen, typ je een eigen wachtwoord van minstens 8 tekens en tik je op **Confirm password change** (wachtwoordwijziging bevestigen). Of tik op **Skip this step** (deze stap overslaan).
6. **Installer maximum** (installatiemaximum): stel de **Maximum current of the circuit** (maximale stroom van het circuit) in, bijvoorbeeld 16 A. Kies onder **Phase count** (aantal fasen) **Single-phase** (eenfasig) of **Three-phase** (driefasig). Twijfel je, vraag het dan aan de elektricien. Vink **I confirm commissioning.** (ik bevestig de ingebruikname) aan en tik op **Save** (opslaan).

   Staat er een auto aangesloten, dan kan het laden ongeveer 60 seconden later starten.

7. **Connect to Wi-Fi** (Nova verbinden met Wi-Fi): tik op **Scan** (netwerken zoeken), kies het thuisnetwerk, typ het wachtwoord en tik op **Connect** (verbinden). Wil je de laadpaal gebruiken zonder thuis-Wi-Fi, tik dan op **Skip this step** (deze stap overslaan): je bereikt hem dan alleen via zijn eigen Wi-Fi.
8. Noteer de twee getoonde adressen. Tik daarna op **Finish: switch off the setup network and open Nova on my network** (klaar: het installatienetwerk uitschakelen en Nova openen op mijn netwerk).
9. Komt de pagina niet vanzelf terug, verbind je telefoon dan met het thuis-Wi-Fi en open een van de twee adressen.

![De stap waarin je de maximale stroom instelt en het aantal fasen kiest](../images/en/setup.png)

## Het installateurswachtwoord

Het beschermt de instellingen. Typ het en tik op **Ontgrendelen**. Als je de pagina opnieuw laadt, blijf je ontgrendeld; een nieuw tabblad vraagt het opnieuw. De pagina’s vergrendelen zichzelf na 10 minuten zonder gebruik, en in elk geval na één uur. Tik op het hangslot bovenaan de pagina (**Vergrendelen**) als je klaar bent, vooral op een gedeeld apparaat. Na 5 verkeerde wachtwoorden moet je wachten, elke keer langer.

## Kies welke pagina’s om het wachtwoord vragen

In het begin vraagt elke instellingenpagina om het wachtwoord, behalve **Planning**. Om dit te wijzigen, open je **Instellingen** > **Toegang**, vink je de pagina onder **Beveiligde pagina’s** uit, typ je het installateurswachtwoord en tik je op **Opslaan**. **Toegang**, **Elektrische installatie** en **Beveiliging** vragen altijd om het wachtwoord.

Laat je bijvoorbeeld **Zon** open, dan kan iedereen in huis de zonnefunctie aanzetten en de instellingen ervan wijzigen, zonder wachtwoord. Om op het scherm **Laden** de modus **Zon** te kiezen, is het wachtwoord nooit nodig.

**Iedereen kan een open pagina gebruiken**: elk apparaat op je thuis-Wi-Fi of op het eigen Wi-Fi van de laadpaal, en iedereen op internet als je Nova daar bereikbaar hebt gemaakt. Voordat je een pagina openzet:

- **Belastingbeperking**, **Zon**, **Metingen**, **MQTT**: verkeerde waarden kunnen ervoor zorgen dat de belastingbeperking je hoofdzekering niet meer beschermt.
- **Energieteller**: iedereen kan het totaal voorgoed op nul zetten, of de [stroomkalibratie](charger-settings.md#kalibratie-van-de-stroom) wijzigen. Verkeerde waarden kunnen ervoor zorgen dat de belastingbeperking en de overstroomcontrole niet meer beschermen.
- **Netwerk**: iemand kan de laadpaal met een ander netwerk verbinden. Een apparaat op dat netwerk dat het adres van je MQTT-broker heeft, ontvangt dan het wachtwoord ervan.
- **Firmware**: iedereen kan de [controller herstarten](charger-settings.md#de-controller-herstarten), en elke firmware kan worden geïnstalleerd. Die kan alles wijzigen, ook de elektrische limieten en veiligheidscontroles, je Wi-Fi- en MQTT-wachtwoorden lezen, en blijven staan, ook als je de pagina daarna weer beveiligt.
- **Het eigen Wi-Fi van de laadpaal telt ook mee.** Het start vanzelf op wanneer het thuis-Wi-Fi wegvalt, en iedereen kan het fabriekswachtwoord vinden: `openevse`. Verander dat eerst, op **Netwerk**.

Een fabrieksreset vanaf de pagina vraagt altijd om het wachtwoord.

Een meter of een domoticasysteem dat waarden via HTTP stuurt, heeft geen wachtwoord nodig, maar wel een [token](home-meter.md#het-token), aan te maken onder **Instellingen** > **Toegang**.

## De firmware bijwerken

De firmware is Nova zelf. Het makkelijkst is om [de laadpaal hem zelf te laten downloaden](user-guide.md#nova-bijwerken) (**Online bijwerken**). Wil je hem zelf sturen (**Handmatig bijwerken**), dan heb je het **updatebestand** nodig voor het Wi-Fi-board van je laadpaal. Gepubliceerde versies staan op de [Releases-pagina](https://github.com/KipK/openevse-nova/releases) van het project: neem `nova-esp32-vX.Y.Z.bin`, waarbij `vX.Y.Z` de versie is. Het is hetzelfde bestand voor elk board. De bestanden met `usb` in hun naam horen niet op deze pagina. **Installeer alleen Nova-bestanden, van een bron die je vertrouwt.** Nova controleert het bestand, maar controleert de handtekening van de uitgever niet. Andere firmware kan je maximale stroom negeren.

1. Is de auto aan het laden, tik dan op **Pauzeren**.
2. Open **Instellingen** > **Firmware**. Ontgrendel de pagina als die beveiligd is.
3. Kies onder **Handmatig bijwerken** het bestand bij **Firmwarebestand**.
4. Tik op **Installatie controleren**. Voer in het venster dat opent het installateurswachtwoord opnieuw in als de pagina beveiligd is, en tik daarna op **Firmware installeren**.
5. Wacht tot Nova opnieuw is opgestart. Onderbreek de stroom niet.

Je instellingen blijven bewaard. Start de nieuwe versie niet goed op, dan gaat de laadpaal terug naar de vorige en meldt hij **Update mislukt. De vorige versie draait nog.**

Om de originele firmware van de laadpaal terug te zetten, zie [Teruggaan naar de originele firmware](switch-to-nova.md#terugkeren-naar-de-originele-firmware).

## Instellingen opslaan en terugzetten

Onder **Instellingen** > **Firmware**, **Instellingenbestand**, kun je je instellingen in een bestand op je telefoon of computer bewaren, bijvoorbeeld voordat je het Wi-Fi-board vervangt.

**In het bestand**: de planning, belastingbeperking, zon, de metingen, de auto, het lampje, de tekst op het scherm, de opties om de auto wakker te maken en je stroomlimiet. **Niet erin**: de wachtwoorden, het token, het netwerk, de MQTT-broker, de badges, de pagina’s die zonder wachtwoord openstaan, de instellingen van de controller, het energietotaal en de geschiedenis. Houd het bestand toch voor jezelf: het beschrijft je huis.

**Om op te slaan**, tik je op **Instellingen downloaden**.

**Om terug te zetten**:

1. Doe op een nieuw board eerst [de eerste installatie](#eerste-installatie), met dezelfde maximale stroom, fasen en spanning. Heb je de spanning gewijzigd, herstart Nova dan. Gebruik je MQTT, stel dan ook de broker in.
2. Kies **Uit** op het scherm **Laden**.
3. Kies in **Instellingen** > **Firmware** het bestand. Er verandert nog niets: de pagina toont wat zal veranderen, bijvoorbeeld `power_limit_w: 9000 → 6000`. Verschilt er niets, dan zegt de pagina dat, en is er geen knop **Herstellen**.
4. Lees de lijst, vooral wat over de belastingbeperking en de metingen gaat, en tik daarna op **Herstellen**. Blijf op de pagina tot er staat dat de instellingen zijn hersteld.
5. Stuurt je meter zijn waarden via HTTP, maak dan een token aan onder **Instellingen** > **Toegang** en geef het aan de verzender. Kijk bij **Instellingen** > **Metingen**: de waarden moeten binnenkomen en kloppen. Gebruik je een [ontvangen vermogenslimiet](home-meter.md#ontvangen-vermogenslimiet), stuur die dan opnieuw: tot die tijd geldt alleen je eigen limiet. **Toegepaste vermogenslimiet**, onder **Belastingbeperking**, toont hem.
6. Kies op het scherm **Laden** de modus opnieuw.

**Stopt het terugzetten halverwege**, dan zegt de pagina bij welke instelling. Wat eerder is verstuurd, blijft bewaard, en de rest blijft zoals die was. Controleer dat de laadpaal nog op **Uit** staat, corrigeer wat de melding zegt, en kies daarna het bestand opnieuw: alleen wat ontbreekt, wordt verstuurd.

## Opnieuw beginnen

Ken je het wachtwoord, dan wist **Fabrieksinstellingen herstellen**, op de pagina **Firmware** onder **Herstarten en fabrieksinstellingen**, elke instelling, elk wachtwoord, elke badge, het energietotaal en de [geschiedenis](user-guide.md#geschiedenis). Je wordt om het wachtwoord gevraagd en om `factory-reset` te typen. De toegevoegde talen blijven. Doe daarna opnieuw [de eerste installatie](#eerste-installatie). Toont het scherm **Laden** daarna een pauze, tik dan op **Hervatten**.

## Je installateurswachtwoord kwijt

Je kunt het niet lezen of wijzigen vanaf de pagina, en open pagina’s helpen niet: **Toegang** vraagt nog steeds om het wachtwoord. Je moet de laadpaal wissen met [de knop van het Wi-Fi-board](#de-knop-van-het-wi-fi-board), en daarna opnieuw [de eerste installatie](#eerste-installatie) doen. Alle instellingen zijn dan weg.

Dezelfde knop helpt als Nova meldt dat de installateursgegevens onleesbaar zijn. Meldt Nova ook **Opslag is alleen-lezen**, maak de laadpaal daar dan niet voor open: de knop kan dan niets wissen. In dat geval, of als de knop niet werkt, moet het Wi-Fi-board met een USB-kabel op een computer worden aangesloten, gewist, en [Nova opnieuw geïnstalleerd](install-usb.md).

## De knop van het Wi-Fi-board

Het Wi-Fi-board heeft een eigen klein knopje, vaak gemarkeerd met `BOOT` of `GPIO0`. Het is niet de knop op de voorkant van de laadpaal.

> **Gevaar: netspanning.** Deze knop zit binnen in de laadpaal, die open moet: laat dat over aan een gekwalificeerde elektricien. De knop werkt alleen met de laadpaal onder spanning, dus er zijn onder spanning staande delen binnen handbereik.

Het gekleurde lampje van het board knippert om je te begeleiden. Schrijft [Nova op het scherm van de laadpaal](user-guide.md#het-scherm-van-de-laadpaal), dan zegt dat ook wat je moet doen.

### Het eigen Wi-Fi van de laadpaal aanzetten

Bijvoorbeeld omdat je je router hebt vervangen en de laadpaal niet meer op je netwerk zit.

1. Houd de knop ongeveer 3 seconden ingedrukt: het lampje geeft **één flits** elke 2 seconden.
2. Laat los. Het netwerk `nova-` verschijnt binnen enkele seconden en blijft 5 minuten. Het thuis-Wi-Fi kan even wegvallen.
3. Verbind ermee, open `http://192.168.4.1`, en ga dan naar **Instellingen** > **Netwerk**.

Er wordt niets gewist, en de wachtwoorden blijven hetzelfde. Gedurende deze 5 minuten kan iedereen in de buurt die het wachtwoord van dit Wi-Fi kent, de [open pagina’s](#kies-welke-paginas-om-het-wachtwoord-vragen) gebruiken.

### Alles wissen

Dit wist voorgoed elke instelling, elk wachtwoord, elke badge, het energietotaal en de geschiedenis. De laadpaal heeft hiervoor zijn wachtwoord niet nodig. Het werkt ook bij een board dat uit de laadpaal is gehaald en zonder de controller stroom krijgt.

1. Maak de auto los.
2. Houd de knop ongeveer 12 seconden ingedrukt, tot het lampje elke 2 seconden **twee flitsen** geeft, en laat los. Er is nog niets gewist.
3. Het lampje geeft **drie flitsen**. Houd binnen 10 seconden de knop opnieuw 3 seconden ingedrukt, en laat dan los. Om te annuleren, doe je niets.
4. Raak de knop niet meer aan tot de laadpaal opnieuw is opgestart.
5. Doe [de eerste installatie](#eerste-installatie) **meteen**: tot dan heeft het Wi-Fi van de laadpaal zijn fabriekswachtwoord, `openevse`, en kan iedereen in de buurt het installateurswachtwoord kiezen.
6. Toont het scherm **Laden** daarna een pauze, tik dan op **Hervatten** voordat de eerste laadbeurt begint.

Is de laadpaal na 2 minuten niet opnieuw opgestart, zet hem dan uit en weer aan bij de automaat. Vraagt hij daarna om de eerste installatie, dan is hij gewist. Zo niet, dan heeft hij geweigerd: er was een auto aangesloten, er werd een storing getoond, er liep een update, de opslag was alleen-lezen, of de controller van de laadpaal antwoordde niet. Hij kan dan op **Uit** staan: kies de modus opnieuw en begin opnieuw zonder auto. Weigert hij nog steeds, dan blijft alleen de USB-methode hierboven over.

## Als er iets niet klopt

| Wat je ziet | Waarschijnlijke oorzaak | Wat je moet doen |
|---|---|---|
| Het Wi-Fi-netwerk `nova-` is terug | De laadpaal kan het thuis-Wi-Fi al meer dan een minuut niet bereiken | Controleer de router. Om van netwerk te wisselen, verbind je met `nova-`, open `http://192.168.4.1`, en ga dan naar **Instellingen** > **Netwerk** |
| De laadpaal staat niet op je netwerk en `nova-` is er niet | De laadpaal zit op een ander netwerk, of is niet te vinden | Zet het eigen Wi-Fi aan met [de knop van het Wi-Fi-board](#het-eigen-wi-fi-van-de-laadpaal-aanzetten) |
| Alleen een fout met `origin_rejected` | Je gebruikt een naam die Nova niet kent | Open Nova met het IP-adres, voeg daarna de naam toe onder **Instellingen** > **Netwerk** > **Extra hostnamen** en herstart |
| **Installateursinstellingen onleesbaar** | De opgeslagen instellingen zijn beschadigd | Stel de maximale stroom van het circuit opnieuw in |

Voor dagelijkse problemen, zie de [probleemoplossingsgids](troubleshooting.md).

## Instellingen

![Het scherm Instellingen](../images/en/settings.png)

| Op het scherm Instellingen | Wat je daar vindt | Vraagt om het wachtwoord |
|---|---|---|
| **Status laadpaal** | totale energie, temperatuur, [gezondheid van de laadpaal](troubleshooting.md#staat-van-de-laadpaal), netwerk, versies, waarschuwingen | nee |
| **Voorkeuren** (op het scherm zelf) | **Taal** ([een taal toevoegen of verwijderen](user-guide.md#kies-je-taal)) en **Thema**: **Automatisch**, **Licht** of **Donker** | nee |
| **Laden** > **Planning** | [laden op de uren die je kiest](scheduled-charging.md) | nee, in het begin |
| **Laden** > **Zon** | [laden met je overtollige zonne-energie](solar-charging.md) | ja, in het begin |
| **Laden** > **Belastingbeperking** | [je hoofdzekering beschermen](load-shedding.md) | ja, in het begin |
| **Laden** > **Auto** | [de batterij en actieradius van je auto](vehicle.md) | ja, in het begin |
| **Verbindingen** > **Netwerk** | thuis-Wi-Fi, wachtwoord toegangspunt, naam van de laadpaal (**Hostnaam**), **Tijdserver**; **Extra hostnamen** | ja, in het begin; altijd voor de extra namen |
| **Verbindingen** > **MQTT** en **Metingen** | [de meter van je huis](home-meter.md) | ja, in het begin |
| **Laadpaal** > **Elektrische installatie** | [de drie maximale stromen, spanningsniveau, kabeldetectie](charger-settings.md), **Aantal fasen**, **Spanning per fase** (230 V in Europa, 240 V in de VS) | altijd |
| **Laadpaal** > **Beveiliging** | [de veiligheidscontroles en storingstellers van de laadpaal](charger-settings.md#beveiliging) | altijd |
| **Laadpaal** > **Energieteller** | totale energie; **Totaal van de controller importeren** neemt over wat de laadpaal eerder telde; **Meter op nul zetten** zet hem voorgoed op nul; [stroomkalibratie](charger-settings.md#kalibratie-van-de-stroom) | ja, in het begin |
| **Laadpaal** > **Lampje en scherm** | [helderheid van het lampje van de laadpaal](user-guide.md#het-lampje-op-de-laadpaal), ook in rust, [tekst op het scherm](user-guide.md#het-scherm-van-de-laadpaal) en [het schermtype](charger-settings.md#schermtype) | ja, in het begin |
| **Laadpaal** > **Firmware** | versies, [update](#de-firmware-bijwerken), [controller herstarten](charger-settings.md#de-controller-herstarten), **Nova herstarten**, **Fabrieksinstellingen herstellen**, [instellingenbestand](#instellingen-opslaan-en-terugzetten) (vraagt altijd om het wachtwoord) | ja, in het begin |
| **Laadpaal** > **Toegang** | installateurswachtwoord, [welke pagina’s erom vragen](#kies-welke-paginas-om-het-wachtwoord-vragen) | altijd |

De spanning, de namen en de tijdserver werken pas na een herstart: **Nova herstarten** staat op dezelfde pagina.

**Ontwikkelaar** is niet nodig om de laadpaal te gebruiken. Het wachtwoord is het [installateurswachtwoord](#het-installateurswachtwoord).
