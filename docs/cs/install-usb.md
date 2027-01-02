[English](../en/install-usb.md) · [Všechny návody](README.md)

# Instalace Novy přes USB

Pro novou desku, nebo nabíjecí stanici, která už neodpovídá. Zobrazuje-li vaše nabíjecí stanice svou webovou stránku, USB nepotřebujete: [aktualizujte ji z té stránky](user-guide.md#aktualizace-novy), nebo [přejděte z původního firmware](switch-to-nova.md#instalace-novy).

> **Nebezpečí: síťové napětí.** Deska Wi-Fi je uvnitř nabíjecí stanice. Kvalifikovaný elektrikář musí vypnout jistič a desku vyjmout **dříve**, než ji připojíte k počítači.

Tato stránka je pro desku **OpenEVSE WiFi V1**: bez barevného displeje a bez konektoru pro síťový kabel (Ethernet). Nova na ostatních deskách nefunguje.

## Dva způsoby instalace

| | Nová instalace | Aktualizace |
|---|---|---|
| Pro | Novou desku, jiné firmware, desku, která nenaběhne | Desku, na které už Nova je |
| Vaše nastavení | **Všechno smazáno**, včetně Wi-Fi | Zůstane zachováno |
| Soubor k použití | Končí na `usb-4mb.bin` nebo `usb-16mb.bin` | Ten bez `usb` v názvu |

Nejste-li si jistí, zkuste nejdřív aktualizaci: nemaže žádná nastavení. Pokud Nova pak stále nenaběhne, proveďte novou instalaci.

## Připojení desky

Potřebujete počítač a adaptér USB-na-sériový. **Nastavte adaptér na 3,3 V.** Napájecí pin desky přijme i 5 V, pokud váš adaptér dává jen to.

1. Připojte adaptér k desce: TX na RX, RX na TX, zem (GND) na zem a napájení.
2. Přepněte desku do instalačního režimu: **podržte tlačítko `GPIO0`**, stiskněte a pusťte `RESET`, potom pusťte `GPIO0`.

Pokud počítač neodpoví, zopakujte krok 2. Možná to budete muset udělat před každým příkazem.

## Ve webovém prohlížeči

Nejjednodušší způsob, bez instalace čehokoli: otevřete **[instalační stránku Novy](https://kipk.github.io/openevse-nova/install/)** v Chrome, Edge nebo Opeře na počítači. Rozpozná paměť desky, vybere správné soubory a nabídne oba způsoby.

1. Zaškrtněte bezpečnostní políčko, potom stiskněte **Vyberte port a připojte** a vyberte port svého adaptéru.
2. Zvolte **Aktualizace, ponechat nastavení** nebo **Nová instalace**.
3. Počkejte na **Hotovo** a nic neodpojujte: nejvýše asi čtyři minuty.

Než se připojíte znovu, uveďte desku opět do instalačního režimu.

## Pomocí příkazů

### 1. Instalace esptool

[esptool](https://github.com/espressif/esptool) je nástroj výrobce čipu. Použijte verzi 5 nebo novější:

- **Windows, Mac, Linux**: stáhněte jej ze [stránky vydání esptool](https://github.com/espressif/esptool/releases), rozbalte jej a otevřete terminál ve složce;
- **nebo s Pythonem**: `pip install esptool`.

Pokud jste ho stáhli, napište na Windows `.\esptool` místo `esptool` a na Mac a Linux `./esptool`.

### 2. Podívejte se na desku

```bash
esptool flash-id
```

Přečtěte řádek **Detected flash size** (zjištěná velikost flash paměti): `4MB` nebo `16MB`. Vybere-li esptool špatný port, přidejte svůj: `esptool --port COM5 flash-id` na Windows, `esptool --port /dev/ttyUSB0 flash-id` na Linuxu.

### 3. Instalace

Vezměte soubor na [stránce vydání Novy](https://github.com/KipK/openevse-nova/releases) a níže nahraďte jeho název názvem svého souboru.

**Nová instalace: vše na desce se smaže.**

Pro desku 4 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Pro desku 16 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Aktualizace: vaše nastavení se zachovají.** Stejné dva příkazy pro obě desky, v tomto pořadí:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

První zapíše Novu. Druhý řekne desce, aby spustila tuto verzi, ne tu, která tam byla předtím.

Zkontrolujte adresy, než stisknete Enter: soubor na špatném místě zabrání desce naběhnout. Pak můžete vždy provést novou instalaci.

## Vrácení desky zpět

1. Odpojte adaptér.
2. S jističem stále vypnutým elektrikář desku vrátí na místo, zavře nabíjecí stanici a potom zapne napájení.
3. Po nové instalaci proveďte [první nastavení](installation.md#první-nastavení). Po aktualizaci otevřete Novu jako obvykle.

## Když něco nejde

| Co vidíte | Co dělat |
|---|---|
| `Failed to connect`, nebo žádná odpověď | Přepněte desku znovu do instalačního režimu. Zkontrolujte, zda jsou TX a RX zkříženy |
| Port je obsazen nebo nenalezen | Zavřete ostatní programy, které ho používají. Zkuste jiný kabel USB: některé přenášejí jen napájení |
| Kabel se během zápisu odpojil | Spusťte stejnou instalaci znovu. Nic není trvale rozbité |
| Soubor pro 16 MB je odmítnut | Deska má 4 MB: vezměte soubor `usb-4mb.bin` |
| Deska 16 MB si ponechá jen tři přidané jazyky | Má soubor pro 4 MB. Změnit to může jen nová instalace se souborem `usb-16mb.bin` |
