[English](../en/troubleshooting.md) · [Všechny návody](README.md)

# Řešení potíží

Na obrazovce **Nabíjení** klepněte na varování nebo otevřete **Detaily** a uvidíte, co nabíjení brzdí.

- [Stránka se neotevře nebo nabíjecí stanice ukazuje závadu](#když-něco-nefunguje)
- [Nabíjení zpomaluje nebo se pozastavuje](#proč-je-nabíjení-omezeno-nebo-pozastaveno)
- [Nabíjecí stanice je horká](#nabíjecí-stanice-je-horká) nebo [je vypnutá bezpečnostní kontrola](#diagnostika-nabíjecí-stanice)
- [Hodnoty odeslané přes HTTP jsou odmítnuty nebo chybí](#hodnoty-odeslané-přes-http)
- [Aktualizace nefunguje](#aktualizace-nefunguje)
- [Jazyk nedorazil](#jazyk-nedorazil)
- [Auto čeká na slunce](solar-charging.md#zprávy-na-obrazovce-nabíjení) nebo [na naplánovaný čas](scheduled-charging.md#čas-a-časové-pásmo)
- [Nabíjecí stanice čeká na hodnoty z elektroměru](load-shedding.md#když-něco-vypadá-špatně)
- [Další auto se nenabíjí](#limity-nabíjení-a-výpadky-napájení)
- [Chybí údaj o baterii mého auta nebo se nabíjení nezastaví](vehicle.md#když-limit-nezastaví-nebo-zastaví-pozdě)
- [Zapomněli jste instalatérské heslo](installation.md#ztracené-instalatérské-heslo)

## Když něco nefunguje

| Co vidíte | Pravděpodobná příčina | Co dělat |
|---|---|---|
| Stránka se neotevře | Telefon je v jiné síti, nebo se změnila IP adresa nabíjecí stanice | Připojte se k domácí Wi-Fi. Její IP adresu najdete v seznamu zařízení vašeho routeru. Zkontrolujte, že nabíjecí stanice má napájení |
| **Spojení s nabíjecí stanicí přerušeno. Obnovuji…** | Wi-Fi je slabá, nebo je nabíjecí stanice vypnutá | Přibližte se k routeru a zkontrolujte napájení |
| **Nabíjecí stanice odmítla živé spojení.** | Je otevřeno příliš mnoho stránek nebo zařízení | Zavřete ostatní stránky |
| **Nabíjení vypnuto** | Režim je **Vypnuto** | Stiskněte **Přepnout zpět na Normální** |
| **Pozastaveno. Pro nabíjení stiskněte Pokračovat.** | Někdo nabíjení pozastavil, nebo byla nabíjecí stanice už zastavená, když Nova restartovala | Stiskněte **Pokračovat** |
| **Pro nabíjení stiskněte Spustit.** | Zvolili jste [spouštět každé nabíjení sami](user-guide.md#každé-nabíjení-spouštět-sami) | Stiskněte **Spustit**. Žádné tlačítko? Zkontrolujte, že je auto připojené |
| Nabíjení nezačne podle plánu | Auto mohlo během čekání usnout | Zkontrolujte [hodiny nabíjecí stanice a naplánované dny](scheduled-charging.md). Pokud jsou oboje správně, zkontrolujte, zda auto nespí |
| **Nejdřív nastavte hodiny nabíjecí stanice.** | Nabíjecí stanice nezná čas | Zkontrolujte, že se vaše Wi-Fi dostává na internet |
| **Řídicí jednotka nereaguje** | Obě části nabíjecí stanice spolu již nekomunikují | Na minutu vypněte jistič nabíjecí stanice a potom ho znovu zapněte. Tím se zruší pozastavení. Pokud problém trvá, zavolejte svého instalatéra |
| **Závada nabíjecí stanice** | Nabíjecí stanice zjistila elektrický problém | Viz níže |

**Závada nabíjecí stanice.** Otevřete **Detaily** a zapište si název a kód závady. Vypněte jistič nabíjecí stanice a potom odpojte auto. Poškozeného kabelu se nedotýkejte. Pokud nic nevypadá spáleně, jistič jednou zapněte. Vrátí-li se závada, nechte ho vypnutý a zavolejte elektrikáře.

Se vším ostatním (jiná Wi-Fi síť, ztracené heslo, aktualizace) se podívejte do [průvodce nastavením](installation.md).

## Hodnoty odeslané přes HTTP

Nabíjecí stanice odpoví na každou zprávu. `{"accepted":true}` znamená, že hodnoty přijala. Jinak:

| Odpověď | Co dělat |
|---|---|
| `401` | Token je špatný, nahrazený nebo zrušený. Zkontrolujte řádek `Bearer`, nebo [vytvořte nový token](home-meter.md#token) |
| `403` | Použijte IP adresu nabíjecí stanice v adrese odesílatele |
| `409` `inputs_changed` | Nastavení byla uložena, zatímco zpráva přicházela. Pošlete ji znovu s čerstvou hodnotou |
| `400` | Zpráva není prostý seznam polí a čísel: žádná jednotka, žádné uvozovky kolem čísla, žádný časový údaj |
| `422` s názvem pole | Tato hodnota není na stránce nastavena na **HTTP**, je mimo rozsah (například mA místo A), nebo je dojezd v té druhé jednotce (km místo mil nebo naopak) |
| `503` | Nabíjecí stanice je zaneprázdněná, například během resetu. Další zpráva už projde |

**Řádek říká „Odesílatel neposlal žádnou hodnotu“:** odesílatel poslal `null`. Podívejte se na jeho senzor. **„Od odesílatele zatím nic nepřišlo.“**: od posledního spuštění nebo uložení nepřišlo nic. Vyzkoušejte to [příkladem `curl`](home-meter.md#posílání-hodnot-přes-http).

## Proč je nabíjení omezeno nebo pozastaveno?

Vždy rozhoduje nejnižší limit. Zpráva na obrazovce Nabíjení ho pojmenuje.

| Zpráva | Co znamená |
|---|---|
| **Zastaveno po …, jak bylo nastaveno.** | Je dosažen [limit tohoto nabíjení](user-guide.md#ukončení-tohoto-nabíjení-po-čase-nebo-energii) |
| **Zastaveno na …, jak bylo nastaveno.** | Je dosažena [úroveň baterie nebo dojezd, které jste zvolili](vehicle.md#zastavení-při-stavu-baterie-nebo-dojezdu) |
| **Čeká na novou hodnotu z auta.** | [Nova zastaví při příští nové hodnotě auta](vehicle.md#když-limit-nezastaví-nebo-zastaví-pozdě) |
| **Maximum určuje váš limit.** | Tento limit jste zvolili. Zvyšte ho, pokud chcete |
| **Limit instalace** | Maximum nastavené instalatérem |
| **Kabel omezuje nabíjení** | Váš nabíjecí kabel nezvládne víc: [detekce kabelu](charger-settings.md#detekce-kabelu) |
| **Nabíjecí stanice je horká: proud snížen na …** | [Nabíjecí stanice se chrání před teplem](#nabíjecí-stanice-je-horká) |
| **Limit řídicí jednotky** | [Maximum řídicí jednotky](charger-settings.md#tři-maximální-proudy) |
| **Limit komunikace s řídicí jednotkou** | Bezpečnostní limit, když Nova ztratí spojení s řídicí jednotkou |
| **Přiložte kartu pro nabíjení.** | Nabíjecí stanice [žádá kartu](badges.md) |
| Zpráva o **slunci** | Režim **Solár**: viz [Solární nabíjení](solar-charging.md#zprávy-na-obrazovce-nabíjení) |
| Zpráva o **plánu**, čase nebo **cíli** | Režim **Plán**: viz [Nabíjení podle plánu](scheduled-charging.md) |
| Zpráva o vašem **domě** nebo **elektroměru** | [Omezení odběru](load-shedding.md) chrání váš hlavní jistič |
| **Závada nabíjecí stanice** | Nabíjecí stanice se z bezpečnostních důvodů zastavila. Viz [tabulku výše](#když-něco-nefunguje) |

Štítek **upozornění** nahoře na obrazovce Nabíjení znamená, že něco vyžaduje vaši pozornost. Stiskněte ho a přečtěte si více.

## Aktualizace nefunguje

Otevřete **Nastavení** > **Firmware**. Běžící verze se změní, jen pokud aktualizace uspěla.

| Co stránka říká | Co dělat |
|---|---|
| **Vyhledání se nezdařilo** | Zkontrolujte, že telefon nebo počítač má internet. Nebo pošlete soubor s aktualizací |
| **Nabíjecí stanice se nedostane na GitHub, nebo je připojení příliš pomalé** | Zkontrolujte, že váš router má internet a že Wi-Fi dobře dosáhne na nabíjecí stanici. Nebo pošlete soubor s aktualizací |
| **Tato verze ještě není připravená** | Počkejte deset minut a zkontrolujte znovu |
| **Probíhá nabíjení** | Klepněte na **Pozastavit** na obrazovce **Nabíjení**, potom zkuste znovu |
| **Žádná aktualizace neprobíhá** | Požadavek nedorazil do nabíjecí stanice. Zkuste to znovu |
| **Aktualizace se nedokončila** nebo **Stahování selhalo** | Zkuste to později, nebo pošlete soubor s aktualizací |

[Jak aktualizovat](user-guide.md#aktualizace-novy) · [Odeslání souboru](installation.md#aktualizace-firmware)

## Jazyk nedorazil

[Jak fungují jazyky](user-guide.md#volba-jazyka)

| Co vidíte | Co dělat |
|---|---|
| Žádné tlačítko jazyka nahoře | Tlačítka se ukážou jen tehdy, když je nabíjecí stanice ve vaší domácí Wi-Fi a její vlastní síť `nova-` je vypnutá. Pokud jste někdy stiskli **English**, zvolte jazyk v **Nastavení** > **Jazyk** |
| **Nabíjecí stanice se nedostane na internet.** | Zkontrolujte, že váš router má internet. Hned po spuštění nabíjecí stanice počkejte minutu. Bez internetu zůstane v angličtině |
| **Zkuste to znovu po nabíjení.** | MQTT je zapnuté a auto se nabíjí. Počkejte do konce, nebo klepněte na **Pozastavit** a jazyk zvolte znovu |
| **Nejprve odeberte některý jazyk.** | Wi-Fi deska se 4 MB paměti drží tři jazyky. Jeden odeberte v **Nastavení** |
| **Příliš mnoho pokusů. Zkuste to později.** | Počkejte až hodinu |
| **Nabíjecí stanice je zaneprázdněná. Zkuste to znovu.** nebo **Stahování selhalo.** | Počkejte několik minut, a pokud běží aktualizace, i na její konec. Potom zkuste znovu |
| Některé texty jsou po aktualizaci v angličtině | Otevřete stránku, když neběží nabíjení a nabíjecí stanice má internet |

## Nabíjecí stanice je horká

Nad zhruba 65 °C uvnitř nabíjecí stanice sama snižuje proud, v případě potřeby až na 6 A. Nabíjení pokračuje, ale pomaleji. Normální proud se vrátí, jakmile vychladne na zhruba 60 °C. Pokud se zahřeje ještě víc, nabíjení se zastaví se závadou.

- Na plném slunci nebo v uzavřené skříňce ji zastiňte a zajistěte větrání.
- Nižší [limit proudu](user-guide.md#nastavení-limitu-nabíjení) také snižuje teplo.
- Pokud se to stane v chladném počasí, nebo pokud cítíte pach spáleniny nebo vidíte stopu na kabelu či zástrčce, vypněte jistič a zavolejte elektrikáře. Uvolněný vodič se zahřívá.

## Diagnostika nabíjecí stanice

**Nastavení** > **Stav nabíjecí stanice** ukazuje **Diagnostika nabíjecí stanice**: kolik závad nabíjecí stanice od výroby napočítala a které bezpečnostní kontroly jsou zapnuté.

| Počítadlo | Co počítá |
|---|---|
| **Zjištěné úniky proudu** | Elektřina unikla jinudy než přes auto a nabíjecí stanice přerušila napájení |
| **Závady uzemnění** | Nabíjecí stanice nenašla uzemnění domu |
| **Závady zaseknutého relé** | Spínač uvnitř nabíjecí stanice se neotevřel, když měl |

Tato počítadla sama od sebe nikdy neklesají a zastaví se zhruba na 250. Staré číslo samo o sobě není problém: u některých nabíjecích stanic obyčejný výpadek napájení přidá chybějící uzemnění. Sledujte, zda číslo **roste**. Pokud ano, zavolejte elektrikáře. U zaseknutého relé nejdřív vypněte jistič.

**Bezpečnostní kontrola je vypnutá.** Jedna z ochran nabíjecí stanice byla v jejím nastavení vypnuta. Zeptejte se instalatéra, proč, a nechte ji znovu zapnout ([co dělá každá kontrola](charger-settings.md#bezpečnost)). Samotest GFCI může být vypnutý bez upozornění: není potřeba, když okruh už má vlastní GFCI.

**Nehlášeno** znamená, že nabíjecí stanice tuto kontrolu nemá, nebo že to Nova nemůže zjistit.

## Limity nabíjení a výpadky napájení

**Chcete-li pokračovat v nabíjení**, počkejte 30 sekund a potom klepněte na **Pokračovat bez limitu**, nebo krátce stiskněte tlačítko nabíjecí stanice. Můžete také nastavit nový limit. Nabíjení pak pokračuje, pokud jste ho nepozastavili.

Odpojení nebo volba **Limit nabíjení** > **Toto nabíjení** > **Zrušit limit** limit zruší. Zrušení dosaženého limitu může nabíjení znovu spustit. **Pokračovat**, **Boost** nebo ukončení režimu **Vypnuto** také zruší dosažený limit.

Po pozastavení, změně režimu nebo závadě zůstává limit aktivní, dokud ho nedosáhnete.

**Po výpadku napájení nebo restartu**

- Limit zůstává. Dosažený limit se hned uloží a nabíjení zůstane zastaveno.
- Limit, který ještě nebyl dosažen, může znovu započítat až 5 minut nabíjení: auto pak dostane o něco víc.
- Limit nastavený nebo zrušený posledních 30 sekund před výpadkem se může ztratit, nebo se vrátit.
- Pokud jste během výpadku vyměnili auto, nabíjecí stanice to ne vždy pozná.

**Když se další auto nenabíjí.** Obvykle stačí odpojit. Po výpadku napájení nebo restartu nabíjecí stanice nemusela zaznamenat odjezd auta, například když je v ní samotné nastaven časovač zpoždění. Stiskněte **Pokračovat bez limitu** nebo **Pokračovat**.

## Plánování po výpadku napájení

Nabíjení může cíl překročit až o pět minut nabíjení. Pokud jste během výpadku vyměnili auto a nabíjení zůstalo zadržené, Nova může pořád počítat energii z předchozího auta. Před zvýšením cíle nebo spuštěním **Boostu** cíl zkontrolujte.
