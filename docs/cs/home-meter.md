[English](../en/home-meter.md) · [Všechny návody](README.md)

# Připojení elektroměru k Nově

Tento návod je pro toho, kdo nastavuje domácí automatizaci. Chcete-li pochopit nabíjení, aniž byste měnili nastavení, podívejte se na [Omezení odběru](load-shedding.md) nebo [Nabíjení solárním výkonem](solar-charging.md).

> Před zapnutím omezení odběru nebo solárního nabíjení zkontrolujte hodnoty.

Vaše domácí automatizace může posílat hodnoty dvěma způsoby: přes **MQTT**, nebo přes **HTTP** (bez brokeru). V **Nastavení** použijte instalatérské heslo, abyste [připojili MQTT](#připojení-k-brokeru) nebo [vytvořili token pro HTTP](#posílání-hodnot-přes-http), a potom [vyberte měření](#výběr-měření). Než přejdete na **Omezení odběru** nebo **Solár**, zkontrolujte, že hodnoty přicházejí pravidelně.

## Který příklad odpovídá vašemu nastavení?

- [Elektroměry, které už přes MQTT zveřejňují čísla](#elektroměry-které-posílají-samy)
- [Linky s Home Assistant](#automatizace-v-home-assistant) a [úpravy pro solární panely](#linky-se-solárními-panely)
- [Domácí baterie nebo solární panely s Home Assistant](#posílání-hodnot-baterie-a-panelů-z-home-assistant)
- [Solární výroba s nulovým přetokem](#nulový-přetok)
- [Posílání přes HTTP, bez MQTT](#posílání-hodnot-přes-http)
- [Elektroměr, který hlásí „překročený limit“](#posílání-signálu-překročení-limitu)

**MQTT** umožňuje zařízením vyměňovat si zprávy. **Broker** je přeposílá. Každá hodnota má název, svůj **topic**, například `nova/meter/grid_power`. Broker ukládá **uchované** zprávy a při připojení je posílá znovu.

## Připojení k brokeru

1. Otevřete **Nastavení** > **MQTT** a zaškrtněte **Zapnout MQTT**.
2. Zadejte **Adresa brokeru (IP adresa nebo DNS název, ne .local)**, například `192.168.1.10`, a **Port brokeru** (ve většině domácností `1883`). U doplňku Mosquitto je adresa hostitele adresa Home Assistant.
3. Pokud broker požaduje, vyplňte **Uživatel** a **Heslo**.
4. Ostatní pole nechte, jak jsou, a stiskněte **Uložit**. Později, pokud změníte adresu nebo port brokeru, zadejte heslo znovu (nebo ho vymažte): Nova ho sama na novou adresu neodešle.

**Připojení** by mělo ukazovat `Připojeno`. Pokud **Poslední chyba** ukazuje `Odpověď brokeru nelze přečíst.`, zvolte pod **Protokol** možnost **MQTT 3.1.1**.

## Zašifrování spojení

Bez šifrování může někdo ve vaší síti přečíst heslo brokeru i vaše hodnoty. Zapněte šifrování, pokud vaši síť používají další lidé, nebo pokud broker není ve vaší domácnosti. V domácí síti, které důvěřujete, se bez něj můžete obejít. Broker musí nabízet **TLS 1.3**. Doplněk Mosquitto v Home Assistant ho nabízí, jakmile má certifikát.

Nova před připojením zkontroluje certifikát brokeru. Co Nově dáte, závisí na tom, odkud certifikát pochází:

| Certifikát brokeru | Soubor, který v Nově zvolíte |
|---|---|
| Let’s Encrypt | žádný |
| Jiná veřejná autorita (ZeroSSL, Sectigo, DigiCert…) | **kořenový** certifikát této autority |
| Vytvořený vámi | certifikát vaší vlastní autority, `ca.crt` níže |

Jakmile Nově dáte certifikát, nepřijme nic jiného: certifikáty Let’s Encrypt se pak odmítnou, dokud ho neodstraníte.

**Pokud váš broker už má certifikát Let’s Encrypt** (například ten pro adresu vašeho Home Assistant): v Nově zadejte tento název jako adresu brokeru, zaškrtněte **Šifrované spojení (TLS)**, znovu zadejte heslo MQTT, pokud nějaké máte (port se změní), a stiskněte **Uložit**. Není třeba vybírat žádný soubor. Tento název musí z vaší domácí sítě vést také k vašemu brokeru.

**Pokud jeho certifikát pochází od jiné veřejné autority**: stáhněte kořenový certifikát z webu této autority. Někdy přichází spolu s vaším certifikátem, pod názvem jako `root` nebo `CA`. V Nově postupujte jako u Let’s Encrypt a před stisknutím **Uložit** vyberte i tento soubor. Musí obsahovat jen jeden certifikát: například `fullchain.pem` jich obsahuje několik a je odmítnut. Až obnovíte certifikát brokeru, v Nově se nic nemění, pokud kořen zůstane stejný.

**Jinak si vytvořte vlastní certifikát.** Potřebujete počítač s OpenSSL 3, například počítač s Linuxem. Ve Windows použijte Git Bash, nainstalovaný s Git for Windows, a nejdřív zadejte `export MSYS_NO_PATHCONV=1`. Na macOS nainstalujte `openssl@3` přes Homebrew a místo `openssl` napište `$(brew --prefix openssl@3)/bin/openssl`. V tomto příkladu je broker na adrese `192.168.1.10`: napište svou vlastní adresu. Pro název napište `DNS:` a název místo `IP:` a adresy.

1. V prázdné složce spusťte tyto dva příkazy. První vytvoří vaši vlastní **autoritu**, druhý certifikát brokeru, podepsaný jí. Oba platí deset let.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Zkopírujte `mqtt-cert.pem` a `mqtt-key.pem` do složky `ssl` v Home Assistant.
3. V nastavení doplňku Mosquitto nastavte **certfile** na `mqtt-cert.pem` a **keyfile** na `mqtt-key.pem`, potom doplněk restartujte. Ostatní soubory složky `ssl` nenahrazujte: Home Assistant je může používat.
4. V Nově otevřete **Nastavení** > **MQTT**. Adresa brokeru musí být přesně adresa nebo název z kroku 1. Zaškrtněte **Šifrované spojení (TLS)**: port se změní na `8883`. Proto znovu zadejte heslo MQTT, pokud nějaké máte. Vyberte soubor `ca.crt` a stiskněte **Uložit**.

Soubor `ca.key` uschovejte na bezpečném místě a nikam ho nekopírujte: kdo ho má, může váš broker napodobit. Soubory, jejichž název obsahuje `key`, zůstávají tajné a Nova je nikdy nevyžaduje.

**Nově dejte autoritu (`ca.crt`), ne certifikát brokeru.** Pak můžete obnovit certifikát brokeru, aniž byste se Novy dotkli. Pokud máte jen certifikát brokeru, který se podepsal sám, Nova přijme i tento soubor, dokud se neobnoví.

Dobré vědět:

- Nova přijímá klíče **ECDSA P-256 nebo P-384** a klíče **RSA** o délce 2048 až 4096 bitů. Přijímá jeden certifikát na soubor, ve formátu PEM nebo DER.
- Broker musí posílat krátký řetěz: svůj certifikát a jednu nebo dvě autority, celkem zhruba 4 000 bajtů. Nova delší řetěz odmítne.
- Pro kontrolu dat potřebuje Nova čas. Bez internetu se podívejte na časový server na stránce **Síť**.
- Změna nebo odstranění certifikátu vyžaduje instalatérské heslo, i když je stránka MQTT otevřená. Chcete-li šifrování vypnout, zadejte znovu heslo MQTT.
- Pokud necháte každého otevřít stránku MQTT (**Přístup**), může kdokoli ve vaší síti změnit nastavení brokeru.
- Pokud se Nova po zapnutí šifrování pořád restartuje, zastavte broker a potom šifrování v Nově vypněte.

## Co posílat

**Jedno prosté číslo na topic** (kromě [signálu překročení limitu](#posílání-signálu-překročení-limitu)): `1240` nebo `230.5`. Žádná jednotka, žádný text, žádný JSON, žádná desetinná čárka. Cokoli jiného se zobrazí jako chyba.

| Řádek v **Měření** | Hodnota |
|---|---|
| **Výkon sítě** | výkon celého domu, včetně auta, ve W nebo VA. Kladný, když odebíráte ze sítě, záporný, když do ní posíláte |
| **Proud sítě L1** (při jedné fázi: **Proud fáze, na které je nabíjecí stanice**) | ampéry na té fázi, včetně auta |
| **Proud sítě L2**, **Proud sítě L3** | jen při třech fázích |
| **Výkon baterie** (solární nabíjení s domácí baterií) | viz [Výkon baterie](#výkon-baterie) |
| **Solární výkon pro auto** (solární nabíjení) | viz [Solární výkon pro auto](#solární-výkon-pro-auto) |
| **Napětí** (volitelné) | volty, viz [Napětí](#napětí) |
| **Přijatý limit výkonu** (volitelné) | viz [Přijatý limit výkonu](#přijatý-limit-výkonu) |
| **Signál překročení limitu** (volitelné) | `ON` nebo `OFF`, ne číslo: viz [Posílání signálu překročení limitu](#posílání-signálu-překročení-limitu) |

Limit výkonu potřebuje **Výkon sítě**. Proudový limit potřebuje proud každé fáze, kterou nabíjecí stanice používá. Ostatní řádky nechte prázdné.

**Watty, ne kilowatty.** Pro 1,24 kW pošlete `1240`. Pokud pošlete `1.24`, omezení odběru nabíjení nikdy nezpomalí.

**W nebo VA.** Některé elektroměry, například francouzský Linky, udávají VA. Posílejte je tak, jak jsou: Nova počítá 1 VA jako 1 W. Pro omezení odběru je to na bezpečné straně. Pro solární nabíjení to vždy neplatí: to, co posíláte do sítě, může vypadat větší, než je. Bez baterie, nebo s **Nejdřív auto**, je to v pořádku. Při **Nejdřív baterie** Nova potřebuje hodnotu ve W, nebo [korekci](#linky-se-solárními-panely). Máte-li elektroměr ve W, dávejte mu přednost.

**Posílejte v pevném intervalu**, i když se hodnota nemění, například každých 30 sekund. Jinak si Nova bude myslet, že elektroměr přestal posílat.

**Nikdy nepoužívejte časovač, který posílá poslední hodnotu znovu.** Mrtvý elektroměr by vypadal živě a Nova by dál nabíjela podle starých čísel. Časovač je bezpečný, jen pokud nejdřív ověří, že senzor pořád hlásí, jako [zde](#posílání-hodnot-baterie-a-panelů-z-home-assistant).

## Výběr měření

1. Otevřete **Nastavení** > **Měření**.
2. V každém potřebném řádku zvolte **Zdroj**: **MQTT**, a potom zadejte topic do **Topic MQTT**, přesně tak, jak se posílá; nebo [**HTTP**](#posílání-hodnot-přes-http). Ostatní nechte na **Vypnuto**. Některé řádky jsou pod **Další měření**. Obojí můžete kombinovat.
3. Stiskněte **Uložit**. Nova hodnoty zapomene a čeká na nové. Se zapnutým omezením odběru se mezitím nabíjení pozastaví nebo klesne na 6 A.

Každý řádek pak ukáže poslední hodnotu a její stáří, například `Dům odebírá ze sítě 1 240 W`. Zkontrolujte to: zapněte konvici, a výkon by měl stoupnout zhruba o 2 000 W. Je-li směr obrácený, změňte znaménko tam, kde se hodnota posílá.

**Ignorované zprávy** zahrnují uchované hodnoty, neznámé topicy a příliš velké zprávy. Několik uchovaných zpráv při připojení je normální.

## Automatizace v Home Assistant

Home Assistant hodnoty sám neposílá: potřebuje automatizaci. Tato je pro elektroměr Linky, čtený přes ZLinky pomocí zigbee2mqtt. Spustí se pokaždé, když elektroměr pošle zprávu, a jen tehdy.

Místo `zigbee2mqtt/zlinky` napište topic svého zařízení a zkontrolujte názvy hodnot na jeho stránce v zigbee2mqtt:

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Znaménko a jednotka**: měňte `factor` jen u výkonu sítě, nikdy u napětí nebo proudu. Pro kW a obrácený směr použijte `-1000`.
- **Třífázový Linky ve standardním režimu**: `apparent_power` je jen fáze 1. Nahraďte ho `total_apparent_power`, jinak omezení odběru uvidí zhruba třetinu toho, co dům spotřebovává.
- **Solární panely**: zdánlivý výkon Linky ukazuje jen to, co odebíráte. Viz [Linky se solárními panely](#linky-se-solárními-panely).
- **Ponechte `retain: false`** a možnost `retain` zařízení zigbee2mqtt nechte vypnutou.
- **Staré hodnoty**: s možností `cache_state` v zigbee2mqtt (ve výchozím stavu zapnutou) každá zpráva opakuje všechny hodnoty. Pokud jedna přestane být aktualizována, zatímco ostatní jdou dál, Nova to nepozná.
- **Vlastní senzory**: nastavte [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) a použijte spouštěč `state`, aby se stejná hodnota posílala znovu.

## Elektroměry, které posílají samy

Elektroměr, který přes MQTT posílá prostá čísla, nepotřebuje domácí automatizaci: zadejte jeho topic v Nově. Příklad pro Shelly Gen1: `shellies/<id>/emeter/0/power`.

zigbee2mqtt může také posílat každou hodnotu na vlastním topicu. V jeho `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Pak použijte topicy jako `zigbee2mqtt/zlinky/apparent_power` (třífázově ve standardním režimu: `total_apparent_power`) nebo `zigbee2mqtt/zlinky/rms_current`. ZLinky některé hodnoty čte jen každých 600 sekund, pokud nezměníte jeho `measurement_poll_interval`: zkontrolujte, že každá hodnota, kterou používáte, přichází zhruba každých 30 sekund. Nepoužívejte samotné `attribute`: Home Assistant by přestal aktualizovat. Toto nastavení platí pro všechna vaše zařízení Zigbee a jejich počet zpráv zhruba zdvojnásobí. Topicy držte krátké (nejvýše 52 znaků): v případě potřeby přejmenujte zařízení.

## Linky se solárními panely

Pro solární nabíjení potřebuje **Výkon sítě** jednu hodnotu se znaménkem: to, co odebíráte, **minus** to, co posíláte. Nikdy neposílejte obojí na dvou topicech.

U ZLinky v zigbee2mqtt je to, co odebíráte, `apparent_power` a to, co posíláte, `injected_v_a`. V [automatizaci výše](#automatizace-v-home-assistant) smažte tři řádky `apparent_power` (`key`, `topic`, `factor`), aby jen jedna automatizace posílala **Výkon sítě**. Potom přidejte tuto:

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Na stránce zařízení zkontrolujte, že existují obě hodnoty. Existují jen u Linky ve standardním režimu. Obě musí přicházet zhruba každých 30 sekund: viz `measurement_poll_interval` [v nastavení elektroměru](#elektroměry-které-posílají-samy).
- **Třífázový Linky**: pro to, co odebíráte, použijte `total_apparent_power`. `apparent_power` je jen fáze 1.
- **Nejdřív baterie, bez elektroměru ve W**: od toho, co posíláte, odečtěte 300. Řádky `payload` nahraďte těmito:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Má-li systém baterie vlastní údaj sítě, ve W se znaménkem, pošlete místo toho ten jako **Výkon sítě**.

## Výkon baterie

Jedna hodnota ve W: **kladná**, když baterie napájí dům, **záporná**, když se nabíjí. Stejné znaménko používá i Home Assistant ve svém přehledu energie. Pokud váš senzor dělá opak, změňte znaménko. Pro kW násobte 1000.

Pokud baterie nebo měnič posílají přes MQTT prosté číslo samy, stačí zadat jejich topic v Nově. Pokud ne, použijte níže uvedenou automatizaci.

## Solární výkon pro auto

Používá se, když **Co Nova sleduje** je **Solární výkon pro auto**. Nova hodnotu použije tak, jak je: neodečítá dům ani baterii.

- **Výkon vašich panelů** stačí, pokud posíláte do sítě, ale váš elektroměr to neukazuje. Nova neodečítá spotřebu domácnosti, takže můžete odebírat více ze sítě.
- **Při omezeném nebo nulovém přetoku** neposílejte výkon panelů: viz [Nulový přetok](#nulový-přetok).

## Posílání hodnot baterie a panelů z Home Assistant

Místo `sensor.battery_power` a `sensor.solar_power` napište své senzory a smažte část, kterou nepotřebujete.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

Automatizace posílá každých 30 sekund, ale **jen dokud senzor sám pořád hlásí**. Tuto kontrolu neodstraňujte: bez ní by mrtvý senzor vypadal živě a auto by se nabíjelo ze sítě.

Vyzkoušejte to: odpojte zdroj, počkejte 3 minuty a v **Měření** zkontrolujte, že hodnota přestane přicházet. Některé integrace dál dávají starou hodnotu jako novou; takový senzor nepoužívejte. Senzor, který hlásí jen při změně hodnoty, se přestane posílat, když je hodnota stálá, a nabíjení se pozastaví.

Měnič, který se v noci vypíná, pak neposílá nic. Nova hlásí, že nemá nedávnou hodnotu: to je normální.

## Nulový přetok

Při nulovém přetoku se nevyužité slunce na žádném elektroměru neukáže. Home Assistant musí spočítat výkon, který smí auto použít, a poslat ho jako **Solární výkon pro auto**:

**co mohou panely dát právě teď − dům bez auta − co baterie potřebuje jako první − rezerva**

- **Co mohou panely dát**: možný výkon, který hlásí váš měnič, solární předpověď pro tento okamžik, nebo světelný senzor na střeše přepočtený na watty. Výkon, který panely právě vyrábějí, to **není**.
- **Dům bez auta**: váš elektroměr počítá i auto. Odečtěte ho, jinak se nabíjení bude samo zastavovat znovu a znovu.
- **Baterie**: odečtěte, co má dostat jako první. Chcete-li, aby šlo auto jako první, neodečítejte nic. Nova zde ignoruje vlastní nastavení **Domácí baterie**.
- **Přijatelný výkon ze sítě**: nepřidávejte ho. Nova to dělá sama.
- **Dvě nabíjecí stanice**: rozdělte výkon mezi ně.

Nova zveřejňuje výkon auta. Přidejte ho do Home Assistant v `configuration.yaml` a potom Home Assistant restartujte. Místo `nova/<device id>` napište **Základní topic pro publikované hodnoty** ze stránky **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Ponechte `force_update: true`: bez něj Home Assistant nezaznamená hodnotu, která zůstává stejná, a automatizace níže přestane posílat. Totéž platí pro vaše vlastní senzory MQTT.

Potom tato automatizace. Místo `sensor.solar_possible_power` a `sensor.house_power` napište své senzory, a `sensor.nova_charge_power`, pokud má senzor auta jiný název. Všechny tři musí být ve W.

`sensor.house_power` **není** hodnota elektroměru sítě. Je to vše, co spotřebiče domu odebírají, ať už odkudkoli (panely, baterie nebo síť), včetně auta, **bez** toho, co nabíjí baterii.

Pokud je název špatně, nic se neodešle a žádná chybová zpráva se neobjeví. Zkontrolujte, že **Solární výkon pro auto** ukazuje hodnotu v **Měření**. Pokud ne, vyhledejte každý název v seznamu stavů Home Assistant.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Pro baterii, která se má nabíjet jako první, může řádek `battery` vypadat takto (2 000 W, dokud není z 95 % plná):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Předpověď** se mění méně často než každých 90 sekund. Dejte jejímu řádku vlastní limit, o něco více než čas mezi dvěma jejími aktualizacemi (při hodinových aktualizacích `timedelta(minutes=70)`), a vezměte větší rezervu. Zůstává odhadem.

## Posílání signálu překročení limitu

Volitelné. Použijte, pokud váš elektroměr hlásí, kdy je překročen sjednaný výkon. Působí jen při zapnutém omezení odběru. Co s ním Nova dělá: [Signál překročení limitu](load-shedding.md#signál-překročení-limitu).

1. V **Nastavení** > **Měření** otevřete **Další měření**. Pod **Signál překročení limitu** zvolte **Zdroj**. Pro MQTT zadejte **Topic MQTT**, například `nova/meter/grid_overrun`. Potom stiskněte **Uložit**.
2. Přes MQTT posílejte `ON` nebo `OFF` (fungují i `true`/`false` a `1`/`0`). Přes HTTP posílejte `true`, `false`, nebo `null`, když se hodnota ztratí.
3. Zkontrolujte, že řádek ukazuje **Ano** nebo **Ne** s nedávným stářím.

Pravidla:

- Berte ho **ze stejné zprávy** jako hodnoty elektroměru a posílejte ho **s každou**, jak pro zapnutí, tak pro vypnutí.
- **Nikdy z časovače**, který opakuje poslední stav: mrtvý elektroměr by vypadal živě.
- **Bez uchování.** Nova uchovaný signál ignoruje.
- **Jen jeden odesílatel.** Při dvou vyhraje poslední zpráva.

V Home Assistant přidejte toto na konec `actions` [automatizace elektroměru](#automatizace-v-home-assistant). Hodí se pro Linky ve standardním režimu čtený přes ZLinky (`status_register_breakout`, `depassement_ref_pow`). Pro jiný elektroměr nahraďte na obou místech `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` výrazem `trigger.payload_json.get('name')`, kde `name` je název hodnoty „překročení limitu“ ve zprávách vašeho elektroměru. Tato hodnota musí být v každé zprávě:

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**Přes HTTP** posílejte signál **v samostatném požadavku**: když ho nelze přečíst, hodnota výkonu pořád dorazí. S [tokenem](#token) a `secrets.yaml` z [Z Home Assistant](#z-home-assistant) přidejte tento příkaz pod `rest_command:` v `configuration.yaml` a potom Home Assistant restartujte:

```yaml
  nova_grid_overrun:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Potom tato automatizace, která se spouští na každou zprávu elektroměru:

```yaml
alias: Nova limit exceeded signal over HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Napětí

Volitelné. Zpřesňuje údaje o energii a omezení odběru jej používá k převodu vašeho limitu výkonu na ampéry. Bez něj Nova použije **Napětí na fázi** z **Nastavení** > **Elektroinstalace**.

Posílejte napětí **jedné fáze u nabíjecí stanice**: zhruba 230 V v Evropě, 240 V v USA. Ne 400 V mezi dvěma fázemi, ne 120 V americké zásuvky.

Špatná hodnota je nebezpečná pro váš hlavní jistič. S limitem 9000 a 3000 W, které dům spotřebovává, na jedné fázi dovolí 230 V autu 26 A. Pokud topic pošle `120`, Nova dovolí až 50 A.

Nova si uchová poslední přijaté napětí, i když elektroměr přestane posílat.

## Přijatý limit výkonu

Volitelné. Vaše domácí automatizace může snížit limit omezení odběru, například ve špičce. Do pole **Přijatý limit výkonu** zadejte **topic**, který používá, ne číslo.

- Nova použije nižší z této hodnoty a vašeho vlastního limitu. Váš limit tím nikdy nezvýší. `0` pozastaví nabíjení.
- **Přes MQTT ji posílejte uchovanou.** Nova ji zapomene při každém restartu a každém uložení **MQTT** nebo **Měření** a uchovanou hned znovu dostane.
- **Přes HTTP ji posílejte jednou při každé změně** (`grid_power_limit_w`). Po restartu nebo uložení platí jen váš vlastní limit, dokud se neodešle znovu. Můžete ji občas poslat znovu, abyste ji získali dříve.
- Nikdy nevyprší: chcete-li se vrátit k normálu, pošlete svůj běžný limit.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Pod **Co Nova vidí** v **Omezení odběru** pak **Použitý limit výkonu** ukáže `4 000 W`.

## Posílání hodnot přes HTTP

Použijte to, pokud nemáte broker MQTT, nebo pokud váš odesílatel dává přednost HTTP. Hodnoty, jednotky a znaménka jsou stejné jako přes MQTT.

1. [Vytvořte token](#token).
2. V **Nastavení** > **Měření** zvolte u každé posílané hodnoty jako **Zdroj** **HTTP** a potom stiskněte **Uložit**. Každý řádek pak ukáže adresu a název hodnoty (*pole*).
3. Posílejte hodnoty, jak je uvedeno níže.
4. Zkontrolujte řádek: ukazuje hodnotu a její stáří. Zapněte konvici: výkon sítě by měl stoupnout zhruba o 2 000 W.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` je adresa, kterou zadáte k otevření stránky Novy, nejlépe její IP adresa. Nabíjecí stanice odpoví `{"accepted":true}`.

| Pole | Hodnota |
|---|---|
| `grid_power_w` | výkon domu ve W nebo VA: kladný, když se odebírá ze sítě, záporný, když se do ní posílá |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | ampéry na každé fázi |
| `grid_voltage_v` | volty, viz [Napětí](#napětí) |
| `grid_power_limit_w` | viz [Přijatý limit výkonu](#přijatý-limit-výkonu) |
| `battery_power_w` | kladná: baterie napájí dům; záporná: baterie se nabíjí |
| `solar_power_w` | [solární výkon pro auto](#solární-výkon-pro-auto) |
| `grid_overrun` | `true` nebo `false`: [signál překročení limitu](#posílání-signálu-překročení-limitu) |

- **Desetinná čísla jsou v pořádku**: `2300.5`. Prosté číslo s tečkou, bez uvozovek a bez jednotky.
- **W, nikdy kW.** Pro 2,3 kW pošlete `2300`. Pošlete-li `2.3`, Nova bude věřit, že dům spotřebovává 2 W: omezení odběru už nechrání váš hlavní jistič.
- **Několik hodnot** se může vejít do jedné zprávy: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Pokud je jedna odmítnuta, žádná se nepřijme.
- **Ztracená hodnota**: pošlete `null`, například `{"grid_power_w": null}`. Nova pak reaguje hned, jako by elektroměr přestal posílat. Poslední napětí a přijatý limit výkonu platí dál.
- **Jak často**: stejně jako přes MQTT, v pevném intervalu, například každých 30 sekund, a jen čerstvé hodnoty. Přestanou-li hodnoty přicházet, Nova použije to, co jste zvolili pro zastavený elektroměr, po prodlevě nastavené v **Omezení odběru**.
- **Během aktualizace firmware** nabíjecí stanice může být zpráva odmítnuta. Pošlete další s čerstvou hodnotou. Nikdy si starou hodnotu neponechávejte, abyste ji poslali později.

### Token

Token je dlouhé tajemství, které odesílateli umožní předávat hodnoty nabíjecí stanici.

1. Otevřete **Nastavení** > **Přístup**. Pod **Token HTTP** stiskněte **Vytvořit token**.
2. Zadejte instalatérské heslo a potvrďte.
3. Hned stiskněte **Kopírovat**: token se zobrazí jen jednou.

- Je **jeden token** pro všechny odesílatele a nevyprší. Zůstane po restartu i po změně hesla. Obnovení továrního nastavení jej odstraní.
- Může **jen posílat hodnoty**. Nemůže změnit nastavení ani ovládat nabíjení.
- Pokud jste token ztratili nebo si myslíte, že ho někdo viděl, použijte **Nahradit token**. Starý přestane platit hned: nový předejte každému odesílateli.
- Když už HTTP nepoužíváte, použijte **Zrušit token**. Hodnoty, které už přišly, zestárnou, jako by odesílatel přestal posílat. Poslední napětí a poslední přijatý limit výkonu platí dál, dokud nedojde k restartu nebo uložení nastavení.

HTTP **není šifrované**: někdo ve vaší místní síti může token přečíst, znovu odeslat, nebo posílat nepravdivé hodnoty. Používejte jen v síti, které důvěřujete, a nikdy ho nezpřístupňujte do internetu.

### Z Home Assistant

Toto posílá jeden senzor každých 30 sekund beze změny. Token uložte do `secrets.yaml` za slovo `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

V `configuration.yaml` a potom restartujte Home Assistant:

```yaml
rest_command:
  nova_grid_power:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Potom tato automatizace:

```yaml
alias: Nova grid power over HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- Příkaz posílá `sensor.grid_power` tak, jak je: musí být **ve W**, se znaménkem z tabulky. Pokud není, nahraďte **celý poslední řádek** `payload` jedním řádkem, který sedí:
  - v kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - ve W, se znaménkem opačně: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - v kW **a** se znaménkem opačně: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Senzor, který je `unavailable` nebo `unknown`, se pošle jako `null`.
- Senzor, který už nehlásí, se **neodešle**: stará hodnota nikdy nevypadá čerstvě. Tuto kontrolu neodstraňujte.
- `mode: single` nikdy nespustí druhou zprávu, dokud je jedna ještě na cestě, a `timeout: 5` to vzdá po 5 sekundách.
- **Pro jinou hodnotu** vytvořte stejným způsobem druhý příkaz a druhou automatizaci, aby každý senzor měl svou kontrolu. Ne pro přijatý limit výkonu: ten se posílá jednou při každé změně, ne každých 30 sekund.

Home Assistant nezobrazí žádnou chybu, když nabíjecí stanice zprávu odmítne: v **Nastavení** > **Systém** > **Protokoly** hledejte `Status code` a podívejte se na [Řešení potíží](troubleshooting.md#hodnoty-odeslané-přes-http).

## Opožděné hodnoty

Některé elektroměry posílají ampéry později než watty, což bez důvodu zpomaluje nebo pozastavuje nabíjení. Chcete-li to zkontrolovat, když se auto nenabíjí:

1. Sledujte výkon a proud v **Měření**.
2. Zapněte konvici a o minutu později ji vypněte.
3. Ampéry krát zhruba 230 by se měly hýbat spolu s watty (při třech fázích sečtěte všechny tři).

Pokud ampéry zaostávají, nechte **Limit proudu na fázi (A)** prázdný a používejte jen limit výkonu. Při třech fázích pak žádná jednotlivá fáze chráněná není.

## Pokud se nastavení ztratila

Pokud Nova ukazuje **Nastavení MQTT nelze přečíst**, MQTT je vypnuté a nastavení jsou pryč. Znovu nastavte **MQTT** a uložte, potom znovu zadejte každý topic v **Měření**. Nezapomeňte na **Přijatý limit výkonu**: bez něj platí jen váš vlastní limit a nic vás na to neupozorní.

## Další podrobnosti

**Uchované hodnoty.** Nechte **Použít uchované hodnoty** vypnuté. Uchovaná zpráva může být stará hodiny. Je-li vypnuto, Nova ji ignoruje a počítá ji v **Ignorované zprávy**. Je-li zapnuto, Nova ji ukáže jako `uchováno, stáří měření neznámé`; pro omezení odběru může jen snížit proud. **Přijatý limit výkonu** se přijme v každém případě.

**Topicy.** Žádné `+` ani `#`, žádné `/` na koncích, žádné `$` na začátku, každý použitý jen jednou. Nesmí být pod vlastním **Základním topicem pro publikované hodnoty** Novy (`nova/<device id>`, pokud ho nezměníte). Nova zveřejňuje `online` nebo `offline` na `<base>/availability`.

**Zkouška bez elektroměru.** S `nova/meter/grid_current_l1` v řádku L1 tento příkaz ukáže `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Pokud broker žádá heslo, přidejte do zkušebních příkazů `-u <user> -P <password>`.
