[English](../en/installation.md) · [Všechny návody](README.md)

# Nastavení a údržba nabíjecí stanice

[Před instalací](#před-instalací-novy) · [První nastavení](#první-nastavení) · [Aktualizace](#aktualizace-firmware) · [Ztracené heslo](#ztracené-instalatérské-heslo) · [Tlačítko Wi-Fi desky](#tlačítko-wi-fi-desky)

> Elektroinstalaci dělá kvalifikovaný elektrikář. **Maximální proud** nastavený v Nově musí odpovídat okruhu: příliš vysoká hodnota může přehřát kabeláž.

## Před instalací Novy

Má vaše nabíjecí stanice ještě původní firmware? Postupujte podle [Přechod na Novu](switch-to-nova.md).

Nová deska nebo nabíjecí stanice, která už neodpovídá? Postupujte podle [Instalace Novy přes USB](install-usb.md): stránka na webu Novy ji nainstaluje z vašeho prohlížeče, bez stahování souborů.

Vaše nabíjecí stanice má dva programy: Novu a program **řídicí jednotky**, desky, která řeší elektrickou bezpečnost. Nova potřebuje řídicí jednotku **verze 8.2.3 nebo novější**. Je-li vaše starší, nechte ji nejdřív aktualizovat: Nova to udělat nemůže. Jakmile Nova běží, verze je pod **Firmware řídicí jednotky** v **Nastavení** > **Stav nabíjecí stanice**, s varováním, když je příliš stará.

Se starší verzí může nabíjení zůstat zablokované. Nebo může po výpadku napájení začít dřív, než Nova použije vaše nastavení: karta, plán, proudový limit.

Pokud starší nabíjecí stanice začne nabíjet sama s časovačem nastaveným na vlastním displeji, vypněte ten časovač. Použijte místo něj [plán](scheduled-charging.md) Novy.

## První nastavení

Potřebujete nabíjecí stanici pod napětím, telefon nebo počítač a název a heslo domácí Wi-Fi.

Nová nabíjecí stanice ukazuje nastavení anglicky. Jakmile je na vaší domácí Wi-Fi, první stránka, kterou tam otevřete, nabídne [váš jazyk](user-guide.md#volba-jazyka).

1. V seznamu Wi-Fi sítí v telefonu vyberte síť nazvanou `nova-` a šest znaků, například `nova-a1b2c3`. Její heslo je `openevse`. Je to vlastní Wi-Fi nabíjecí stanice, nazývaná **access point** (přístupový bod).
2. Stránka se často otevře sama. Stiskněte **Open in browser** (otevřít v prohlížeči), nebo **Continue here** (pokračovat tady). Pokud se nic neotevře, zadejte do prohlížeče `http://192.168.4.1`.
3. Stiskněte **Start setup** (spustit nastavení).
4. **Create the installer password** (vytvořte instalatérské heslo): 6 až 32 znaků, bez diakritiky. Zapište si ho: [ztracené heslo se těžko obnovuje](#ztracené-instalatérské-heslo).
5. **Access-point password** (heslo přístupového bodu): chcete-li nahradit `openevse`, zadejte vlastní heslo alespoň z 8 znaků a stiskněte **Confirm password change** (potvrdit změnu hesla). Nebo stiskněte **Skip this step** (přeskočit tento krok).
6. **Installer maximum** (maximum instalatéra): nastavte **Maximum current of the circuit** (maximální proud okruhu), například 16 A. Pod **Phase count** (počet fází) zvolte **Single-phase** (jednofázové), nebo **Three-phase** (třífázové). Nejste-li si jistí, zeptejte se elektrikáře. Zaškrtněte **I confirm commissioning.** (potvrzuji uvedení do provozu) a stiskněte **Save** (uložit).

   Je-li připojené auto, nabíjení může začít zhruba 60 sekund poté.

7. **Connect to Wi-Fi** (připojit k Wi-Fi): stiskněte **Scan** (vyhledat sítě), vyberte domácí síť, zadejte její heslo a stiskněte **Connect** (připojit). Chcete-li nabíjecí stanici používat bez domácí Wi-Fi, stiskněte **Skip this step** (přeskočit tento krok): pak se k ní dostanete jen přes její vlastní Wi-Fi.
8. Zapište si obě zobrazené adresy. Potom stiskněte **Finish: switch off the setup network and open Nova on my network** (dokončit: vypnout instalační síť a otevřít Novu v mé síti).
9. Pokud se stránka sama nevrátí, připojte telefon k domácí Wi-Fi a otevřete jednu ze dvou adres.

![Krok nastavení, kde se nastaví maximální proud a zvolí počet fází](../images/en/setup.png)

## Instalatérské heslo

Chrání nastavení. Zadejte ho a stiskněte **Odemknout**. Po obnovení stránky zůstane přístup odemčený; nová záložka ho žádá znovu. Stránky se samy zamknou po 10 minutách bez použití a v každém případě po hodině. Až skončíte, klepněte na zámek nahoře na stránce (**Zamknout**), zvlášť na sdíleném zařízení. Po 5 špatných heslech musíte počkat, pokaždé déle.

## Které stránky se ptají na heslo

Zpočátku se každá stránka nastavení ptá na heslo, kromě stránky **Plán**. Chcete-li to změnit, otevřete **Nastavení** > **Přístup**, v části **Chráněné stránky** zrušte zaškrtnutí u dané stránky, zadejte instalatérské heslo a stiskněte **Uložit**. **Přístup**, **Elektroinstalace** a **Bezpečnost** se ptají vždy.

Například nechte **Solár** otevřený, aby mohl každý doma zapnout solární funkci a měnit její nastavení bez hesla. Volba režimu **Solár** na obrazovce **Nabíjení** heslo nikdy nevyžaduje.

**Každý může použít otevřenou stránku**: každé zařízení na vaší domácí Wi-Fi nebo na vlastní Wi-Fi nabíjecí stanice a kdokoli na internetu, pokud jste Novu zpřístupnili z internetu. Než stránku otevřete:

- **Omezení odběru**, **Solár**, **Měření**, **MQTT**: špatné hodnoty mohou omezení odběru zabránit v ochraně hlavního jističe.
- **Počítadlo energie**: kdokoli může součet natrvalo nastavit na nulu nebo změnit [kalibraci proudu](charger-settings.md#kalibrace-proudu), a špatné hodnoty mohou omezení odběru i kontrolu nadproudu zabránit v ochraně.
- **Síť**: někdo může připojit nabíjecí stanici k jiné síti. Zařízení, které v té síti má adresu vašeho brokeru MQTT, pak dostane heslo k brokeru.
- **Firmware**: kdokoli může [restartovat řídicí jednotku](charger-settings.md#restart-řídicí-jednotky) a lze nainstalovat jakýkoli firmware. Ten může změnit všechno, včetně elektrických limitů a bezpečnostních kontrol, přečíst vaše hesla k Wi-Fi a MQTT a zůstat nainstalovaný, i když stránku znovu zabezpečíte.
- **Vlastní Wi-Fi nabíjecí stanice se počítá také.** Sama se spustí, když se ztratí domácí Wi-Fi, a každý může najít její výrobní heslo `openevse`. Nejdřív ho změňte na **Síť**.

Obnovení továrního nastavení ze stránky se vždy ptá na heslo.

Elektroměr nebo domácí automatizace, která posílá hodnoty přes HTTP, nepotřebuje heslo, jen [token](home-meter.md#token), vytvořený v **Nastavení** > **Přístup**.

## Aktualizace firmware

Firmware je samotná Nova. Nejsnazší je nechat [nabíjecí stanici, aby si ho stáhla](user-guide.md#aktualizace-novy) (**Aktualizace online**). Chcete-li ho poslat sami (**Ruční aktualizace**), potřebujete **soubor aktualizace** pro Wi-Fi desku vaší nabíjecí stanice. Zveřejněné verze jsou na [stránce Releases](https://github.com/KipK/openevse-nova/releases) projektu: vezměte `nova-esp32-vX.Y.Z.bin`, kde `vX.Y.Z` je verze. Je to stejný soubor pro každou desku. Soubory s `usb` v názvu nejsou pro tuto stránku určeny. **Instalujte jen soubory Novy z důvěryhodného zdroje.** Nova soubor kontroluje, ale podpis vydavatele neověřuje. Jiný firmware může váš maximální proud ignorovat.

1. Pokud se auto nabíjí, stiskněte **Pozastavit**.
2. Otevřete **Nastavení** > **Firmware**. Je-li stránka chráněná, odemkněte ji.
3. V části **Ruční aktualizace** vyberte soubor v poli **Obraz firmware**.
4. Stiskněte **Zkontrolovat instalaci**. V otevřeném okně zadejte znovu instalatérské heslo, je-li stránka chráněná, a potom stiskněte **Nainstalovat firmware**.
5. Počkejte, až se Nova restartuje. Nevypínejte napájení.

Vaše nastavení se zachovají. Pokud se nová verze nespustí správně, nabíjecí stanice se vrátí k předchozí a ukáže **Aktualizace selhala. Běží předchozí verze.**

Chcete-li vrátit původní firmware nabíjecí stanice, podívejte se na [Návrat k původnímu firmware](switch-to-nova.md#návrat-k-původnímu-firmware).

## Uložení a obnovení nastavení

V **Nastavení** > **Firmware**, **Soubor nastavení**, můžete uložit nastavení do souboru v telefonu nebo počítači, například před výměnou Wi-Fi desky.

**V souboru je**: plán, omezení odběru, solár, měření, vozidlo, kontrolka, text na displeji, volby probuzení a váš proudový limit. **V něm není**: hesla, token, síť, broker MQTT, karty, stránky otevřené bez hesla, nastavení řídicí jednotky, součet energie a historie. Soubor si přesto nechte pro sebe: popisuje váš domov.

**Uložení**: stiskněte **Stáhnout nastavení**.

**Obnovení**:

1. Na nové desce nejdřív proveďte [první nastavení](#první-nastavení), se stejným maximálním proudem, fázemi a napětím. Pokud jste změnili napětí, restartujte Novu. Používáte-li MQTT, nastavte i broker.
2. Na obrazovce **Nabíjení** zvolte **Vypnuto**.
3. V **Nastavení** > **Firmware** vyberte soubor. Zatím se nic nemění: stránka vypíše, co se změní, například `power_limit_w: 9000 → 6000`. Pokud se nic neliší, řekne to a tlačítko **Obnovit** tam není.
4. Přečtěte si seznam, hlavně omezení odběru a měření, a potom stiskněte **Obnovit**. Zůstaňte na stránce, dokud nenapíše, že nastavení jsou obnovena.
5. Posílá-li váš elektroměr hodnoty přes HTTP, vytvořte token v **Nastavení** > **Přístup** a předejte ho odesílateli. Podívejte se do **Nastavení** > **Měření**: hodnoty musí přicházet a být správné. Používáte-li [přijatý limit výkonu](home-meter.md#přijatý-limit-výkonu), pošlete ho znovu: do té doby platí jen váš vlastní limit. **Použitý limit výkonu** v části **Omezení odběru** ho ukazuje.
6. Na obrazovce **Nabíjení** zvolte režim znovu.

**Přeruší-li se obnovení v polovině**, stránka řekne, u kterého nastavení. Co se odeslalo dřív, zůstane, zbytek zůstane, jak byl. Zkontrolujte, že je nabíjecí stanice pořád ve **Vypnuto**, opravte, co říká zpráva, a potom soubor vyberte znovu: odešle se jen to, co chybí.

## Začít znovu

Pokud znáte heslo, **Obnovit tovární nastavení** na stránce **Firmware** pod **Restart a obnovení** smaže každé nastavení, heslo, kartu, součet energie a [historii](user-guide.md#historie). Budete vyzváni k heslu a k zadání `factory-reset`. Přidané jazyky zůstanou. Potom znovu proveďte [první nastavení](#první-nastavení). Pokud obrazovka **Nabíjení** potom ukáže pozastavení, klepněte na **Pokračovat**.

## Ztracené instalatérské heslo

Ze stránky ho nelze přečíst ani změnit a otevřené stránky nepomohou: **Přístup** stále žádá heslo. Musíte nabíjecí stanici smazat [tlačítkem na její Wi-Fi desce](#tlačítko-wi-fi-desky) a potom znovu provést [první nastavení](#první-nastavení). Všechna nastavení se ztratí.

Stejné tlačítko pomůže, když Nova hlásí, že přihlašovací údaje instalatéra nelze přečíst. Pokud ale Nova ukazuje také **Úložiště je jen pro čtení**, kvůli tomu nabíjecí stanici neotevírejte: tlačítko nic nesmaže. V tom případě, nebo když tlačítko nefunguje, se Wi-Fi deska musí připojit k počítači přes USB, vymazat a [Nova znovu nainstalovat](install-usb.md).

## Tlačítko Wi-Fi desky

Wi-Fi deska má vlastní malé tlačítko, často označené `BOOT` nebo `GPIO0`. Není to tlačítko na přední straně nabíjecí stanice.

> **Nebezpečí: síťové napětí.** Toto tlačítko je uvnitř nabíjecí stanice, kterou je třeba otevřít: nechte to kvalifikovanému elektrikáři. Funguje jen s nabíjecí stanicí pod napětím, takže živé části jsou na dosah.

Barevná kontrolka desky bliká, aby vás provedla. Pokud [Nova píše na displej nabíjecí stanice](user-guide.md#displej-nabíjecí-stanice), řekne také, co dělat.

### Zapnutí vlastní Wi-Fi nabíjecí stanice

Například jste změnili router a nabíjecí stanice už není ve vaší síti.

1. Držte tlačítko asi 3 sekundy: kontrolka dá **jedno bliknutí** každé 2 sekundy.
2. Pusťte ho. Síť `nova-` se objeví během několika sekund a zůstane 5 minut. Domácí Wi-Fi může na chvíli vypadnout.
3. Připojte se k ní, otevřete `http://192.168.4.1` a potom **Nastavení** > **Síť**.

Nic se nesmaže a hesla zůstanou stejná. Během těchto 5 minut může každý v okolí, kdo zná heslo této Wi-Fi, používat [otevřené stránky](#které-stránky-se-ptají-na-heslo).

### Smazání všeho

Tím se natrvalo smaže každé nastavení, heslo, karta, součet energie a historie. Nabíjecí stanice k tomu heslo nepotřebuje. Funguje to i na desce vyjmuté z nabíjecí stanice, napájené bez řídicí jednotky.

1. Odpojte auto.
2. Držte tlačítko asi 12 sekund, dokud kontrolka nedá **dvě bliknutí** každé 2 sekundy, a pusťte ho. Zatím se nic nesmazalo.
3. Kontrolka dá **tři bliknutí**. Do 10 sekund podržte tlačítko znovu 3 sekundy a pak ho pusťte. Chcete-li to zrušit, nedělejte nic.
4. Tlačítka se znovu nedotýkejte, dokud se nabíjecí stanice nerestartuje.
5. Proveďte [první nastavení](#první-nastavení) **hned**: dokud ho neprovedete, má Wi-Fi nabíjecí stanice výrobní heslo `openevse` a kdokoli v okolí si může zvolit instalatérské heslo.
6. Pokud obrazovka **Nabíjení** potom ukáže pozastavení, klepněte na **Pokračovat** před prvním nabíjením.

Pokud se nabíjecí stanice po 2 minutách nerestartovala, vypněte ji a zapněte jističem. Pokud potom žádá první nastavení, byla smazána. Pokud ne, smazání odmítla: bylo připojené auto, ukazovala se závada, běžela aktualizace, úložiště bylo jen pro čtení, nebo řídicí jednotka nabíjecí stanice neodpověděla. Může být potom v režimu **Vypnuto**: zvolte režim znovu a začněte znovu bez auta. Pokud stále odmítá, zbývá jen výše popsaná metoda přes USB.

## Když něco nefunguje

| Co vidíte | Pravděpodobná příčina | Co dělat |
|---|---|---|
| Síť Wi-Fi `nova-` je zpět | Nabíjecí stanice nemůže déle než minutu dosáhnout domácí Wi-Fi | Zkontrolujte router. Chcete-li změnit síť, připojte se k `nova-`, otevřete `http://192.168.4.1` a potom **Nastavení** > **Síť** |
| Nabíjecí stanice není ve vaší síti a `nova-` tam není | Nabíjecí stanice je v jiné síti, nebo ji nelze najít | Zapněte její vlastní Wi-Fi [tlačítkem na Wi-Fi desce](#zapnutí-vlastní-wi-fi-nabíjecí-stanice) |
| Jen chyba s `origin_rejected` | Používáte název, který Nova nezná | Otevřete Novu s IP adresou, potom přidejte název v **Nastavení** > **Síť** > **Další názvy hostitele** a restartujte |
| **Nastavení instalatéra nelze přečíst** | Uložená nastavení jsou poškozená | Znovu nastavte maximální proud okruhu |

Pro každodenní potíže viz [průvodce řešením potíží](troubleshooting.md).

## Nastavení

![Obrazovka Nastavení](../images/en/settings.png)

| Na obrazovce Nastavení | Co tam najdete | Ptá se na heslo |
|---|---|---|
| **Stav nabíjecí stanice** | celková energie, teplota, [stav nabíjecí stanice](troubleshooting.md#diagnostika-nabíjecí-stanice), síť, verze, varování | ne |
| **Předvolby** (na samotné obrazovce) | **Jazyk** ([přidat nebo odebrat](user-guide.md#volba-jazyka)) a **Motiv**: **Automaticky**, **Světlý** nebo **Tmavý** | ne |
| **Nabíjení** > **Plán** | [nabíjení v hodiny, které si zvolíte](scheduled-charging.md) | ne, zpočátku |
| **Nabíjení** > **Solár** | [nabíjení z přebytku solárních panelů](solar-charging.md) | ano, zpočátku |
| **Nabíjení** > **Omezení odběru** | [ochrana hlavního jističe](load-shedding.md) | ano, zpočátku |
| **Nabíjení** > **Vozidlo** | [baterie a dojezd vašeho auta](vehicle.md) | ano, zpočátku |
| **Připojení** > **Síť** | domácí Wi-Fi, heslo přístupového bodu, název nabíjecí stanice (**Název hostitele**), **Časový server**; **Další názvy hostitele** | ano, zpočátku; vždy u dalších názvů |
| **Připojení** > **MQTT** a **Měření** | [elektroměr vašeho domova](home-meter.md) | ano, zpočátku |
| **Nabíjecí stanice** > **Elektroinstalace** | [tři maximální proudy, úroveň napětí, detekce kabelu](charger-settings.md), **Počet fází**, **Napětí na fázi** (230 V v Evropě, 240 V v USA) | vždy |
| **Nabíjecí stanice** > **Bezpečnost** | [bezpečnostní kontroly a počítadla závad nabíjecí stanice](charger-settings.md#bezpečnost) | vždy |
| **Nabíjecí stanice** > **Počítadlo energie** | celková energie; **Importovat celkový stav řídicí jednotky** převezme, co nabíjecí stanice počítala dřív; **Vynulovat počítadlo** ho natrvalo nastaví na nulu; [kalibrace proudu](charger-settings.md#kalibrace-proudu) | ano, zpočátku |
| **Nabíjecí stanice** > **Kontrolka a displej** | [jas kontrolky nabíjecí stanice](user-guide.md#kontrolka-na-nabíjecí-stanici) a jeho nastavení v klidu, [text na displeji](user-guide.md#displej-nabíjecí-stanice) a [jeho typ](charger-settings.md#typ-displeje) | ano, zpočátku |
| **Nabíjecí stanice** > **Firmware** | verze, [aktualizace](#aktualizace-firmware), [restart řídicí jednotky](charger-settings.md#restart-řídicí-jednotky), **Restartovat Novu**, **Obnovit tovární nastavení**, [soubor nastavení](#uložení-a-obnovení-nastavení) (vždy se ptá na heslo) | ano, zpočátku |
| **Nabíjecí stanice** > **Přístup** | instalatérské heslo, [které stránky se na něj ptají](#které-stránky-se-ptají-na-heslo) | vždy |

Napětí, názvy a časový server se použijí po restartu: **Restartovat Novu** je na stejné stránce.

**Vývojář** není k používání nabíjecí stanice potřeba. Heslo je [instalatérské heslo](#instalatérské-heslo).
