[English](../en/load-shedding.md) · [Alle handleidingen](README.md)

# Waarom gaat het laden thuis langzamer?

Gaat het laden langzamer als je de oven aanzet? Dat is **belastingbeperking**. Als die aanstaat, past Nova het laden aan wanneer je huishouden meer of minder vermogen gebruikt, zodat je binnen de limiet van je aansluiting blijft.

Als er te weinig vermogen overblijft, pauzeert het laden. **Je hoeft het niet opnieuw te starten.** Zodra er genoeg vermogen beschikbaar is, kan het ongeveer 30 seconden duren voordat de auto weer laadt.

Belastingbeperking reageert met enige vertraging. **Ze vervangt je hoofdzekering niet.**

[Een meterbericht begrijpen](#als-er-iets-niet-klopt) · [Belastingbeperking instellen](#snelle-installatie)

## Een voorbeeld

Eén fase, een contract van 6 kVA (limiet 6000, 230 V, een laadpaal van 32 A).

| Het huis, zonder de auto | De auto krijgt |
|---|---|
| gebruikt 1.200 W | 20 A |
| plus een oven (2.000 W) | 12 A |
| plus een waterkoker (2.000 W) | een pauze: er blijft minder dan 6 A over |
| de waterkoker stopt | 12 A |

---

## Belastingbeperking instellen voor installateurs

### Snelle installatie

Doe de stappen in deze volgorde. Sla je belastingbeperking op voordat de meterwaarden binnenkomen, dan pauzeert het laden of gaat het naar 6 A tot die er zijn. Deze pagina’s vragen om het installateurswachtwoord, tenzij je ze [open hebt gelaten](installation.md#kies-welke-paginas-om-het-wachtwoord-vragen).

1. [Sluit de meter aan](home-meter.md), via MQTT of [via HTTP](home-meter.md#de-waarden-via-http-versturen). Zet een waterkoker van 2.000 W aan en controleer dat **Netvermogen** met ongeveer 2.000 W stijgt. Zonder zonnepanelen zie je nooit `Het huis levert …`. Klopt een van de twee niet, laat de installatie dan nakijken voordat je verdergaat.
2. **Controleer de limieten van de laadpaal.** Controleer onder **Instellingen** > **Elektrische installatie** de **Maximale stroom van het circuit** en het **Aantal fasen**, en tik daarna op **Opslaan**. Die beschrijven de laadpaal, niet het huis: ze moeten overeenkomen met wat de elektricien heeft geïnstalleerd. Zolang je dit niet hebt gedaan, kan Nova de belastingbeperking niet opslaan. Kan Nova de opgeslagen limieten niet lezen, stel dan de maximale stroom opnieuw in, controleer het aantal fasen, en vink aan **Ik bevestig het aantal fasen.** en **Ik bevestig de ingebruikname.**
3. Open **Instellingen** > **Belastingbeperking** en zet **Belastingbeperking inschakelen** aan.
4. Vul **Vermogenslimiet (W of VA)** in met het vermogen van je elektriciteitscontract:

   | Je contract | Type |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova voegt zelf geen marge toe. Wil je er wel een, typ dan een lager getal.

5. **Drie fasen?** Als je meter de ampère per fase geeft, vul dan ook **Stroomlimiet per fase (A)** in: één fase kan overbelast raken terwijl het totaal er goed uitziet.
6. Tik op **Opslaan**. Laat de andere instellingen zoals ze zijn.

Met één fase en een contract van 9 kVA typ je één getal: 9000.

![De pagina belastingbeperking met een vermogenslimiet van 9000](../images/en/load-shedding.png)

### Als de meter stopt

Nova wacht standaard 90 seconden en doet daarna wat je hebt gekozen onder **Wanneer de meterwaarden niet meer binnenkomen**:

- **Laden pauzeren**: de veilige keuze, en de gebruikelijke.
- **Laden op 6 A**: ongeveer 1.400 W op één fase, of 4.100 W op drie fasen. Nova ziet het huis dan niet meer. Kies dit alleen als het huis en de auto samen nooit boven je limiet kunnen komen bij dat vermogen. Lieten de laatste waarden geen ruimte voor de auto, dan blijft het laden gepauzeerd. Maar na een herstart is Nova die waarden vergeten: de auto kan dan op 6 A laden, ook als het huis te veel gebruikt.

Zodra de meter weer werkt, gaat het laden vanzelf terug naar normaal.

### De andere instellingen

**Stroomlimiet per fase (A).** Bij één fase en een meter die het vermogen geeft, laat je dit leeg. Vul het in als:

- je één fase hebt en je meter ampère geeft, maar geen vermogen. Voorbeeld: een hoofdzekering van 45 A, typ `45`;
- je drie fasen hebt. Voorbeeld: een hoofdzekering van 3 × 25 A, typ `25`.

Gebruik de **hoofdzekering** van het huis, niet de automaat van de laadpaal. Een aanduiding zoals 15/45 is een bereik: kijk naar hoe de zekering is ingesteld. Ligt je contract lager dan de zekering, typ dan de ampère van het contract (9 kVA op één fase: 45. 12 kVA op drie fasen: 20).

De limiet telt alles op de fase mee, ook de auto. Ze heeft de stroom nodig van elke fase die de laadpaal gebruikt, onder **Metingen**. Staan beide limieten aan, dan wint de strengste. Stuurt je meter zijn ampère te laat, gebruik dan alleen de vermogenslimiet ([hoe je dat controleert](home-meter.md#late-waarden)).

**Meterwaarde te oud na (seconden).** Ongeveer drie keer de tijd tussen twee waarden van je meter: `90` bij één waarde elke 30 seconden. Een langere waarde zorgt dat Nova een stilgevallen meter later merkt.

**Wachttijd voordat de stroom omhoog gaat (seconden).** Houd `60` aan. Nova versnelt pas nadat het vermogen zo lang vrij is geweest. Een kortere wachttijd kan ertoe leiden dat het huis de limiet overschrijdt. Het verlagen van de stroom wordt er nooit door uitgesteld.

**Een limiet die overdag verandert.** Je domotica kan de vermogenslimiet verlagen, bijvoorbeeld tijdens piekuren: zie [Ontvangen vermogenslimiet](home-meter.md#ontvangen-vermogenslimiet). Via MQTT stuur je die bewaard; via HTTP één keer per wijziging. Na een herstart of een opslag van de instellingen geldt je ingestelde limiet tot er weer een waarde binnenkomt.

**W of VA.** Sommige meters geven VA in plaats van W. Nova telt 1 VA als 1 W. Reken niets om.

### Het signaal limiet overschreden

Optioneel. Sommige meters sturen hun vermogen te laat, maar kunnen meteen zeggen dat je afgesproken vermogen wordt overschreden. Met dit aan/uit-signaal reageert Nova sneller. Om het in te stellen, zie [Het signaal limiet overschreden sturen](home-meter.md#het-signaal-limiet-overschreden-sturen).

Het signaal kan de stroom alleen verlagen. **Het vervangt de meter niet**: de vermogenslimiet en de meterwaarden blijven nodig. **Het garandeert ook niet dat je stroom niet wordt afgeschakeld.**

Zolang het signaal aan staat:

- Een meterwaarde boven de limiet verlaagt de stroom met de juiste waarde, zoals gewoonlijk.
- Komt er binnen de **Wachttijd voor 6 A** (15 seconden) geen meterwaarde, dan gaat het laden naar 6 A.
- Komt er één binnen, dan begint de wachttijd opnieuw, één keer. Staat het signaal aan het eind daarvan nog aan, dan gaat het laden naar 6 A.
- Op 6 A gaat het laden door zolang de meter recente waarden binnen de limiet stuurt. Staat het signaal na nog eens dezelfde wachttijd nog aan en is er geen recente waarde, dan pauzeert het laden tot het signaal uitgaat, ook als de meter meteen weer waarden stuurt.
- De stroom gaat nooit omhoog.

Zodra het signaal uit is, gelden de gewone regels. Was een laadbeurt door het signaal gepauzeerd, dan wacht die eerst de tijd van **Wachttijd voordat de stroom omhoog gaat** (60 seconden) af. Daarna start ze weer op 6 A, blijft daar minstens even lang, en versnelt dan.

Een `ON` telt hooguit 15 minuten, tenzij het opnieuw wordt verstuurd.

**Welke wachttijd?** Houd 15 seconden aan. Voorbeeld met een auto van 7,4 kW:

| Auto uiterlijk op 6 A, met een wachttijd van | 15 seconden | 10 seconden |
|---|---|---|
| geen meterwaarde boven de limiet | na 23 seconden | na 18 seconden |
| er komt er laat één binnen, net boven de limiet | na 38 seconden | na 28 seconden |

Op een contract van 6 kVA dat al volledig wordt gebruikt, kan de meter na ongeveer 24 seconden de stroom afschakelen (berekend). Daar geeft 10 seconden meer marge, ten koste van enkele terugvallen naar 6 A die niet nodig waren.

**Dezelfde limiet voor beide.** Geef Nova dezelfde **Vermogenslimiet** als die waar het signaal voor waarschuwt, meestal je contract. Staat die van Nova hoger, dan kan de overschrijding doorgaan terwijl de auto op 6 A laadt.

### Als Nova opnieuw start

Had Nova het laden gepauzeerd, dan onthoudt Nova dat, en het laden hervat vanzelf zodra er ruimte is. Dit geldt ook na een stroomuitval.

Maar een stroomuitval heft een pauze op die je met **Pauzeren** hebt gemaakt. Om de laadpaal stilgezet te houden, kies je de modus **Uit**.

Soms weet Nova niet zeker of het laden door Nova zelf is gepauzeerd. Dan toont Nova `Gepauzeerd. Druk op Hervatten om te laden.` en wacht op **Hervatten**. Dat kan gebeuren als je vóór de herstart op **Pauzeren** had gedrukt, na twee herstarten vlak na elkaar, of na een mislukte update.

### Hoe snel Nova reageert

- **Vertragen**: meteen, bij de volgende meterwaarde. Met één apparaat dat je aanzet, binnen ongeveer 15 tot 45 seconden, afhankelijk van hoe vaak je meter waarden stuurt. Meerdere wijzigingen vlak na elkaar kunnen tot ongeveer 2 minuten duren.
- **Versnellen**: ongeveer 60 tot 90 seconden nadat het vermogen vrijkomt, soms langer.
- **Hervatten na een pauze**: ongeveer 30 seconden nadat er weer ruimte is.

Om de meter goed te laten werken, moet hij met een vast interval een waarde sturen, ook als er niets verandert, en moet elke waarde binnen 10 seconden bij Nova aankomen. Hij mag geen gemiddelde over enkele minuten sturen.

### Als er iets niet klopt

Deze meldingen verschijnen op het scherm **Laden**. Voor de andere, zoals `Gepauzeerd. Druk op Hervatten om te laden.`, zie de [gebruikershandleiding](user-guide.md#als-er-iets-niet-klopt). Heb je **Laden op 6 A** gekozen, dan kunnen de meldingen beginnen met `Laden op 6 A:` of `Beperkt tot 6 A:`.

| Wat je ziet | Waarom | Wat je moet doen |
|---|---|---|
| `Gepauzeerd: de meter heeft geen recente waarde gestuurd. Hervat vanzelf.` | De meter staat uit, of stuurt te zelden | Controleer onder **Wat Nova ziet** hoe oud elke waarde is. Komt er geen nieuwe waarde, controleer dan de meter. Komen de waarden traag binnen, verhoog dan **Meterwaarde te oud na (seconden)** |
| `Gepauzeerd: Nova wacht op een tweede meterwaarde. Hervat vanzelf.` | Nova is net opnieuw gestart, of de meterinstellingen zijn opgeslagen | Wacht tot anderhalve minuut |
| `Gepauzeerd: het huis verbruikt te veel. Hervat vanzelf.` | Een auto kan niet onder 6 A laden | Zet iets uit, of wacht |
| `Gepauzeerd: het signaal limiet overschreden. Hervat vanzelf.`, of `Laden op 6 A: het signaal limiet overschreden.` | Je meter of domotica meldt dat de limiet van je aansluiting wordt overschreden | Zet iets uit, of wacht. Blijft het, controleer dan de waarde van **Signaal limiet overschreden** onder **Metingen** |
| Het laden stopt en start vaak opnieuw | Wat overblijft, ligt dicht bij 6 A | Gebruik minder apparaten terwijl de auto laadt |
| `Gepauzeerd: een meterwaarde is niet ingesteld.` of `er is geen meterwaarde ingesteld` | Een limiet is ingesteld, maar de waarde ontbreekt | De pagina **Belastingbeperking** zegt welke. Vul het topic in bij **Metingen**, of maak die limiet leeg |
| `Gepauzeerd: de meter heeft een waarde gestuurd die Nova niet kan lezen. Hervat vanzelf.` | De meter stuurde een woord zoals "unavailable", of een onmogelijk getal | Controleer de meter in je domotica |
| Het huis overschrijdt de limiet een tijdje | Waarden komen te laat binnen, of de spanning klopt niet | Zie [Late waarden](home-meter.md#late-waarden) en [Spanning](home-meter.md#spanning) |
| **MQTT-instellingen onleesbaar** | De opgeslagen meterinstellingen zijn beschadigd | [Vul ze opnieuw in](home-meter.md#als-de-instellingen-verloren-zijn) |
| `Gepauzeerd: de instellingen van de belastingbeperking zijn verloren gegaan.` | De opgeslagen instellingen zijn beschadigd | Controleer en sla **Maximale stroom van het circuit** op, vul daarna **Belastingbeperking** opnieuw in en sla op |
