[English](../en/badges.md) · [Alle handleidingen](README.md)

# Laden met een badge

Als je laadpaal een badgelezer heeft, kun je het laden voorbehouden aan mensen met een badge. In het begin is de toegang vrij: niemand heeft een badge nodig.

Alleen de badge is genoeg om het laden te starten, te stoppen en te hervatten, ook zonder Wi-Fi.

## Elke dag

| Ik wil… | Wat je doet |
|---|---|
| Laden | Houd de badge voor en sluit de auto binnen een minuut aan. Of sluit eerst de auto aan en houd daarna de badge voor |
| Stoppen | Houd dezelfde badge voor |
| Hervatten | Houd hem opnieuw voor |

Houd de badge ongeveer een seconde bij de lezer. Tussen twee keer voorhouden haal je hem minstens drie seconden weg. Een badge die op de lezer blijft liggen, telt maar één keer.

Voorbeeld: ’s avonds sluit Anna haar auto aan, in de modus **Gepland**, en houdt haar badge voor. Het laden start zelf om 22:00. Als ze om 21:00 van gedachten verandert, houdt ze haar badge opnieuw voor en start er niets.

- De gekozen modus wordt gevolgd: bij **Zon** of **Gepland** wacht de auto op de zon of op het geplande tijdstip. Bij **Uit** start een badge niets.
- Na een stop wacht de laadpaal 30 seconden voordat hij opnieuw start. Je hoeft de badge dan niet nog eens voor te houden.
- Als het huis te veel stroom gebruikt, laat [belastingbeperking](load-shedding.md) de auto wachten. Daarna start het laden zelf weer.
- Terwijl de auto van Anna laadt, doet de badge van Marc niets.
- Als een [limiet voor deze laadbeurt](user-guide.md#deze-laadbeurt-stoppen-na-een-tijd-of-energie) de auto heeft gestopt, verwijdert een voorgehouden badge de limiet en begint het laden weer.

**Je moet de badge opnieuw voorhouden** nadat de auto is losgekoppeld, en na een stroomuitval, een update of een herstart van de laadpaal. Na een stroomuitval ’s nachts wacht de auto dus op je badge. De [**Start**](user-guide.md#elke-laadbeurt-zelf-starten) van een laadbeurt is anders: die wordt na een stroomuitval niet opnieuw gevraagd.

## Een badge toevoegen

1. Open **Instellingen** > **Toegang** en typ het [installateurswachtwoord](installation.md#het-installateurswachtwoord).
2. Typ onder **Badges** een naam, bijvoorbeeld “Anna”, en druk daarna op **Badge toevoegen**.
3. Het scherm van de laadpaal toont `Badge toevoegen`. Houd de badge binnen een minuut voor de lezer: op het scherm verschijnt `Badge toegevoegd`, en op de pagina **Badge toegevoegd.**
4. Vink **Een badge vereisen om te laden** aan.

Je kunt tot 16 badges opslaan. Om er één te verwijderen, druk je op **Verwijderen**. Als deze badge de huidige laadbeurt heeft gestart, stopt die. Zolang een badge vereist is, moet er minstens één overblijven.

**Als je het vakje aanvinkt, stopt de huidige laadbeurt.** Houd daarna een badge voor om het te hervatten.

Een telefoon kan meestal niet als badge dienen: die geeft elke keer een ander nummer.

## Starten zonder badge

Je badge vergeten? Met **Starten zonder badge toestaan vanaf de webpagina of MQTT** biedt het scherm **Laden** de knop **Starten zonder badge** aan zodra er een auto is aangesloten. De optie staat in het begin uit.

**Iedereen op je netwerk kan dan gaan laden**, ook vanaf het eigen Wi-Fi-netwerk van de laadpaal. Ook Home Assistant kan dat, als je [**Commando’s accepteren**](home-assistant.md#commandos-accepteren) hebt aangevinkt: [de kaart](home-assistant.md#de-kaart-voor-je-dashboard) toont dan dezelfde knop.

Deze toestemming geldt voor de auto die is aangesloten. Voor de volgende laadbeurt is een badge nodig, of weer **Starten zonder badge**. Elke opgeslagen badge kan deze laadbeurt stoppen.

Zonder deze optie kan iedereen nog steeds pauzeren vanaf de pagina, en een laadbeurt hervatten die al met een badge was toegestaan.

## Wat de laadpaal zegt

| Scherm Laden | Scherm van de laadpaal | Wat je doet |
|---|---|---|
| **Houd je badge voor om te laden.** | `Houd badge voor` | Houd je badge voor |
| **Onbekende badge.** | `Onbekende badge` | Deze badge is niet opgeslagen: voeg hem toe |
| **De badgelezer reageert niet.** | `RFID-fout` | Zie hieronder |

Tijdens het toevoegen van een badge kan het scherm van de laadpaal ook `Al opgeslagen` tonen (deze badge staat al in de lijst) of `Niet toegevoegd` (voeg hem opnieuw toe).

Het scherm van de laadpaal toont deze teksten alleen als [Nova ze op het scherm zet](user-guide.md#het-scherm-van-de-laadpaal).

## Als de lezer niet meer reageert

De huidige laadbeurt gaat door. Er kan geen nieuwe laadbeurt starten, ook niet met **Starten zonder badge**.

Zolang de lezer niet gerepareerd is, haal je het vinkje weg bij **Een badge vereisen om te laden** onder **Instellingen** > **Toegang**. Je badges blijven opgeslagen.

Meldt de pagina dat de badge-instellingen beschadigd zijn, druk dan op **Bescherming uitschakelen** en voeg daarna je badges opnieuw toe.

## Goed om te weten

- **Een badge kan gekopieerd worden.** Hij voorkomt dat een voorbijganger je laadpaal gebruikt, maar het is geen slot met hoge beveiliging.
- Nova toont of verstuurt het nummer van een badge nooit. Namen verschijnen alleen op de pagina **Toegang**.
