[English](../en/load-shedding.md) · [Všechny návody](README.md)

# Proč se nabíjení doma zpomaluje?

Zpomalí se nabíjení, když zapnete troubu? To je **omezení odběru**. Když je zapnuté, Nova upravuje nabíjení podle toho, kolik výkonu domácnost právě spotřebovává, aby zůstala v limitu vaší přípojky.

Pokud zbývá příliš málo výkonu, nabíjení se pozastaví. **Nemusíte ho znovu spouštět.** Jakmile bude dost volného výkonu, může auto obnovit nabíjení zhruba za 30 sekund.

Omezení odběru reaguje s prodlevou. **Nenahrazuje váš hlavní jistič.**

[Pochopit zprávu elektroměru](#když-něco-vypadá-špatně) · [Nastavení omezení odběru](#rychlé-nastavení)

## Příklad

Jedna fáze, smlouva 6 kVA (limit 6000, 230 V, nabíjecí stanice 32 A).

| Dům bez auta | Auto dostane |
|---|---|
| spotřebuje 1 200 W | 20 A |
| plus trouba (2 000 W) | 12 A |
| plus konvice (2 000 W) | pozastavení: zbývá méně než 6 A |
| konvice se vypne | 12 A |

---

## Nastavení omezení odběru pro instalatéry

### Rychlé nastavení

Dodržte kroky v tomto pořadí. Pokud omezení odběru uložíte dřív, než přijdou hodnoty elektroměru, nabíjení se pozastaví nebo klesne na 6 A, dokud nepřijdou. Tyto stránky žádají instalatérské heslo, pokud jste je [neponechali otevřené](installation.md#které-stránky-se-ptají-na-heslo).

1. [Připojte elektroměr](home-meter.md), přes MQTT nebo [přes HTTP](home-meter.md#posílání-hodnot-přes-http). Zapněte konvici o výkonu 2 000 W a zkontrolujte, že **Výkon sítě** stoupne zhruba o 2 000 W. Bez solárních panelů byste `Dům posílá` vidět neměli. Pokud některá kontrola selže, nechte nastavení zkontrolovat, než budete pokračovat.
2. **Zkontrolujte limity nabíjecí stanice.** V **Nastavení** > **Elektroinstalace** zkontrolujte **Maximální proud okruhu** a **Počet fází**, potom stiskněte **Uložit**. Popisují nabíjecí stanici, ne dům: musí odpovídat tomu, co nainstaloval elektrikář. Nova omezení odběru před tím uložit nemůže. Pokud Nova hlásí, že uložené limity nemůže přečíst, nastavte znovu maximální proud, zkontrolujte počet fází a zaškrtněte **Potvrzuji počet fází.** a **Potvrzuji uvedení do provozu.**
3. Otevřete **Nastavení** > **Omezení odběru** a zapněte **Zapnout omezení odběru**.
4. Vyplňte **Limit výkonu (W nebo VA)** výkonem vaší smlouvy s elektřinou:

   | Vaše smlouva | Typ |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova k tomu nepřidává vlastní rezervu. Chcete-li ji, napište nižší číslo.

5. **Tři fáze?** Pokud váš elektroměr udává proud každé fáze, vyplňte také **Limit proudu na fázi (A)**: jedna fáze může být přetížena, zatímco celkem to vypadá v pořádku.
6. Stiskněte **Uložit**. Ostatní nastavení nechte, jak jsou.

S jednou fází a smlouvou 9 kVA jste napsali jedno číslo: 9000.

![Stránka omezení odběru s limitem výkonu 9000](../images/en/load-shedding.png)

### Když elektroměr přestane posílat

Nova ve výchozím nastavení čeká 90 sekund, potom udělá to, co jste zvolili v **Když přestanou přicházet hodnoty z elektroměru**:

- **Pozastavit nabíjení**: bezpečná volba a obvyklá.
- **Nabíjet na 6 A**: zhruba 1 400 W na jedné fázi, nebo 4 100 W na třech fázích. Nova už nevidí váš dům. Zvolte ji jen tehdy, když dům a auto dohromady nikdy nemohou při tomto výkonu překročit váš limit. Pokud poslední hodnoty nenechaly místo pro auto, nabíjení zůstane pozastavené. Po restartu ale Nova ty hodnoty zapomněla: auto může nabíjet na 6 A, i když dům spotřebovává příliš mnoho.

Když elektroměr zase funguje, nabíjení se samo vrátí do normálu.

### Ostatní nastavení

**Limit proudu na fázi (A).** U jedné fáze a elektroměru, který udává výkon, ho nechte prázdný. Vyplňte ho, když:

- máte jednu fázi a elektroměr udává ampéry, ale ne výkon. Příklad: hlavní jistič 45 A, napište `45`;
- máte tři fáze. Příklad: hlavní jistič 3 × 25 A, napište `25`.

Použijte **hlavní jistič** domu, ne jistič nabíjecí stanice. Označení jako 15/45 je rozsah: podívejte se, na kolik je jistič nastaven. Pokud je vaše smlouva nižší než jistič, napište ampéry smlouvy (9 kVA na jedné fázi: 45. 12 kVA na třech fázích: 20).

Počítá všechno na fázi, včetně auta. Potřebuje proud každé fáze, kterou nabíjecí stanice používá, v **Měření**. Jsou-li nastaveny oba limity, platí přísnější z nich. Pokud váš elektroměr posílá ampéry pozdě, používejte jen limit výkonu ([jak to zkontrolovat](home-meter.md#opožděné-hodnoty)).

**Hodnota elektroměru je po této době příliš stará (sekundy).** Zhruba trojnásobek času mezi dvěma hodnotami elektroměru: `90`, pokud posílá hodnotu každých 30 sekund. Delší hodnota způsobí, že Nova zastavený elektroměr zaznamená později.

**Čekání před zvýšením proudu (sekundy).** Nechte `60`. Nova zrychlí, až když výkon zůstane volný tak dlouho. Kratší čekání může dostat dům nad limit. Nikdy nezpožďuje snížení proudu.

**Limit, který se během dne mění.** Vaše domácí automatizace může snížit limit výkonu, například ve špičce: viz [Přijatý limit výkonu](home-meter.md#přijatý-limit-výkonu). Přes MQTT ho posílejte jako uchovaný; přes HTTP jednou při každé změně. Po restartu nebo uložení nastavení platí váš nastavený limit, dokud nepřijde znovu.

**W nebo VA.** Některé elektroměry udávají VA místo W. Nova počítá 1 VA jako 1 W. Nic nepřevádějte.

### Signál překročení limitu

Volitelné. Některé elektroměry posílají výkon pozdě, ale mohou hned říct, že je překročen sjednaný výkon. S takovým signálem typu zapnuto/vypnuto Nova zpomalí dřív. Nastavení: viz [Pošlete signál překročení limitu](home-meter.md#posílání-signálu-překročení-limitu).

Signál může jen snížit proud. **Nenahrazuje elektroměr**: limit výkonu a hodnoty elektroměru jsou pořád potřeba. **Nezaručuje ani to, že vám jistič přívodu nevypne.**

Zatímco je signál zapnutý:

- Hodnota elektroměru nad limitem sníží proud o správnou míru, jako obvykle.
- Pokud žádná nepřijde během **Prodleva před 6 A** (15 sekund), nabíjení klesne na 6 A.
- Pokud nějaká přijde, prodleva se spustí znovu, jednou. Je-li signál na konci prodlevy pořád zapnutý, nabíjení klesne na 6 A.
- Na 6 A nabíjení pokračuje, dokud elektroměr posílá čerstvé hodnoty v rámci limitu. Je-li signál i po další stejně dlouhé prodlevě stále zapnutý a žádná čerstvá hodnota není, nabíjení se pozastaví až do vypnutí signálu, i kdyby se elektroměr hned vrátil.
- Proud nikdy nestoupá.

Jakmile je signál vypnutý, platí obvyklá pravidla. Nabíjení, které signál dřív pozastavil, čeká na **Čekání před zvýšením proudu** (60 sekund). Potom se znovu spustí na 6 A, zůstane tam aspoň stejně dlouho a teprve potom zrychlí.

Signál `ON` platí nejvýše 15 minut, pokud se znovu neodešle.

**Která prodleva?** Nechte 15 sekund. Příklad s autem s výkonem 7,4 kW:

| Auto je na 6 A nejpozději, s prodlevou | 15 sekund | 10 sekund |
|---|---|---|
| žádná hodnota elektroměru nad limitem | po 23 sekundách | po 18 sekundách |
| jedna přijde pozdě, sotva nad limitem | po 38 sekundách | po 28 sekundách |

Na smlouvě 6 kVA, která je už plně využita, může elektroměr odpojit přívod zhruba po 24 sekundách (vypočteno). Tam dá 10 sekund větší rezervu, za cenu několika zbytečných poklesů na 6 A.

**Stejný limit na obou místech.** Dejte Nově stejný **Limit výkonu**, jaký signál hlídá, obvykle vaši smlouvu. Pokud je limit Novy vyšší, překročení může pokračovat, zatímco auto nabíjí na 6 A.

### Když se Nova restartuje

Pokud Nova nabíjení pozastavila, pamatuje si to a nabíjení se obnoví samo, až bude místo. Platí to i po výpadku napájení.

Výpadek napájení ale zruší pozastavení, které jste udělali tlačítkem **Pozastavit**. Chcete-li nabíjecí stanici nechat zastavenou, zvolte režim **Vypnuto**.

Někdy si Nova není jistá, že nabíjení pozastavila sama. Pak ukáže `Pozastaveno. Pro nabíjení stiskněte Pokračovat.` a čeká na **Pokračovat**. Může se to stát, pokud jste před restartem stiskli **Pozastavit**, po dvou restartech těsně za sebou, nebo po neúspěšné aktualizaci.

### Jak rychle Nova reaguje

- **Snižování**: hned, při další hodnotě elektroměru. Když je zapnutý jeden spotřebič, do zhruba 15 až 45 sekund, podle toho, jak často elektroměr posílá. Několik změn těsně za sebou může trvat až asi 2 minuty.
- **Zrychlení**: zhruba 60 až 90 sekund poté, co se výkon uvolní, někdy déle.
- **Spuštění po pozastavení**: zhruba 30 sekund poté, co je zase místo.

Aby elektroměr fungoval dobře, musí posílat hodnotu v pevném intervalu, i když se nic nemění, a každá hodnota musí dorazit do Novy do 10 sekund. Nesmí posílat průměr za několik minut.

### Když něco vypadá špatně

Tyto zprávy se zobrazují na obrazovce **Nabíjení**. Ostatní, například `Pozastaveno. Pro nabíjení stiskněte Pokračovat.`, najdete v [uživatelské příručce](user-guide.md#if-something-is-wrong). Pokud jste zvolili **Nabíjet na 6 A**, mohou začínat `Nabíjení na 6 A:` nebo `Omezeno na 6 A:`.

| Co vidíte | Proč | Co dělat |
|---|---|---|
| `Pozastaveno: elektroměr neposlal nedávnou hodnotu. Pokračuje samo.` | Elektroměr je vypnutý, nebo posílá příliš zřídka | V části **Co Nova vidí** zkontrolujte stáří každé hodnoty. Žádná nová hodnota: zkontrolujte elektroměr. Hodnoty přicházejí pomalu: zvyšte **Hodnota elektroměru je po této době příliš stará (sekundy)** |
| `Pozastaveno: Nova čeká na druhé čtení elektroměru. Pokračuje samo.` | Nova se právě restartovala, nebo se uložila nastavení elektroměru | Počkejte až minutu a půl |
| `Pozastaveno: dům spotřebovává příliš mnoho. Pokračuje samo.` | Auto nemůže nabíjet pod 6 A | Něco vypněte, nebo počkejte |
| `Pozastaveno: signál překročení limitu. Pokračuje samo.`, nebo `Nabíjení na 6 A: signál překročení limitu.` | Elektroměr nebo domácí automatizace hlásí, že je překročen limit přípojky | Něco vypněte, nebo počkejte. Pokud to trvá, zkontrolujte hodnotu **Signál překročení limitu** v **Měření** |
| Nabíjení se často zastavuje a znovu spouští | Zbývá blízko 6 A | Dokud auto nabíjí, používejte méně spotřebičů |
| `Pozastaveno: hodnota elektroměru není nastavena.` nebo `není nastavena žádná hodnota z elektroměru` | Limit je nastaven, ale chybí jeho hodnota | Stránka **Omezení odběru** ukáže, který. Doplňte jeho topic v **Měření**, nebo tento limit vyprázdněte |
| `Pozastaveno: elektroměr poslal hodnotu, kterou Nova nepřečte. Pokračuje samo.` | Elektroměr poslal slovo jako „unavailable“, nebo nemožné číslo | Zkontrolujte elektroměr ve vaší domácí automatizaci |
| Dům chvíli překračuje limit | Hodnoty přicházejí pozdě, nebo je napětí špatné | Viz [Opožděné hodnoty](home-meter.md#opožděné-hodnoty) a [Napětí](home-meter.md#napětí) |
| **Nastavení MQTT nelze přečíst** | Uložená nastavení elektroměru jsou poškozená | [Zadejte je znovu](home-meter.md#pokud-se-nastavení-ztratila) |
| `Pozastaveno: nastavení omezení odběru se ztratilo.` | Uložená nastavení jsou poškozená | Zkontrolujte a uložte **Maximální proud okruhu**, potom znovu vyplňte **Omezení odběru** a uložte |
