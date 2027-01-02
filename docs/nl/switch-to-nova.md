[English](../en/switch-to-nova.md) · [Alle handleidingen](README.md)

# Overstappen naar Nova

Heeft je OpenEVSE-laadpaal al een webpagina? Dan kun je Nova vanuit je browser installeren. Je hoeft niets open te maken of uit elkaar te halen, en je kunt [terugkeren](#terugkeren-naar-de-originele-firmware).

**Je huidige instellingen worden niet overgenomen.** Schrijf ze op voordat je begint.

[Werkt het op mijn laadpaal?](#werkt-het-op-mijn-laadpaal) · [Wat verandert er](#wat-verandert-er) · [Nova installeren](#nova-installeren) · [Terugkeren](#terugkeren-naar-de-originele-firmware) · [Via USB](#nova-installeren-via-usb)

## Werkt het op mijn laadpaal?

Open de huidige pagina van de laadpaal, en daarna **Settings** (instellingen) > **Firmware**. Kijk naar twee regels:

| Regel | Wat je nodig hebt |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` of `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 of nieuwer** |

De namen kunnen per versie een beetje verschillen.

- **Een andere naam op de eerste regel?** Nova past niet. Dat geldt voor laadpalen met een groot kleurenaanraakscherm of een netwerkaansluiting (Ethernet).
- **Een kleiner getal op de tweede?** Laat eerst de controller van de laadpaal bijwerken. [Lees hier waarom](installation.md#vóór-je-nova-installeert).

## Wat verandert er

Je vindt de belangrijkste dingen terug, soms onder een andere naam:

| Voorheen | In Nova |
|---|---|
| Eco mode, Solar Divert | [**Zon**](solar-charging.md) |
| Current Shaper | [**Belastingbeperking**](load-shedding.md) |
| Charge Manager, timer rules | [**Gepland**](scheduled-charging.md) |
| Session limit | [Limiet in tijd, energie, batterij of actieradius](user-guide.md#deze-laadbeurt-stoppen-na-een-tijd-of-energie) |
| RFID-badges | [Badges](badges.md), opnieuw toe te voegen |
| De OpenEVSE-integratie van Home Assistant | [Ontdekking via MQTT](home-assistant.md), met een eigen kaart |

**Nova biedt niet** OCPP, Emoncms, de directe koppeling met een Tesla-account, stroomdeling tussen meerdere laadpalen, of ingebouwde HTTPS. Kun je er één niet missen, blijf dan bij de originele firmware.

**Je automatiseringen moet je opnieuw maken.** De vroegere Home Assistant-integratie, MQTT-topics en API werken niet met Nova.

## Nova installeren

### 1. Schrijf je instellingen op

Schermafbeeldingen volstaan:

- de maximale stroom, en of de laadpaal eenfasig of driefasig is;
- de naam en het wachtwoord van je Wi-Fi;
- het adres en de gebruikersnaam van je MQTT-broker, en de topics van de meter;
- je laaduren.

De geschiedenis van je laadbeurten wordt niet overgenomen. Download die eerst als je hem wilt bewaren.

### 2. Download Nova

Op de [Releases-pagina van Nova](https://github.com/KipK/openevse-nova/releases) neem je het `.bin`-bestand **zonder** `usb` in de naam. Hetzelfde bestand past op elke ondersteunde laadpaal.

### 3. Installeer het

1. **Maak de auto los.**
2. Open op de huidige pagina van de laadpaal **Settings** (instellingen) > **Firmware**.
3. Kies onder **Firmware update** (update van de firmware) het bestand en druk daarna op **Install firmware** (firmware installeren).
4. Wacht twee minuten **zonder de stroom uit te schakelen**. De oude pagina reageert niet meer: dit is normaal.

### 4. Stel de laadpaal in

Er verschijnt een nieuw Wi-Fi-netwerk, `nova-` gevolgd door zes tekens. Het wachtwoord is `openevse`. Verbind ermee en volg de [eerste installatie](installation.md#eerste-installatie).

> **Stel de juiste maximale stroom van het circuit in**, die je hebt genoteerd. Twijfel je, vraag het dan aan je elektricien.

Zet daarna terug wat je gebruikte: [meter](home-meter.md), [belastingbeperking](load-shedding.md#snelle-installatie), [zon](solar-charging.md#snelle-installatie), [planning](scheduled-charging.md), [badges](badges.md#een-badge-toevoegen).

Om je energietotaal te behouden, open je **Instellingen** > **Energieteller** en druk je op **Totaal van de controller importeren**.

### 5. Probeer het

Sluit de auto aan en start een laadbeurt. Controleer op het scherm **Laden** of het **Toegestaan maximum** is wat je verwacht.

### Geen `nova-`-netwerk?

| Wat je ziet | Wat er is gebeurd | Wat je moet doen |
|---|---|---|
| De oude pagina reageert nog | Het bestand is niet geïnstalleerd | Controleer het bestand en probeer opnieuw |
| Een `OpenEVSE_`-netwerk is terug | Nova is niet gestart, de laadpaal heeft de oude firmware teruggezet | Verbind met dat netwerk, wachtwoord `openevse`, en voer je instellingen opnieuw in. Daarna kun je het opnieuw proberen |
| Na 5 minuten nog helemaal niets | De laadpaal is misschien niet herstart | Zet de automaat van de laadpaal een minuut uit en weer aan. Komt er niets terug, dan blijft de [USB-methode](#nova-installeren-via-usb) over |

## Terugkeren naar de originele firmware

De instellingen van Nova gaan verloren: [bewaar ze in een bestand](installation.md#instellingen-opslaan-en-terugzetten) als je misschien terugkeert.

1. Download de originele firmware van [de releasepagina ervan](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Neem het bestand dat je had: `openevse_wifi_v1.bin`, of `openevse_wifi_v1_16mb.bin`.
2. **Maak de auto los.** Nova weigert de installatie zolang de auto is aangesloten.
3. Open in Nova **Instellingen** > **Firmware** en kies dit bestand.
4. Druk op **Installatie controleren**. Nova waarschuwt dat deze firmware van een ander project komt: bevestig.
5. Wacht op het netwerk `OpenEVSE_`, wachtwoord `openevse`, en stel de laadpaal opnieuw in.

De originele firmware heeft eigen beveiligingen en limieten: controleer de maximale stroom voordat je gaat laden.

## Nova installeren via USB

Alleen nuttig voor een nieuw board, of als de laadpaal niet meer reageert.

> **Gevaar: netspanning.** Het Wi-Fi-board zit binnen in de laadpaal. Een gekwalificeerde elektricien moet de automaat uitzetten en daarna het board eruit halen **voordat** het op een computer wordt aangesloten.

Je hebt een **3,3 V** USB-naar-serieel-adapter nodig en het programma [esptool](https://github.com/espressif/esptool).

**1. Zoek uit welk board je hebt.** Het heeft 4 MB of 16 MB geheugen:

```bash
esptool flash_id
```

Kijk naar de regel **Detected flash size**.

**2. Neem het bijpassende bestand** van de [Releases-pagina](https://github.com/KipK/openevse-nova/releases) van Nova:

| Gedetecteerde flashgrootte | Bestand waarvan de naam eindigt op |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Installeer het.** Vervang de bestandsnaam door die van jouw bestand:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Alles op het board wordt gewist**, ook de instellingen. Plaats het board terug, zet de stroom aan, en doe daarna de [eerste installatie](installation.md#eerste-installatie).

**Heb je het 4 MB-bestand op een 16 MB-board gezet?** Nova werkt, maar bewaart dan drie extra talen in plaats van alle. Alleen een nieuwe installatie via USB verandert dat: een update vanaf de pagina verandert nooit hoe het geheugen is verdeeld. Het 16 MB-bestand past niet op een 4 MB-board: esptool weigert het.
