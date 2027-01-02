[English](../en/switch-to-nova.md) · [Všechny návody](README.md)

# Přechod na Novu

Má vaše nabíjecí stanice OpenEVSE už webovou stránku? Novu na ni můžete nainstalovat z prohlížeče. Nic se neotevírá ani nerozebírá a můžete se [vrátit](#návrat-k-původnímu-firmware).

**Vaše dosavadní nastavení se nepřenesou.** Než začnete, poznamenejte si je.

[Bude to fungovat na vaší nabíjecí stanici?](#bude-to-fungovat-na-vaší-nabíjecí-stanici) · [Co se změní](#co-se-změní) · [Instalace Novy](#instalace-novy) · [Návrat](#návrat-k-původnímu-firmware) · [Přes USB](#instalace-novy-přes-usb)

## Bude to fungovat na vaší nabíjecí stanici?

Otevřete dosavadní stránku nabíjecí stanice, potom **Settings** (Nastavení) > **Firmware**. Podívejte se na dva řádky:

| Řádek | Potřebujete |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` nebo `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 nebo novější** |

Názvy se mohou mezi verzemi trochu lišit.

- **Jiný název na prvním řádku?** Nova se nehodí. To platí pro nabíjecí stanice s velkou barevnou dotykovou obrazovkou nebo síťovým (Ethernet) konektorem.
- **Menší číslo na druhém řádku?** Nechte nejdřív aktualizovat řídicí jednotku nabíjecí stanice. [Proč je to tak](installation.md#před-instalací-novy).

## Co se změní

Hlavní věci najdete znovu, někdy pod jiným názvem:

| Dříve | V Nově |
|---|---|
| Eco mode, Solar Divert (solární přebytek) | režim [**Solár**](solar-charging.md) |
| Current Shaper (omezení proudu) | [**Omezení odběru**](load-shedding.md) |
| Charge Manager (plánovač), pravidla časovače | režim [**Plán**](scheduled-charging.md) |
| Session limit (limit relace) | [Limit podle času, energie, baterie nebo dojezdu](user-guide.md#ukončení-tohoto-nabíjení-po-čase-nebo-energii) |
| RFID badges (RFID karty) | [Karty](badges.md), které je potřeba přidat znovu |
| OpenEVSE integration of Home Assistant (integrace OpenEVSE v Home Assistant) | [Zjišťování přes MQTT](home-assistant.md), s vlastní kartou |

**Nova nenabízí** OCPP, Emoncms, přímé propojení s účtem Tesla, sdílení proudu mezi několika nabíjecími stanicemi ani vestavěné HTTPS. Pokud se bez některé z nich neobejdete, ponechte původní firmware.

**Automatizace musíte vytvořit znovu.** Dřívější integrace Home Assistant, témata MQTT a API s Novou nefungují.

## Instalace Novy

### 1. Poznamenejte si svá nastavení

Stačí snímky obrazovky:

- maximální proud a to, zda je nabíjecí stanice jednofázová, nebo třífázová;
- název a heslo vaší Wi-Fi;
- adresu a uživatelské jméno vašeho brokeru MQTT a témata elektroměru;
- hodiny nabíjení.

Historie vašich nabíjení se nepřenese. Pokud ji chcete zachovat, stáhněte ji předem.

### 2. Stáhněte Novu

Na [stránce Releases Novy](https://github.com/KipK/openevse-nova/releases) vezměte soubor `.bin`, v jehož názvu **není** `usb`. Stejný soubor je pro každou podporovanou nabíjecí stanici.

### 3. Nainstalujte ji

1. **Odpojte auto.**
2. Na dosavadní stránce nabíjecí stanice otevřete **Settings** (Nastavení) > **Firmware**.
3. Pod **Firmware update** (aktualizace firmwaru) vyberte soubor a potom stiskněte **Install firmware** (Nainstalovat firmware).
4. Počkejte dvě minuty **bez přerušení napájení**. Původní stránka přestane odpovídat: je to normální.

### 4. Nastavte nabíjecí stanici

Objeví se nová Wi-Fi síť `nova-` a šest znaků. Její heslo je `openevse`. Připojte se k ní a postupujte podle [prvního nastavení](installation.md#první-nastavení).

> **Nastavte správný maximální proud okruhu**, ten, který jste si zapsali. Pokud si nejste jistí, zeptejte se elektrikáře.

Potom nastavte zpět, co jste používali: [měření](home-meter.md), [omezení odběru](load-shedding.md#rychlé-nastavení), [solár](solar-charging.md#rychlé-nastavení), [plán](scheduled-charging.md), [karty](badges.md#přidání-karty).

Chcete-li zachovat součet energie, otevřete **Nastavení** > **Počítadlo energie** a stiskněte **Importovat celkový stav řídicí jednotky**.

### 5. Vyzkoušejte ji

Připojte auto a spusťte nabíjení. Na obrazovce **Nabíjení** zkontrolujte, že **Povolené maximum** je takové, jaké čekáte.

### Síť `nova-` se neobjevila?

| Co vidíte | Co se stalo | Co dělat |
|---|---|---|
| Původní stránka pořád odpovídá | Soubor se nenainstaloval | Zkontrolujte soubor a zkuste to znovu |
| Vrátila se síť `OpenEVSE_` | Nova se nespustila, nabíjecí stanice vrátila původní firmware | Připojte se k této síti, heslo `openevse`, a znovu zadejte svá nastavení. Potom můžete instalaci zopakovat |
| Nic po 5 minutách | Nabíjecí stanice se možná nerestartovala | Vypněte její jistič na minutu, potom ho znovu zapněte. Pokud se nic nevrátí, zbývá ještě [USB](#instalace-novy-přes-usb) |

## Návrat k původnímu firmware

Nastavení Novy se ztratí: [uložte je do souboru](installation.md#uložení-a-obnovení-nastavení), pokud se možná vrátíte.

1. Stáhněte původní firmware z [jeho stránky Releases](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Vezměte ten, který jste měli: `openevse_wifi_v1.bin`, nebo `openevse_wifi_v1_16mb.bin`.
2. **Odpojte auto.** Nova instalaci odmítne, dokud je auto připojené.
3. V Nově otevřete **Nastavení** > **Firmware** a zvolte tento soubor.
4. Stiskněte **Review installation** (Zkontrolovat instalaci). Nova vás upozorní, že tento firmware pochází z jiného projektu: potvrďte.
5. Počkejte na síť `OpenEVSE_`, heslo `openevse`, a nabíjecí stanici znovu nastavte.

Původní firmware má vlastní ochrany a limity: před nabíjením zkontrolujte maximální proud.

## Instalace Novy přes USB

Hodí se jen pro novou desku, nebo když nabíjecí stanice přestane odpovídat.

> **Nebezpečí: síťové napětí.** Wi-Fi deska je uvnitř nabíjecí stanice. Kvalifikovaný elektrikář musí vypnout jistič a potom desku vyjmout, a to **dříve**, než se připojí k počítači.

Potřebujete převodník USB na sériový port **3,3 V** a program [esptool](https://github.com/espressif/esptool).

**1. Zjistěte, jakou desku máte.** Má 4 MB nebo 16 MB paměti:

```bash
esptool flash_id
```

Podívejte se na řádek **Detected flash size**.

**2. Vezměte odpovídající soubor** na [stránce Releases Novy](https://github.com/KipK/openevse-nova/releases):

| Detected flash size | Soubor, jehož název končí na |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Nainstalujte ho.** Název souboru nahraďte vaším:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Na desce se smaže všechno**, včetně nastavení. Desku vraťte zpět, zapněte napájení a potom proveďte [první nastavení](installation.md#první-nastavení).

**Nahráli jste soubor pro 4 MB na desku se 16 MB?** Nova funguje, ale drží tři přidané jazyky místo všech. Změnit to může jen nová instalace přes USB: aktualizace přes stránku nabíjecí stanice rozdělení paměti nikdy nemění. Soubor pro 16 MB se na desku se 4 MB nevejde: esptool ho odmítne.
