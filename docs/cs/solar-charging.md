[English](../en/solar-charging.md) · [Všechny návody](README.md)

# Nabíjení solárním výkonem

Zapojte auto a na obrazovce **Nabíjení** zvolte **Solár**. Nova upraví nabíjení tak, aby využila výkon, který zbyde po pokrytí potřeb vaší domácnosti. Nevidíte **Solár**? Zkontrolujte [nastavení](#rychlé-nastavení).

## Proč auto čeká?

Nabíjení začne po zhruba jedné až dvou minutách stálého přebytku. Při obvyklém nastavení minimum 6 A vyžaduje zhruba **1 400 W na jedné fázi**, nebo **4 100 W na třech fázích**. Pokud domácí baterii dáte přednost, tato hranice vzroste.

I když klepnete na **Pokračovat**, auto čeká, až bude dost slunce.

## Budu odebírat ze sítě?

Možná ano. Když přejde oblak, Nova ve výchozím nastavení drží nabíjení na 6 A po dobu pěti minut. Rozdíl může dodat síť. Pokud oblačnost trvá, nabíjení se pozastaví a obnoví se samo, až bude dost volného výkonu.

Nastavení vám také může [povolit přídavný výkon ze sítě](#přijatelný-výkon-ze-sítě), i v noci.

## Odjíždíte brzy?

- Chcete-li nabíjet hned, klepněte na [**Boost**](scheduled-charging.md#potřebuji-auto-hned).
- Chcete-li doplnit přes noc, [naplánujte nabíjení v levném tarifu](scheduled-charging.md#slunce-přes-den-doplnění-v-noci).
- Aby nabíjení zůstalo vypnuté i po výpadku napájení, zvolte **Vypnuto**.

## Zprávy na obrazovce Nabíjení

![Obrazovka Nabíjení v režimu Solár: 2,5 kW, sleduje slunce až do 11 A](../images/en/solar.png)

| Co vidíte | Co to znamená |
|---|---|
| `Sleduje slunce: až …` | Auto nabíjí z přebytku |
| `Málo slunce: 6 A ještě …, pak pozastavení.` | Oblak |
| `Nenabíjí se. Spustí se samo, až bude dost slunce. Boost nabíjí hned.` | Čeká se. Chcete-li nabíjet hned, stiskněte **Boost**, nebo zvolte **Normální** |
| `Na 6 A, pozastavení za …` nebo `Nabíjení pozastaveno:` a za ním důvod | Nepřichází žádná použitelná hodnota. Zkontrolujte elektroměr nebo domácí automatizaci a **Nastavení** > **Měření** |
| `Solární nabíjení je vypnuto: zvolte Normální nebo Vypnuto.` | Nastavení **Solár** je vypnuté |

---

## Solární nastavení pro instalatéry

### Rychlé nastavení

Stránky nastavení žádají instalatérské heslo, pokud jste je [neponechali otevřené](installation.md#které-stránky-se-ptají-na-heslo).

1. [Připojte elektroměr k Nově](home-meter.md) přes MQTT nebo [přes HTTP](home-meter.md#posílání-hodnot-přes-http). Aby bylo možné sledovat přebytek, musí údaj ukazovat odběr i přetoky.
2. **Zkontrolujte limity nabíjecí stanice.** V **Nastavení** > **Elektroinstalace** zkontrolujte **Maximální proud okruhu** a **Počet fází**, potom stiskněte **Uložit**.
3. Otevřete **Nastavení** > **Solár** a zapněte **Zapnout solární nabíjení**.
4. Zvolte **Co Nova sleduje**: viz [Která volba pro váš domov](#která-volba-pro-váš-domov).
5. S domácí baterií nastavte **Domácí baterie**: viz [Domácí baterie](#domácí-baterie). Ostatní nastavení nechte, jak jsou, a stiskněte **Uložit**.
6. **Zkontrolujte směr.** Stránka ukazuje řádek, například `Právě teď: 1 200 W jde do sítě`. Porovnejte ho s elektroměrem.
7. **Zkontrolujte, že elektroměr vidí auto.** Zapojte auto a nabíjejte v režimu **Normální**. Při stálém slunci počkejte na novou hodnotu na stránce **Solár**: do sítě musí téct méně, nebo z ní musí téct více.
   - Pokud se pohybuje opačně, je špatné znaménko. Opravte ho tam, kde se hodnota posílá. U [automatizace Linky se solárními panely](home-meter.md#linky-se-solárními-panely) zaměňte v `payload` `apparent_power` a `injected_v_a`.
   - Pokud hodnota zůstává stejná, zkontrolujte, zda auto nenapájí domácí baterie. Jinak elektroměr možná nevidí spotřebu auta. Než použijete **Solár**, vyřešte to.
8. Na obrazovce **Nabíjení** zvolte režim **Solár**.

Při volbě **Solární výkon pro auto** není žádný údaj sítě. Zkontrolujte místo toho, že hodnota na stránce **Solár** odpovídá jejímu zdroji. Pokud ji vaše domácí automatizace počítá, nesmí hodnota klesnout jen proto, že se auto nabíjí.

### Která volba pro váš domov

Některé domovy posílají do sítě málo nebo nic: solární systém pak sníží výkon panelů. Nevíte-li to, zeptejte se svého instalatéra solárních panelů.

| Váš domov | **Co Nova sleduje** |
|---|---|
| Elektroměr ukazuje přebytek posílaný do sítě | **Výkon posílaný do sítě** (obvyklá volba) |
| Posíláte do sítě, ale elektroměr, který posílá do Novy, to neukazuje | **Solární výkon pro auto**, s výkonem vašich panelů. Nova neodečítá, co dům spotřebuje |
| Přetoky jsou omezeny na méně než 1 380 W (4 140 W na třech fázích) | **Výkon posílaný do sítě**, s dostatečným [přijatelným výkonem ze sítě](#přijatelný-výkon-ze-sítě), který vyplní rozdíl. Příklad na jedné fázi: přetoky omezeny na 1 000 W, přijmout 400 W. Ne při **Nejdřív baterie** |
| Do sítě se nikdy nic neposílá (nulový přetok), bez baterie | **Solární výkon pro auto**, [který spočítá vaše domácí automatizace](home-meter.md#nulový-přetok) |
| Nulový přetok s domácí baterií | Totéž. Odečtěte, co má baterie dostat přednostně |

Při **Nejdřív baterie** je limit přetoků příliš nízký už pod 1 580 W (4 340 W na třech fázích).

Při omezeném nebo nulovém přetoku neposílejte Nově výkon, který vyrábějí vaše panely: výkon panelů je snížený, takže tato hodnota neukazuje, co by mohly dát.

### Domácí baterie

Toto nastavení existuje jen s **Výkon posílaný do sítě**.

- **Žádná**: baterii nemáte.
- **Nejdřív baterie**: baterie se nabíjí dřív než auto. Nova k tomu nechá zhruba 200 W do sítě. Auto se spustí, když do sítě tečou zhruba 1 580 W (4 340 W na třech fázích). Údaj **Výkon baterie** je volitelný; s ním Nova reaguje rychleji, když baterie napájí dům.
- **Nejdřív auto**: výkon, který nabíjí baterii, se počítá pro auto. Nova potřebuje údaj **Výkon baterie**. Baterie může dodávat i [přijatelný výkon ze sítě](#přijatelný-výkon-ze-sítě).

Údaj baterie zašlete podle [Výkon baterie](home-meter.md#výkon-baterie).

**Ohřívač vody, který využívá přebytek** (regulátor přebytků): při **Nejdřív baterie** má přednost před autem, dokud voda nebude horká.

**Baterie stále nízko i za slunných dnů?** Zvolte **Vypnuto**, aby měla baterie čas se nabít.

**Elektroměr v VA**, například Linky: při **Nejdřív baterie** potřebuje Nova údaj sítě ve W, jinak se baterie může vybíjet do auta. Jako **Výkon sítě** pošlete údaj sítě systému baterie, pokud ho má (ve W). Pokud ne, podívejte se na [korekci pro Linky](home-meter.md#linky-se-solárními-panely). Bez baterie, nebo s **Nejdřív auto**, VA funguje beze změny.

### Přijatelný výkon ze sítě

**Přijatelný výkon ze sítě (W nebo VA)** je to, kolik jste ochotni ze sítě koupit, aby auto dosáhlo 6 A. Je 0, pokud ho nezměníte.

Nad 6 A zvyšuje nabíjecí proud jen přídavný solární výkon. Takto funguje přídavek 700 W na jedné fázi.

| Přebytek | Auto dostane |
|---|---|
| 500 W | nic: 500 + 700 W je méně, než 6 A potřebuje |
| 900 W | 6 A s doplněním ze sítě |
| 2 300 W | 10 A, jen ze slunce |

**Od 1 380 W přijatelných** (4 140 W na třech fázích) se auto nabíjí na 6 A bez jakéhokoli slunce, **i v noci**.

Chcete-li nabíjet na 16 A společně se sluncem a sítí, použijte režim **Normální** s [limitem nabíjení](user-guide.md#nastavení-limitu-nabíjení) na 16 A. Dostupný solární výkon se i nadále využije a zbytek dodá síť. Domácí baterie může také napájet auto a vybíjet se.

Toto nastavení se při **Nejdřív baterie** nepoužívá.

### Oblaka, zastavení a dny bez slunce

Když údaje elektroměru přestanou přicházet, Nova drží 6 A po níže uvedenou dobu a potom pozastaví. Omezení odběru může nabíjení pozastavit hned.

**Pokračovat v nabíjení, když slunce klesne (sekundy)** určuje, jak dlouho se nabíjí na 6 A: výchozích 300 (5 minut), 0 znamená vůbec. Při 300 se nabíjecí stanice zapne nejvýše desetkrát za hodinu. **Při 0 se může zapínat a vypínat až čtyřicetkrát za hodinu.** Při **Nejdřív auto** nechte 300: pod 240 může malý přebytek nabíjení zastavovat a znovu spouštět dokola. Některá auta po několika pauzách nabíjení vzdají: zvyšte hodnotu.

### Pozastavení, obnovení a zastavení

Přepnutí na **Solár** během nabíjení může proud hned snížit. Časovač přímo na nabíjecí stanici může také nabíjení zastavit, aniž by to Nova zaznamenala. [Pozastavení a obnovení](user-guide.md#pozastavení-a-pokračování)

Po vypnutí solárního nabíjení zkontrolujte na obrazovce **Nabíjení**, že se auto pořád nabíjí, nebo stiskněte **Pokračovat**: nabíjení, které právě začínalo, může zůstat pozastavené.

### Dobré vědět

- **Tři fáze**: k zahájení je potřeba přebytek zhruba 4 100 W, i pro auto, které se nabíjí na jedné fázi.
- **Některá auta potřebují k nabíjení víc než 6 A**. Například Renault Zoe potřebuje 8 až 10 A.
- **Omezení odběru** může být také zapnuté: platí nižší ze dvou limitů.
- **Dvě nabíjecí stanice na jednom elektroměru**: režim **Solár** používejte na jedné najednou, nebo nechte domácí automatizaci rozdělit přebytek pomocí **Solární výkon pro auto**.
- **Hodnota elektroměru je po této době příliš stará (sekundy)** je sdílená s omezením odběru. Delší hodnota způsobí, že omezení odběru zareaguje později, když elektroměr přestane posílat.
- **Elektroměr** má posílat své hodnoty v pevném intervalu. Průměr za jednu minutu je v pořádku. Průměr za dvě minuty nebo déle ne.
- **W nebo VA**: Nova počítá 1 VA jako 1 W. Máte-li elektroměr ve W, dávejte mu přednost.
