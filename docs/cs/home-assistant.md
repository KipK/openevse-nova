[English](../en/home-assistant.md) · [Všechny návody](README.md)

# Nova v Home Assistant

Home Assistant může ukazovat vaši nabíjecí stanici a ovládat ji, pokud to povolíte. Nic se nepřidá, dokud to nezapnete.

Tato stránka se týká zobrazení nabíjecí stanice v Home Assistant. Chcete-li jen posílat hodnoty elektroměru nebo auta bez MQTT, podívejte se na [Posílání hodnot přes HTTP](home-meter.md#posílání-hodnot-přes-http).

## Zapnutí

Potřebujete Home Assistant s integrací **MQTT** a Novu [připojenou ke stejnému brokeru](home-meter.md#připojení-k-brokeru).

1. V Nově otevřete s instalatérským heslem **Nastavení** > **MQTT**.
2. Zaškrtněte **Home Assistant** a stiskněte **Uložit**.
3. Do 30 sekund se v Home Assistant v části **Nastavení** > **Zařízení a služby** > **MQTT** objeví jedno nové zařízení. Nese název vaší nabíjecí stanice.

Chcete-li nabíjecí stanici ovládat z Home Assistant, zaškrtněte také **Přijímat příkazy**. **Kdokoli, kdo může publikovat na brokeru, pak může ovládat nabíjení.** Broker nechte ve vaší domácí síti, s heslem. Můžete také [zašifrovat spojení](home-meter.md#zašifrování-spojení).

Pokud máte zapnuté omezení odběru nebo solární nabíjení, přečtěte si [tohle](#před-změnou-volby), než uložíte.

## Kartička pro přehled

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) zobrazuje vaši nabíjecí stanici a ovládá ji z přehledu: stav, výkon, proudový limit, režim, Boost, limit nabíjení. Nabíjecí stanici vyberete vy, zbytek kartička najde sama.

<img src="../images/home-assistant-card.png" alt="Kartička: solární nabíjení na 2,5 kW, baterie na 64 % s limitem 80 %, posuvník proudu, režim, pozastavení a Boost" width="320">

K instalaci potřebujete Home Assistant 2026.11 nebo novější a účet správce.

1. V Home Assistant otevřete **Nastavení** > **Marketplace** > **Přidat z odkazu**.
2. Vložte `https://github.com/KipK/openevse-nova-card`, přidejte jej a potom nainstalujte **OpenEVSE Nova Card**.
3. Stránku znovu načtěte. Na svůj přehled přidejte kartičku **OpenEVSE Nova** a vyberte svou nabíjecí stanici.

Bez **Přijímat příkazy** kartička jen zobrazuje. Chcete-li si přečíst návod, nebo když se něco pokazí, podívejte se na [návod ke kartičce](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## Co se objeví

Názvy jsou anglicky, ať je v Home Assistant nastavena jakákoli řeč. Když nabíjecí stanice nemá napájení nebo síť, všechny se ukážou jako nedostupné.

- **Charge**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Limits and modes**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Se zapnutým solárním nabíjením**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Se zapnutým omezením odběru**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **S kterýmkoli z těchto dvou**: Grid power.
- **S [topicy vozidla](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, a dvě nastavení Session battery limit a Session range limit.
- **Když se vyžaduje [karta](badges.md)**: Badge access, Start without badge allowed. Nikdy jméno ani číslo karty.
- **Se zapnutým plánem**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Úseky se mění v Nově, ne v Home Assistant.

**Charge enabled** je vypnuto, když je nabíjení zastavené, dokud nezasáhnete: režim Vypnuto, pozastavení, zastavení něčím jiným, dosažený limit tohoto nabíjení, nebo auto [čekající na Spustit](user-guide.md#start-each-charge-yourself). Zůstává zapnuto, když Nova jen čeká, například na plán nebo na slunce.

**Current limit** je to, co jste zvolili. **Permitted current** je to, co Nova povoluje právě teď, a **Limited by** říká proč. **Current** je to, co auto skutečně odebírá.

**Total energy** lze přidat do přehledu Energie.

## Příklad: upozornění, když se nabíjení zastaví

Vytvořte novou automatizaci, otevřete ji jako YAML a vložte tento kód. Dvě ID entit nahraďte svými: na stránce zařízení klikněte na **Charging**, potom na ozubené kolo, a zkopírujte **ID entity**. Stejně postupujte u **Session energy**. Místo `notify.mobile_app_my_phone` napište svůj telefon.

```yaml
alias: Car stopped charging
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charging stopped: {{ states('sensor.nova_a1b2c3_session_energy') }} kWh added.
```

## Přijímat příkazy

Se zaškrtnutým **Přijímat příkazy** získáte také:

- **Charge enabled** se změní na spínač: vypnuto pozastaví, zapnuto obnoví. Pokud Nova odmítne obnovit, spínač zůstane vypnutý a **Command refused** řekne proč. Nepoužívejte automatizaci, která ho pořád zapíná: zrušila by dosažený limit tohoto nabíjení a nabíjení by se znovu spustilo. Pokud má nabíjecí stanice závadu, věřte **Status**, ne tomuto spínači. Pokud nabíjecí stanice vyžaduje kartu, nabíjí jen tehdy, když je povolen [start bez karty](badges.md#spuštění-bez-karty).
- Tlačítka: **Boost do odpojení**, **Zastavit Boost**, **Zrušit limit tohoto nabíjení**.
- **Temporary limit command**: proud v mA, mezera, doba v sekundách (1 minuta až 24 hodin). `8000 7200` znamená 8 A na 2 hodiny. `0` ho zruší. Hodiny nabíjecí stanice musí být nastavené. Toto pole může ukázat i poslední odeslaný příkaz, i když byl odmítnut: výsledek přečtěte v **Temporary limit** a **Temporary limit left**.
- **Command refused**: událost, která říká, proč příkaz nebyl použit.

Pět hodnot se stane nastavením, které můžete měnit: **Charging mode** (seznam), **Current limit** (od 6 A do maxima instalatéra), **Boost time**, **Session energy limit** a **Session time limit**. U posledních tří znamená `0`, že žádný není. Jinak použijte aspoň 15 minut pro Boost, 1 kWh pro energii a 5 minut pro čas. Je-li maximum instalatéra pod 6 A, **Current limit** nejde změnit.

S [topicy vozidla](vehicle.md) zastaví **Session battery limit** (%) a **Session range limit** (km nebo mi) nabíjení při dané hodnotě. `0` znamená žádný. Limit se odmítne, dokud Nova nemá hodnotu auta. Zaškrtnutí nebo odškrtnutí **Přijímat příkazy** nahradí i tyto dvě.

Limity Novy a instalatéra platí dál. Nastavení instalatéra těmito příkazy změnit nelze.

**Když zaškrtnete nebo odškrtnete Přijímat příkazy**, těchto pět hodnot a **Charge enabled** se nahradí novými entitami. Názvy, které jste jim dali, i automatizace, které je používají, se ztratí: automatizace potom zkontrolujte. Rozhodněte se proto včas.

### Dočasný limit se dvěma posuvníky

Vytvořte skript, otevřete ho v YAML a vložte tento kód. ID nahraďte ID své entity **Temporary limit command** a `16` svým maximem.

```yaml
alias: Nova temporary limit
fields:
  current:
    name: Current
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Duration
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Když ho spustíte, Home Assistant se zeptá na proud a dobu.

## Dobré návyky

- **Příkaz se může ztratit**, bez zprávy, například když se ukládá nastavení **MQTT**. Po důležitém příkazu zkontrolujte **Status**. Ve špatné síti může příkaz dorazit až o 45 sekund později.
- **[Přidání jazyka](user-guide.md#choose-your-language) zastaví MQTT** nejvýše na 30 sekund. Nabíjecí stanice se ukáže jako nedostupná a příkaz odeslaný v té době se ztratí.
- **Neposílejte stejný limit tohoto nabíjení pořád dokola.** Pokaždé se počítání začne od nuly, takže limit se nemusí nikdy dosáhnout.
- **Neměňte režim ani proudový limit pořád** (každých několik sekund nebo minut, celý den). Každá změna se může zapsat do paměti nabíjecí stanice, která se opotřebovává.
- **Je-li zastavení odmítnuto** (**Command refused** ukáže `busy` nebo `outcome_unknown`), zkontrolujte **Status**. Pokud se auto pořád nabíjí, pošlete příkaz znovu.
- Pokud posíláte příkazy sami, nikdy nenastavujte `retain`. Nova uchované příkazy ignoruje, ale s MQTT 3.1.1 se může starý vrátit jako nový, například když jsou propojeny dva brokery.

## Před změnou volby

Uložení nastavení **MQTT**, včetně těchto dvou políček, způsobí, že Nova zapomene hodnoty elektroměru a znovu se připojí. Se zapnutým omezením odběru se nabíjení pozastaví nebo klesne na 6 A, jak říkají vaše nastavení, dokud nepřijdou nové hodnoty. To může trvat přes minutu. Totéž se stane solárnímu nabíjení. Zvolte chvíli, kdy to nevadí.

## Pokud má broker přístupová pravidla

S doplňkem Mosquitto a jeho výchozím nastavením tento oddíl přeskočte.

Místo `nova/garage` napište **Základní topic pro publikované hodnoty** ze stránky **MQTT**. Nova potřebuje:

- zapisovat do `nova/garage/#` a `homeassistant/#`;
- číst `nova/garage/set/+` (příkazy) a `homeassistant/status`;
- číst vaše [měřicí topicy](home-meter.md#výběr-měření) a [topicy vozidla](vehicle.md#když-broker-odmítne), pokud je používáte.

Pro soubor přístupů Mosquitto:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Pokud příkazy nic nedělají, zkontrolujte, že je povoleno čtení `set/+`. Mosquitto pro to nehlásí žádnou zprávu; jiné brokery způsobí, že stránka Novy ukáže `Broker příkazy nepropouští.` Měření fungují dál. Pokud se spojení místo toho pořád přerušuje, odškrtněte obě políčka, nebo opravte pravidla.

S MQTT 3.1.1 zpráva větší než 512 bajtů na topicu příkazů přeruší spojení. Pokud byla uchovaná, smažte ji na brokeru.

Topicy příkazů pod `nova/garage/set/` jsou `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (pošlete `ON` pro obnovení, `OFF` pro pozastavení), a `boost`, `stop_boost`, `clear_session_limit` (pošlete `PRESS`). `mode` přijímá `normal`, `off`, `solar` nebo `scheduled`. Ostatní přijímají celé číslo v jednotce, kterou končí jejich název (mA, s, Wh, %), a `session_limit_range` v jednotce zvolené pro dojezd (km nebo míle); `temporary_limit` přijímá mA, mezeru a sekundy.

## Odstranění všeho

1. Nechte MQTT zapnuté. V **Nastavení** > **MQTT** odškrtněte **Home Assistant** (a **Přijímat příkazy**) a stiskněte **Uložit**.
2. Počkejte 30 sekund: zařízení z Home Assistant zmizí.

Pokud zůstane (nabíjecí stanice se mezitím restartovala), zaškrtněte **Home Assistant**, uložte, potom ho odškrtněte a uložte znovu.

Pokud jste nejdřív vypnuli MQTT, změnili broker, vyměnili nabíjecí stanici nebo ji resetovali, smažte zařízení v Home Assistant: **Nastavení** > **Zařízení a služby** > **MQTT**, otevřete zařízení a potom v jeho nabídce **Smazat**.
