[English](../en/vehicle.md) · [Všechny návody](README.md)

# Stav baterie vašeho auta

[Nabíjení se po pozastavení nerozběhne?](#nabíjení-se-nerozběhne) Dvě volby pro tento případ fungují bez MQTT.

Nova umí ukázat stav baterie nebo dojezd vašeho auta a zastavit nabíjení na 80 % nebo při 300 km.

Nova s autem nekomunikuje. Něco ve vaší domácnosti musí tyto hodnoty už znát, například integrace vašeho auta v Home Assistant nebo TeslaMate, a posílat je přes MQTT, nebo [přes HTTP](#posílání-hodnot-přes-http).

## Co potřebujete

- Nova [připojená k brokeru MQTT](home-meter.md#připojení-k-brokeru), nebo [token pro HTTP](home-meter.md#token).
- Přes MQTT jeden **topic** (název zprávy) pro každou hodnotu, kterou máte. Každá zpráva obsahuje jen číslo.

| Hodnota | Posílejte | Příklad |
|---|---|---|
| Stav baterie | procenta, 0 až 100 | `62` |
| Dojezd | km nebo míle, 0 až 2000 | `312.5` |
| Zbývající doba nabíjení | **sekundy** | `5400` pro 1 h 30 min |
| Vlastní limit nabíjení vozidla | procenta, 0 až 100 | `90` |

Všechny čtyři jsou volitelné. Neposílejte text, jednotku ani JSON: `62 %` a `{"level": 62}` se nečtou.

## Nastavení topiců

1. V Nově otevřete s instalatérským heslem **Nastavení** > **Vozidlo**.
2. U každé hodnoty, kterou máte, zvolte **Zdroj** > **MQTT** a zadejte její topic, například `car/soc` a `car/range`. Pro HTTP zvolte **HTTP** a podívejte se [níže](#posílání-hodnot-přes-http).
3. U dojezdu zvolte **km** nebo **mi**, jednotku, kterou používá váš odesílatel. Nova ji nepřevádí.
4. Stiskněte **Uložit**.

S MQTT zapnutým se po uložení Nova znovu připojí k brokeru. Je-li zapnuté omezení odběru a elektroměr posílá hodnoty přes MQTT, může se nabíjení na chvíli pozastavit.

## Posílání hodnot z Home Assistant

Vytvořte novou automatizaci, otevřete ji jako YAML a vložte tento kód. Obě názvy senzorů nahraďte názvy senzorů vašeho auta.

```yaml
alias: Send my car to Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.my_car_battery' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Posílá hodnotu, když se změní, a přeskakuje `unavailable` a `unknown`.
- `retain: true` nechá broker uchovat poslední hodnotu, takže ji Nova ukáže i po restartu.

### Zbývající čas

Nova ho ukáže jen **během nabíjení**, jakmile vaše auto pošle novou hodnotu. Jinak je v Home Assistant neznámý, i když broker drží starou hodnotu: ta by už neodpovídala skutečnosti.

Nova očekává **sekundy**. Pokud vaše auto udává **hodiny**, vytvořte **druhou** automatizaci jen pro zbývající čas a první neměňte:

```yaml
alias: Send my car’s time left to Nova
triggers:
  - trigger: state
    entity_id: sensor.my_car_time_to_full
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Potom v Nově zadejte `car/time_left`.

### S TeslaMate

TeslaMate už posílá `battery_level`, `est_battery_range_km` a `charge_limit_soc` jako čísla: zadejte jeho topicy v Nově. Jeho `time_to_full_charge` je v hodinách. Převeďte ho touto automatizací a potom v Nově zadejte `car/time_left`:

```yaml
alias: Send TeslaMate time left to Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Posílání hodnot přes HTTP

Nejdřív [vytvořte token](home-meter.md#token), potom u každé hodnoty v **Nastavení** > **Vozidlo** zvolte **HTTP** a stiskněte **Uložit**. Přečtěte si varování o HTTP a tokenu.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

Pole jsou `soc_pct` (baterie, %), `range_km` nebo `range_mi` (jednotka zvolená na stránce), `charge_time_left_s` (**sekundy**) a `charge_limit_pct` (%). Desetinná čísla se přijímají. Když auto hodnotu už neposkytuje, pošlete `null`: Nova ji hned přestane ukazovat.

**Posílejte hodnotu jen tehdy, když se změní.** Opakovaná stará hodnota vypadá jako nová a může nabíjení zastavit příliš brzy. Hodnotu a její stáří zkontrolujte na stránce.

### Z Home Assistant

Token uložte do `secrets.yaml` [jako u elektroměru](home-meter.md#z-home-assistant) a do `configuration.yaml` přidejte:

```yaml
rest_command:
  nova_car:
    url: "http://<charger address>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Pokud už `rest_command:` máte, přidejte jen to, co je pod ním. Restartujte Home Assistant a potom vytvořte tuto automatizaci s vašimi dvěma senzory:

```yaml
alias: Send my car to Nova over HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.my_car_battery' else 'range_km' }}"
mode: queued
```

Posílá hodnotu, když se změní, `null`, když přejde na `unavailable` nebo `unknown`, a zprávy jednu za druhou. Pro míle napište `range_mi`.

Po restartu nabíjecí stanice nebo uložení jejího nastavení se hodnota vrátí při její příští změně.

## Co uvidíte

Když je auto připojené, obrazovka **Nabíjení** ukazuje jeho stav baterie, případně dojezd. **Detaily** ukážou každou hodnotu a kdy přišla.

Zešedivělá hodnota je starší než hodina, nebo má neznámé stáří. Po 24 hodinách bez zprávy ji Nova přestane ukazovat. Odpojení hodnoty nesmaže.

**Jedno auto na jednu nabíjecí stanici.** Nova nepozná, které auto je připojené. Při dvou autech musí topicy patřit tomu, které se nabíjí.

## Zastavení při stavu baterie nebo dojezdu

1. Otevřete **Limit nabíjení** > **Toto nabíjení**.
2. Zvolte **Baterie** nebo **Dojezd**. Objeví se jen tehdy, když má Nova hodnotu.
3. Nastavte hodnotu a klepněte na **Použít limit**.

Obrazovka ukazuje například **62 / 80 %**. Odpojení limit odstraní. Je-li vlastní limit auta nižší, auto zastaví dřív.

Pokud auto přestane posílat, **nabíjení pokračuje**. Limit je jen pro pohodlí: svou baterii si vaše auto chrání tak jako tak.

## Když limit nezastaví nebo zastaví pozdě

Nova nabíjení zastaví jen podle **nové** hodnoty, odeslané po připojení.

- **Auto hlásí zřídka**, nebo spí. Nabíjení se zastaví při dalším hlášení, možná hodně nad vaším limitem.
- **Auto opakuje hodnotu z dřívějška.** Připojeno na 85 % s limitem 80 %: nabíjení se zastaví, až auto pošle jiné číslo, například 86 %. Obrazovka ukazuje **Čeká na novou hodnotu z auta**.
- **Nova se právě znovu připojila k brokeru.** Hodnota, kterou broker vrátí (uchovaná díky `retain: true`), se ukáže, ale nikdy nezastaví nabíjení. Zastavují jen nové zprávy.
- **Změnila se jednotka dojezdu.** Odstraňte limit a nastavte ho znovu.

Po **Pokračovat bez limitu** žádný limit nezůstane. Pokud vaše automatizace limit nastavuje pořád dokola, nabíjení se znovu zastaví.

Automatizace má opakovat **jen jeden limit**. Pokud opakuje 80 % i 300 km, každý nahradí ten druhý: zastavené nabíjení se znovu rozběhne a zase zastaví.

## Když broker odmítne

Pokud má broker přístupová pravidla, povolte Nově **čtení** každého topicu vozidla. Pro soubor přístupů Mosquitto:

```text
user nova
topic read car/soc
topic read car/range
```

Odmítnutý topic je označen na svém řádku v **Nastavení** > **Vozidlo**.

S MQTT 3.1.1 zpráva větší než 512 bajtů přeruší spojení a omezení odběru pak nabíjení zpomalí nebo pozastaví. Pokud byla zpráva uchovaná, smažte ji na brokeru, nebo vyprázdněte topic v Nově.

## Nabíjení se nerozběhne

Třetí přepínač na téže stránce, **Ruční spuštění**, je něco jiného: viz [Spouštění každého nabíjení ručně](user-guide.md#každé-nabíjení-spouštět-sami).

Pokud se nabíjení obnovuje normálně, nechte obě volby vypnuté. Jinak nejdřív zkontrolujte vlastní časovač auta a limit nabíjení. Pokud se auto znovu rozběhne až tehdy, když ho odemknete nebo znovu připojíte, možná usnulo.

V **Nastavení** > **Vozidlo** zkuste jednu volbu najednou. Stiskněte **Uložit** těsně pod přepínači. Změny platí hned, bez MQTT.

- **Probudit auto**. Když Nova obnoví nabíjení a auto minutu nepožaduje žádný proud, Nova pozastaví, krátce přeruší signál do auta a proud znovu nabídne. Přerušení trvá při prvním pokusu 10 sekund a při druhém 30 sekund. Nabíjecí stanice může při každém přerušení ukázat „Disabled“ nebo „Stanice vypnuta“. V režimu Solár každý pokus znovu čeká na dost slunce.
- **Krátké nabíjení při připojení**. Pokud by auto muselo čekat na slunce nebo naplánovaný úsek, Nova nabídne až 8 A na 30 sekund nabíjení, než začne čekat. **To může odebírat ze sítě**, i mimo vaše obvyklé hodiny. Zkuste tuto volbu při příštím připojení. Ruční pozastavení a omezení odběru platí dál.

Výsledek závisí na autě. Po dvou neúspěšných pokusech obrazovka **Nabíjení** říká, že auto nepožaduje žádný proud. Možná je plně nabité, čeká na vlastní časovač, nebo spí.

Prosíme, [nahlaste své výsledky na GitHubu](https://github.com/KipK/openevse-nova/issues), i když ani jedna volba nepomohla. Uveďte model a rok výroby auta, režim nabíjení, co nabíjení pozastavilo a jak dlouho, zapnuté volby a zda se nabíjení obnovilo napoprvé, podruhé, nebo vůbec.
