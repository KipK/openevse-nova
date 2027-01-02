[English](../en/charger-settings.md) · [Všechny návody](README.md)

# Nastavení řídicí jednotky

**Řídicí jednotka** je část nabíjecí stanice, která řídí nabíjení a bezpečnostní kontroly; Nova ji ovládá. Tento návod vysvětluje její nastavení. Je určen pro instalatéra, nebo pro toho, kdo zná instalatérské heslo.

[Maximální proudy](#tři-maximální-proudy) · [Napětí](#úroveň-napětí) · [Kabel](#detekce-kabelu) · [Bezpečnost](#bezpečnost) · [Kalibrace](#kalibrace-proudu) · [Restart](#restart-řídicí-jednotky)

Každé nastavení se uloží samo a stránka pak ukáže hodnotu, kterou přečetla z nabíjecí stanice. Před změnou nastavení řídicí jednotky odpojte auto: dokud je připojené, jsou nastavení zešedlá. **Na této nabíjecí stanici není k dispozici**, nebo **Tato nabíjecí stanice toto nastavení změnit nemůže.**: vaše nabíjecí stanice ho nenabízí.

## Tři maximální proudy

Najdete je v **Nastavení** > **Elektroinstalace**: první v **Nastavení Novy**, další dva v **Nastavení řídicí jednotky (modul EVSE)**. Příklad: okruh 20 A a nabíjecí stanice 32 A.

| Nastavení | Co chrání | V příkladu |
|---|---|---|
| **Maximální proud okruhu** | kabeláž a jistič: Nova nikdy nevyžádá víc. Měňte ho, když se změní okruh | 20 |
| **Maximum řídicí jednotky** | okruh neustále, i když Nova nabíjecí stanici neovládá, například hned po restartu | 20 nebo méně |
| **Hardwarové maximum** | samotnou nabíjecí stanici | 32 |

- Posuvník maximálního proudu okruhu se zastaví na hardwarovém maximu: nabíjecí stanice nedá víc. Posuvník řídicí jednotky se zastaví na nižším z obou. Chcete-li maximum řídicí jednotky zvýšit, zvyšte nejdřív maximum okruhu, pokud to kabeláž a jistič dovolí.
- Maximum řídicí jednotky nenastavujte výš, než je maximum okruhu. Nastavíte-li ho níž, bude nabíjení omezovat i ono. Nastavíte-li ho výš, stránka vás upozorní.
- Hardwarové maximum je jmenovitý údaj vytištěný na nabíjecí stanici, **ne údaj okruhu**. Lze ho nastavit **jen jednou** a jen tehdy, pokud nikdy nebylo nastaveno: jinak stránka ukáže hodnotu, ale nedovolí ji změnit. **Uložit** funguje jen tehdy, když jste posuvníkem pohnuli, i kdybyste ho vrátili na stejnou hodnotu. Příliš nízká hodnota se už nedá nikdy opravit.

## Úroveň napětí

**120 V**, nebo **208–240 V** (v Evropě běžné). Chcete-li ho změnit, nejdřív na obrazovce **Nabíjení** zvolte režim **Vypnuto**. Potom před opuštěním režimu **Vypnuto** zkontrolujte maximum řídicí jednotky.

## Detekce kabelu

Nabíjecí stanice pak přečte, kolik proudu nabíjecí kabel unese.

- **Zapněte ji** u zásuvky, do které se dá zapojit vyjímatelný kabel.
- **Nechte ji vypnutou**, pokud je kabel pevně připojen k nabíjecí stanici: ta může odmítnout nabíjet se závadou **Nenalezena jmenovitá hodnota kabelu**. Pak auto odpojte a detekci vypněte.

Pokud kabel unese méně než ostatní limity, obrazovka **Nabíjení** ukáže **Kabel omezuje nabíjení na …**. Vždy platí nejnižší limit ([hlášení](troubleshooting.md#proč-je-nabíjení-omezeno-nebo-pozastaveno)).

## Bezpečnost

**Nastavení** > **Bezpečnost** vždy žádá heslo. Nechte zapnutou každou kontrolu. **Kontrola, která pořád selhává, je důvod zavolat elektrikáře, ne ji vypnout.**

| Kontrola | Co dělá | Bez ní |
|---|---|---|
| **Test proudového chrániče** | ověřuje, že ochrana nabíjecí stanice proti svodovému proudu funguje | tato ochrana se už nekontroluje |
| **Kontrola diody** | ověřuje, že na konci kabelu je skutečné vozidlo | nabíjecí stanice to už neověřuje |
| **Kontrola větrání** | odmítne nabíjet vozidlo, které žádá větraný prostor | nabíjí i takové |
| **Kontrola uzemnění** | kontroluje uzemnění | nabíjecí stanice může nabíjet bez uzemnění |
| **Kontrola zaseknutého relé** | kontroluje, že se vnitřní spínač nabíjecí stanice otevře | zástrčka může zůstat pod napětím i bez vozidla a nic vás neupozorní |
| **Kontrola teploty** | sníží nebo zastaví nabíjení, když je nabíjecí stanice příliš horká | už to nedělá |
| **Kontrola nadproudu** | zastaví vozidlo, které odebírá víc, než je povoleno | už se nezastaví |
| **Zámek při startu** | po restartu nabíjecí stanice počká na Novu, než začne nabíjet | nabíjecí stanice může začít nabíjet sama, i v režimu **Vypnuto** nebo pozastavená, na své maximum, dokud Nova nepřevezme řízení |

Chcete-li kontrolu vypnout, přečtěte si zobrazenou větu a potom stiskněte **Vypnout**. Nabíjecí stanice pak ukáže varování **Jedna ochrana je vypnutá**, kromě Testu proudového chrániče. Chcete-li vypnout **Zámek při startu**, stránka vás možná nejdřív požádá o zvolení režimu **Vypnuto**.

- **Test proudového chrániče**: vypněte ho jen tehdy, když okruh má vlastní proudový chránič. Potom před dalším nabíjením [restartujte řídicí jednotku](#restart-řídicí-jednotky).
- **Zaseknuté relé**: je-li relé zaseknuté, může být zástrčka právě teď pod napětím. Vypněte okruh jističem a nechte relé zkontrolovat.
- **Teplota a nadproud**: u některých řídicích jednotek jsou tyto dvě kontroly jedno nastavení. Vypnutí nebo zapnutí jedné pak udělá totéž s druhou a stránka ukáže obě. Pokud se kontrola nadproudu znovu nezapne, zapněte nejdřív kontrolu teploty.
- Pokud nabíjecí stanice i po vypnutí kontroly hlásí závadu, stránka vás požádá, abyste řídicí jednotku restartovali.

**Počítadla závad**: číslo, které roste, znamená problém, zavolejte elektrikáře ([co počítají](troubleshooting.md#diagnostika-nabíjecí-stanice)). **Vynulovat** vymaže i vlastní součet energie řídicí jednotky; součet Novy zůstane zachován.

## Kalibrace proudu

V **Nastavení** > **Počítadlo energie**. Počítaná energie, omezení odběru i kontrola nadproudu se na toto měření spoléhají: měňte ho, jen když klešťový ampérmetr ukáže rozdíl.

- **Koeficient měřítka**: čím vyšší, tím větší naměřený proud.
- **Posun (mA)**: pevná korekce v miliampérech, odečítaná od naměřeného proudu. Většinou nechte hodnotu, která je ukázána.

Klešťový ampérmetr měří jeden vodič v rozvaděči nebo skříni: nechte to elektrikáři.

1. **Zapište si obě zobrazené hodnoty**, například 220 a 0.
2. Spusťte nabíjení. Porovnejte **Naměřený proud** (obrazovka Nabíjení, **Detaily**) s klešťovým ampérmetrem: například Nova 15 A, ampérmetr 16 A.
3. Odpojte auto. Tady Nova měří příliš nízko: koeficient trochu zvyšte, například na 230. Pokud Nova měří příliš vysoko, snižte ho. Stiskněte **Uložit**.
4. Znovu zapojte auto, porovnejte znovu a upravujte, dokud se obě hodnoty neshodují.

**Chcete-li se vrátit**, zadejte hodnoty, které jste si zapsali, a uložte. Některé starší řídicí jednotky ukládají záporný posun chybně: hodnota zobrazená po uložení pak není ta, kterou jste zadali. Zadejte jako posun 0 a uložte.

## Typ displeje

V **Nastavení** > **Kontrolka a displej**, **Typ displeje**: zvolte **Barevný** nebo **Monochromatický**, podle displeje vaší nabíjecí stanice.

## Restart řídicí jednotky

V **Nastavení** > **Firmware** stiskněte **Restartovat řídicí jednotku** a potom **Potvrdit restart**. Počítejte až 25 sekund.

Hodí se po neúspěšném testu proudového chrániče nebo po vypnutí kontroly. Nova se nerestartuje, nemění žádné nastavení a nic neopravuje: pokud příčina trvá, závada se vrátí. Pozastavené nabíjení zůstane pozastavené.

| Hlášení | Co dělat |
|---|---|
| **Nejdřív pozastavte nabíjení.** | Stiskněte **Pozastavit** na obrazovce Nabíjení |
| **Nejdřív odpojte vozidlo.** | Odpojte ho. Při závadě zaseknutého relé vypněte okruh jističem, než se dotknete zástrčky |
| **Počkejte minutu a zkuste to znovu.** | Počkejte |
| **Vypněte okruh jističem a nechte relé zkontrolovat.** | Udělejte to, bez dalších pokusů |
| **Vypněte a znovu zapněte nabíjecí stanici jističem.** | Udělejte to. Tím se zruší pozastavení |
| **Odpověď se ztratila.** | Restart mohl proběhnout. Před dalším pokusem se podívejte na obrazovku Nabíjení |
| **Hlásí závadu: …** | Řídicí jednotka se restartovala, ale závada trvá: viz [řešení potíží](troubleshooting.md#když-něco-nefunguje) |
