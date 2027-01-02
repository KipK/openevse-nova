[English](../en/install-usb.md) · [Alle handleidingen](README.md)

# Nova installeren via USB

Voor een nieuw board, of een laadpaal die niet meer reageert. Toont je laadpaal zijn webpagina, dan heb je geen USB nodig: [werk hem bij vanaf de pagina](user-guide.md#nova-bijwerken), of [stap over van de originele firmware](switch-to-nova.md#nova-installeren).

> **Gevaar: netspanning.** Het Wi-Fi-board zit in de laadpaal. Een gekwalificeerde elektricien moet de automaat uitschakelen en daarna het board eruit halen **voordat** het op een computer wordt aangesloten.

Deze pagina is voor het **OpenEVSE WiFi V1**-board: geen kleurenscherm en geen netwerkaansluiting. Nova werkt niet op de andere.

## Twee manieren om te installeren

| | Nieuwe installatie | Update |
|---|---|---|
| Voor | Een nieuw board, een andere firmware, een board dat niet opstart | Een board waarop Nova al staat |
| Je instellingen | **Alles gewist**, ook het Wi-Fi | Blijven bewaard |
| Welk bestand | Eindigt op `usb-4mb.bin` of `usb-16mb.bin` | Die zonder `usb` in de naam |

Twijfel je? Probeer eerst de update: die wist geen instellingen. Start Nova daarna nog steeds niet op, doe dan een nieuwe installatie.

## Het board aansluiten

Je hebt een computer en een USB-naar-seriële adapter nodig. **Zet de adapter op 3,3 V.** De voedingspin van het board accepteert ook 5 V, als je adapter alleen dat levert.

1. Sluit de adapter aan op het board: TX naar RX, RX naar TX, massa (GND) naar massa, en de voeding.
2. Zet het board in de installatiemodus: **houd de knop `GPIO0` ingedrukt**, druk `RESET` in en laat hem los, laat daarna `GPIO0` los.

Vindt de computer geen antwoord, doe dan stap 2 opnieuw. Misschien moet je dat voor elk commando doen.

## Met je browser

De makkelijkste manier, zonder iets te installeren: open de **[Nova-installatiepagina](https://kipk.github.io/openevse-nova/install/)** in Chrome, Edge of Opera op een computer. Ze herkent het geheugen van het board, kiest de juiste bestanden en biedt beide manieren aan.

1. Vink het veiligheidsvakje aan, druk dan op **Kies de poort en verbind** en kies de poort van uw adapter.
2. Kies **Update, mijn instellingen behouden** of **Nieuwe installatie**.
3. Wacht op **Klaar** zonder iets los te koppelen: hooguit ongeveer vier minuten.

Wilt u opnieuw verbinden, zet het board dan eerst weer in de installatiemodus.

## Met commando's

### 1. esptool installeren

[esptool](https://github.com/espressif/esptool) is het hulpprogramma van de maker van de chip. Gebruik versie 5 of nieuwer:

- **Windows, Mac, Linux**: download het van de [esptool-releasepagina](https://github.com/espressif/esptool/releases), pak het uit en open een terminal in die map;
- **of met Python**: `pip install esptool`.

Heb je het gedownload, typ dan `.\esptool` in plaats van `esptool` op Windows, en `./esptool` op Mac en Linux.

### 2. Bekijk het board

```bash
esptool flash-id
```

Lees de regel **Detected flash size** (gedetecteerde flashgrootte): `4MB` of `16MB`. Kiest esptool de verkeerde poort, voeg dan die van jou toe: `esptool --port COM5 flash-id` op Windows, `esptool --port /dev/ttyUSB0 flash-id` op Linux.

### 3. Installeren

Haal het bestand op de [Nova-releasepagina](https://github.com/KipK/openevse-nova/releases) en vervang hieronder de naam door die van jouw bestand.

**Nieuwe installatie: alles op het board wordt gewist.**

Voor een board van 4 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Voor een board van 16 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Update: je instellingen blijven bewaard.** Dezelfde twee commando's voor beide boards, in deze volgorde:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

De eerste schrijft Nova. De tweede vertelt het board deze versie te starten, niet de vorige.

Controleer de adressen voordat je op Enter drukt: een bestand op de verkeerde plek zorgt ervoor dat het board niet start. Daarna kun je altijd nog een nieuwe installatie doen.

## Het board terugplaatsen

1. Koppel de adapter los.
2. Met de automaat nog uit zet de elektricien het board terug, sluit de laadpaal en schakelt daarna de stroom in.
3. Na een nieuwe installatie doe je de [eerste installatie](installation.md#eerste-installatie). Na een update open je Nova zoals gewoonlijk.

## Als er iets misgaat

| Wat je ziet | Wat te doen |
|---|---|
| `Failed to connect`, of geen antwoord | Zet het board opnieuw in de installatiemodus. Controleer of TX en RX gekruist zijn |
| De poort is bezet of niet gevonden | Sluit de andere programma's die hem gebruiken. Probeer een andere USB-kabel: sommige geven alleen stroom door |
| De kabel raakte los tijdens het schrijven | Begin dezelfde installatie opnieuw. Niets is blijvend kapot |
| Het 16 MB-bestand wordt geweigerd | Het board heeft 4 MB: neem het bestand `usb-4mb.bin` |
| Een 16 MB-board houdt maar drie extra talen | Het heeft het 4 MB-bestand. Alleen een nieuwe installatie met het bestand `usb-16mb.bin` verandert dat |
