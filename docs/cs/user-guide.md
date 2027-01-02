[English](../en/user-guide.md) · [Všechny návody](README.md)

# Nabíjení vašeho auta

## Jak znovu najít nabíjecí stanici

1. Připojte telefon nebo počítač k domácí Wi-Fi.
2. V prohlížeči otevřete adresu zobrazenou během [prvního nastavení](installation.md), například `http://nova-a1b2c3.local`.
3. Přidejte stránku do záložek, nebo [nainstalujte Novu do telefonu](https-access.md).

Pokud název `.local` nefunguje, najděte IP adresu nabíjecí stanice v seznamu zařízení vašeho routeru. Otevřete tuto adresu, například `http://192.168.1.50`.

## Nabíjení auta

Připojte auto a na obrazovce **Nabíjení** vyberte **Normální**. Nabíjení se spustí samo, jakmile to podmínky dovolí, pokud jste se nerozhodli [spouštět každé nabíjení sami](#každé-nabíjení-spouštět-sami). Pokud jste nabíjení dříve pozastavili, klepněte na **Pokračovat**.

Zkontrolujte, že se ukáže **Nabíjí se**. Pokud obrazovka žádá kartu, podívejte se na [Nabíjení kartou](badges.md). Pokud auto čeká nebo se nabíjí pomalu, otevřete **Detaily** nebo zkontrolujte [průvodce řešením potíží](troubleshooting.md).

## Režimy nabíjení

| Chci… | Režim |
|---|---|
| Nabít co nejdříve | **Normální** |
| Využít přebytek solární energie | [**Solár**](solar-charging.md) |
| Nabíjet v určité časy | [**Plán**](scheduled-charging.md) |
| Nechat nabíjení vypnuté i po výpadku napájení | **Vypnuto** |

**Solár** a **Plán** se zobrazí, jakmile je zapnete. Odjíždíte brzy? V obou režimech použijte [**Boost**](scheduled-charging.md#potřebuji-auto-hned). Chcete-li ukončit **Vypnuto**, zvolte **Normální**.

## Pozastavení a pokračování

Klepněte na **Pozastavit** a až budete připraveni, klepněte na **Pokračovat**. Krátké stisknutí tlačítka nabíjecí stanice udělá totéž, pokud není režim **Vypnuto**. Přepnutí na **Solár** nebo **Plán** pozastavení také ukončí.

Nabíjecí stanice po pozastavení počká nejméně 30 sekund. Nechcete-li, aby se nabíjení znovu spustilo, klepněte během odpočítávání **Pokračuje za** na **Zůstat pozastaveno**.

**Restart nebo výpadek napájení pozastavení zruší.** Nabíjení se pak může znovu spustit samo, nebo bude čekat na **Pokračovat**. Chcete-li, aby zůstalo zastavené, zvolte **Vypnuto**.

## Každé nabíjení spouštět sami

Chcete raději, aby auto čekalo, dokud k nabíjení sami nedáte pokyn? Otevřete **Nastavení** > **Vozidlo** (instalatérské heslo), zaškrtněte **Ruční spuštění** a potom stiskněte **Uložit** těsně pod ním. Zpočátku je to vypnuté.

Příklad: připojíte auto v 18:00. Obrazovka říká **Pro nabíjení stiskněte Spustit.** Klepnete na **Spustit** a auto se nabíjí, dokud ho neodpojíte. Příště zase počká.

- Můžete také zapnout **Charge enabled** v [Home Assistant](home-assistant.md#přijímat-příkazy), nebo krátce stisknout tlačítko nabíjecí stanice u stanic, kde toto tlačítko nabíjení pozastavuje. Pokud se nabíjení hned znovu zastaví, použijte stránku.
- **Ruční spuštění** platí jen v režimu **Normální**. **Solár**, **Plán** a **Boost** nečekají na **Spustit**. Auto, které čeká jen na slunce nebo na čas nabíjení, počká na **Spustit**, pokud pak zvolíte **Normální**.
- Do odpojení stačí jedno **Spustit**. **Po výpadku napájení pokračuje nabíjení, které už bylo spuštěno, samo.** Auto, které ještě spuštěno nebylo, čeká dál.
- Pokud nabíjení drží [omezení odběru](load-shedding.md), můžete přesto stisknout **Spustit**: nabíjení začne, až bude místo.
- Pokud nabíjecí stanice auto nevidí, například hned po výpadku napájení, **Spustit** platí jednu minutu. Pokud se obrazovka znovu zeptá, stiskněte ho znovu.
- Zapnutí této volby neukončí probíhající nabíjení.
- Tam, kde je [karta vyžadována](badges.md), je startem karta.
- **Nebrání ostatním v nabíjení**: kdokoli na vaší Wi-Fi může stisknout **Spustit**.

## Nastavení limitu nabíjení

Chcete-li nabíjení zpomalit, otevřete **Limit nabíjení** (na počítači vpravo).

1. Zvolte **Trvalý** nebo **Dočasný**.
2. Nastavte proud mezi 6 A a maximem instalatéra.
3. U dočasného limitu zvolte dobu od 5 minut do 24 hodin.
4. Klepněte na **Použít limit**.

Dočasný limit potřebuje [hodiny nabíjecí stanice](scheduled-charging.md#čas-a-časové-pásmo). Když čas vyprší nebo klepnete na **Zrušit limit**, znovu platí trvalý limit.

## Ukončení tohoto nabíjení po čase nebo energii

Chcete-li například jen tentokrát nabít 10 kWh nebo nabíjet dvě hodiny, postupujte podle těchto kroků.

1. Otevřete **Limit nabíjení** > **Toto nabíjení**.
2. Zvolte **Energie** (1 až 200 kWh) nebo **Doba** (5 minut až 24 hodin).
3. Nastavte hodnotu a klepněte na **Použít limit**.

Počítání začne hned, nebo až příště připojíte auto, pokud je auto odpojené. Pozastavení se nepočítají. Auto může přestat dřív.

Když dosáhnete limitu, počkejte 30 sekund, než klepnete na **Pokračovat bez limitu**. Odpojení limit obvykle zruší. [Co se stane po výpadku napájení?](troubleshooting.md#limity-nabíjení-a-výpadky-napájení)

Pokud Nova dostává hodnoty vašeho auta, můžete zvolit také **Baterie** nebo **Dojezd**, například pro zastavení na 80 %: viz [Stav baterie vašeho auta](vehicle.md).

Kdokoli na vaší Wi-Fi může nabíjení spustit nebo zastavit (pokud ke spuštění není [vyžadována karta](badges.md)) a také tento limit změnit. Na tento limit se nikdy nespoléhejte z hlediska elektrické bezpečnosti.

## Obrazovka Nabíjení

![Obrazovka Nabíjení: výkon v zeleném bloku vyplněném stavem baterie auta, povolené maximum, baterie, energie, čas, režim a tlačítko Pozastavit](../images/en/charging.png)

Nahoře na obrazovce je napsáno, co se děje, například **Vozidlo není připojeno**, **Vozidlo připojeno**, **Nabíjí se** nebo **Nabíjení pozastaveno**. V ostatních případech informuje o autě štítek **Připojeno** nebo **Odpojeno**.

Během nabíjení se tento blok plní jako ukazatel: stavem baterie vašeho auta, nebo jinak tím, co už spotřeboval limit nabíjení. Čárkovaná čára označuje stav baterie, při kterém nabíjení skončí. Bez obojího je blok jednobarevný.

| Na obrazovce | Co to znamená |
|---|---|
| **kW** a **A** | jak rychle se auto nabíjí a jaký proud odebírá |
| **Povolené maximum** | nejvyšší proud, který smí auto právě teď odebírat |
| **Zvolený limit** | limit, který jste zvolili |
| **Baterie** nebo **Dojezd** | hodnota vašeho auta, pokud ji [Nova dostává](vehicle.md) |
| **Dodaná energie** | energie dodaná od připojení auta |
| **Doba nabíjení** | čas strávený nabíjením od připojení auta |

**Detaily** ukazují všechny limity a to, co brání nabíjení. Šedá hodnota je stará. Řídicí jednotka udává jmenovitý proud odpojitelného kabelu jen tehdy, když je nižší než její vlastní maximum; jinak Nova ukáže například **32 A nebo více**.

## Kontrolka na nabíjecí stanici

Některé nabíjecí stanice mají na Wi-Fi desce barevnou kontrolku, jiné ji nemají. Barva ukazuje, co nabíjecí stanice dělá.

| Barva | Význam |
|---|---|
| **Zelená** | žádné auto není připojeno |
| **Žlutá** | auto připojeno, nenabíjí se |
| **Tyrkysová** (modrozelená) | nabíjí se |
| **Fialová** | pozastaveno, **Vypnuto**, nebo čeká na váš souhlas: karta, **Spustit**, plán. S autem i bez auta |
| **Červená** | závada: viz [řešení potíží](troubleshooting.md#když-něco-nefunguje) |
| **Bílá** | stav zatím neznámý, například hned po zapnutí, nebo ztracené spojení uvnitř nabíjecí stanice |

- **Svítí trvale**: nabíjecí stanice je ve vaší domácí Wi-Fi.
- **Pomalu bliká**: běží vlastní Wi-Fi nabíjecí stanice, například při nastavení.
- **Rychle bliká**: nabíjecí stanice se připojuje k domácí Wi-Fi.
- **Jedno, dvě nebo tři bliknutí** každé 2 sekundy: někdo používá [tlačítko Wi-Fi desky](installation.md#tlačítko-wi-fi-desky).
- Závada je vždy trvale červená.

Po zapnutí kontrolka střídavě ukáže červenou, zelenou a modrou: je to test.

Když se nic nemění, kontrolka odpočívá: po 1 minutě se ztlumí, pokud jste nezvolili jinak. Změna, varování, závada nebo připojení či odpojení auta ji znovu rozsvítí; během závady červená svítí stále. Krátké stisknutí tlačítka nabíjecí stanice ji může také probudit, **ale zároveň nabíjení pozastaví nebo obnoví** (kromě režimu **Vypnuto**).

Jas a dobu do odpočinku změníte v **Nastavení** > **Kontrolka a displej**. Ptá se na [instalatérské heslo](installation.md#instalatérské-heslo), pokud stránka heslo nevyžaduje.

**Kontrolka není bezpečnostní signál.** Barva nikdy neříká, že se kabelu nebo zástrčky lze bezpečně dotknout.

## Displej nabíjecí stanice

Pokud má vaše nabíjecí stanice dvouřádkový displej, Nova na něj může psát v angličtině, francouzštině, španělštině, němčině, češtině, nizozemštině, italštině, portugalštině nebo maďarštině, bez diakritiky. Nic se nestahuje. Displej neumí zobrazit čínštinu, japonštinu ani korejštinu. Vyžaduje řídicí jednotku verze 8.2.3 nebo novější: viz **Firmware řídicí jednotky** v **Nastavení** > **Stav nabíjecí stanice**.

Otevřete **Nastavení** > **Kontrolka a displej**, pod **Text na displeji** zvolte jazyk, například angličtinu, a potom stiskněte **Uložit** těsně pod ním. Jazyk vaší stránky je v seznamu první, pokud ho displej umí zobrazit. Tato volba je jen pro displej. Volba **Samotná nabíjecí stanice** vrátí displej nabíjecí stanici.

První řádek říká, co nabíjecí stanice dělá, a proud. Druhý postupně ukazuje energii tohoto nabíjení, příští naplánovaný začátek nebo konec a adresu stránky Novy. Například během nabíjení:

    Charging  15.8 A
    Session 12.4 kWh

- Displej přebírá barvu kontrolky, bez blikání. Po době do odpočinku zhasne, ale během nabíjení zůstane svítit. Aby svítil pořád, odškrtněte **Vypnout displej v klidu**.
- **Závadu vždy ukazuje samotná nabíjecí stanice**, ať zvolíte cokoli.
- Pokud Nova přestane pracovat nebo ztratí spojení s nabíjecí stanicí, poslední text a barva mohou na displeji zůstat. Pak se na ně nespoléhejte; vypnutí a zapnutí nabíjecí stanice jejím jističem je smaže.

S vlastním textem nabíjecí stanice se pozastavení s připojeným autem na displeji ukáže bíle, zatímco kontrolka je fialová.

## Energie

Obrazovka **Nabíjení** ukazuje energii a dobu nabíjení od připojení auta. Údaje zůstávají i po odpojení, dokud se nepřipojí další auto.

Celkový údaj od spuštění počítadla najdete v **Nastavení** > **Stav nabíjecí stanice**, pod **Celková energie**.

Energie je odhad. Vaše auto může ukázat o něco méně kvůli ztrátám při nabíjení.

Chcete-li změnit motiv, otevřete [Nastavení](installation.md#nastavení).

## Historie

Karta **Historie** vypisuje posledních 50 nabíjení, od nejnovějšího: kdy jste auto připojili, dodanou energii a dobu nabíjení bez pozastavení. Nabíjení se objeví, když auto odpojíte. Například:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

Čtvrtého května 2027 v 1:30 ráno jste auto připojili; auto odebralo 12,4 kWh za 2 hodiny a 5 minut nabíjení.

![Karta Historie: jeden řádek na nabíjení, s datem, energií a časem](../images/en/history.png)

- **Nabíjení pod 0,1 kWh se neukládají**, aby vadná zástrčka, která se připojuje a odpojuje, nezaplnila seznam.
- **Neznámé datum**: Nova se nikdy nedozvěděla čas před koncem nabíjení, například proto, že se router po výpadku napájení nezapnul. Nabíjení probíhající během aktualizace, která přinesla **Historii**, také nemá datum.
- **Po výpadku napájení** se ztratí nejvýše posledních 5 minut počítání. Nabíjení, které skončilo těsně před výpadkem, může v seznamu chybět nebo ukazovat o trochu méně energie.
- **Kdokoli ve vaší domácí síti může seznam číst** bez hesla.
- **Seznam smaže jen obnovení továrního nastavení.** Vynulování počítadla energie ho nesmaže.

## Volba jazyka

Stránka je v angličtině. Můžete přidat francouzštinu, španělštinu, němčinu, češtinu, nizozemštinu, italštinu, portugalštinu, maďarštinu, čínštinu (zjednodušenou), japonštinu nebo korejštinu.

**Z horní části stránky.** Pokud je váš telefon v některém z těchto jazyků a nabíjecí stanice ho ještě nemá, nahoře se objeví dvě tlačítka, například **Français** a **English**. Stiskněte **Français**: nabíjecí stanice stáhne francouzštinu a potom se stránka změní. Chcete-li zůstat v angličtině, stiskněte **English**: tlačítka se na tomto prohlížeči znovu neobjeví.

**Z Nastavení.** Otevřete **Nastavení** a zvolte pod **Jazyk**. Chcete-li jazyk odebrat, stiskněte těsně pod tím tlačítko **Odebrat** s jeho názvem, například **Odebrat: Deutsch**.

- Pro celý dům stačí jedno stažení. Každý telefon nebo počítač si drží vlastní volbu.
- Má-li Wi-Fi deska 4 MB paměti, nabíjecí stanice si ponechá **tři** přidané jazyky. Pro čtvrtý nejdřív jeden odeberte. Se 16 MB si ponechá **všechny**.
- Heslo není potřeba: kdokoli na vaší Wi-Fi může jazyk přidat nebo odebrat.
- Nabíjecí stanice potřebuje internet a čas, který bere z internetu. Bez internetu zůstane zatím v angličtině.
- **Když je zapnuté MQTT**, přidejte jazyk mezi dvěma nabíjeními, ne během nabíjení. MQTT se zastaví nejvýše na 30 sekund a potom se samo vrátí.
- Vaše jazyky se po aktualizaci zachovají. První stránka otevřená v daném jazyce ho aktualizuje, když neběží nabíjení. Do té doby jsou nové texty v angličtině.

**Byla vaše stránka ve francouzštině a teď je v angličtině?** Dřívější vývojová verze měla francouzštinu zabudovanou. Stiskněte jednou **Français** nahoře.

Okna nápovědy pod „?“ a tyto návody existují ve všech těchto jazycích. Obrázky ukazují stránku v angličtině. Potíže? Viz [Jazyk nedorazil](troubleshooting.md#jazyk-nedorazil).

## Aktualizace Novy

Nabíjecí stanice si může sama stáhnout zveřejněnou verzi Novy: to je **Aktualizace online**. Nabíjecí stanice i váš telefon nebo počítač potřebují internet. (**Ruční aktualizace** hned pod ní na stránce slouží k tomu, když chcete [soubor odeslat sami](installation.md#aktualizace-firmware).)

1. Otevřete **Nastavení** > **Firmware** a pokud se zeptá, odemkněte stránku.
2. V části **Aktualizace online**, v **Verze**, ponechte zobrazený kanál, nebo [zvolte jiný](#který-kanál).
3. Klepněte na **Vyhledat aktualizace**. Stránka ukáže **Verze** s odkazem **Co je nového**, nebo napíše **V tomto kanálu není jiná verze.**
4. Klepněte na **Nainstalovat** (tlačítko ukazuje verzi). Okno vás požádá o potvrzení, znovu s instalatérským heslem, pokud stránka heslo nevyžaduje.

Stažení trvá několik minut. **Nabíjení během aktualizace čeká**, proto ji naplánujte, když auto počkat může. Pokud se auto nabíjí, nejdřív stiskněte **Pozastavit**.

Stránku můžete zavřít: nabíjecí stanice pokračuje sama. Otevřete ji znovu a uvidíte průběh. Na konci se nabíjecí stanice restartuje a pod **Běžící verze** ukáže novou verzi. Vaše nastavení se zachovají a pokud se nová verze nespustí správně, vrátí se předchozí.

### Který kanál?

| Kanál | Co dostanete | Pro koho |
|---|---|---|
| **Stabilní** | Hotové verze, například `v1.2.0` | Všechny. **Když si nejste jistí, zvolte tento** |
| **Beta** | Další verze dříve, než je hotová, například `v1.3.0-beta.2` | Chcete ji vyzkoušet jako první a hlásit problémy |
| **Vývojová** | Nejnovější změny, pojmenované 7 znaky, například `1a2b3c4`. Může se měnit každý den | Například pomáháte vyzkoušet opravu |

Beta a Vývojová jsou **zkušební verze**, na skutečné nabíjecí stanici vyzkoušené jen málo, nebo vůbec ne: stránka to říká. Vývojová verze nemusela projít ani všemi automatickými testy. Kanál může být zatím prázdný: stránka pak napíše **V tomto kanálu není jiná verze.**

Stránka si vaši volbu nepamatuje: začíná na kanálu verze, která běží. Po instalaci stabilní verze je zase na **Stabilní**, takže pro další betu znovu zvolte **Beta**.

### Před instalací starší verze

Stránka napíše **Tato verze může být starší**, když nepozná, že je verze novější. U vývojové verze to platí vždy.

1. **Nejdřív si stáhněte nastavení**: **Nastavení** > **Firmware**, **Soubor nastavení**, [Stáhnout nastavení](installation.md#uložení-a-obnovení-nastavení). Starší verze tento soubor může odmítnout, takže ho s jistotou použijete až po návratu na novější verzi.
2. Po instalaci **zkontrolujte své limity a ochrany**. Starší verze bez upozornění ignoruje nastavení, která nezná.
3. **Pokud Nova zůstane v režimu Vypnuto nebo nepřijme vaše heslo**, vypněte a znovu zapněte nabíjecí stanici jejím jističem: vrátí se novější verze. Vrátí se se svým vlastním režimem, například **Normální**, a může začít nabíjet. Aby zůstala zastavená, stiskněte znovu **Vypnuto**, než nabíjecí stanici vypnete, nebo odpojte auto. Pokud se novější verze nevrátí, nainstalujte ji znovu přes tuto stránku nabíjecí stanice. K tomu nikdy nepoužívejte [tlačítko Wi-Fi desky](installation.md#tlačítko-wi-fi-desky): smaže vaše nastavení.

**Bez internetu nebo s pomalým připojením?** Použijte **Ruční aktualizaci**: soubor s aktualizací můžete odeslat i z telefonu nebo počítače. Zveřejněné verze jsou na [stránce Releases](https://github.com/KipK/openevse-nova/releases) projektu. Například soubor stáhněte doma a potom ho odešlete přes vlastní Wi-Fi nabíjecí stanice.

## Když něco nefunguje

[Najděte své hlášení a co dělat dál](troubleshooting.md).
