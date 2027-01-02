[English](../en/vehicle.md) · [所有指南](README.md)

# 电动车的电池

[暂停后充电无法恢复？](#充电无法恢复) 这两个选项无需 MQTT 即可使用。

Nova 可以显示电动车的电池电量或续航，并可在电量达到 80 % 或续航达到 300 km 时停止充电。

Nova 不与车辆直接通信。家中必须已经有这些数值，例如通过电动车的 Home Assistant 集成或 TeslaMate 获取，再通过 MQTT 或[HTTP](#通过-http-发送数值)发送。

## 所需条件

- Nova [已连接到 MQTT Broker](home-meter.md#连接-broker)，或已有[HTTP 令牌](home-meter.md#令牌)。
- 使用 MQTT 时，每个可用的数值都需要一个 **主题**（消息名称）。每条消息只包含一个数字。

| 数值 | 发送内容 | 示例 |
|---|---|---|
| 电池电量 | 百分比，0 至 100 | `62` |
| 续航 | km 或英里，0 至 2000 | `312.5` |
| 剩余充电时间 | **秒** | `5400` 表示 1 小时 30 分钟 |
| 车辆自身的充电限值 | 百分比，0 至 100 | `90` |

四项均为可选。不要发送文字、单位或 JSON：`62 %` 和 `{"level": 62}` 无法被读取。

## 设置主题

1. 在 Nova 中，用安装人员密码打开 **设置** > **车辆**。
2. 对于每个可用的数值，选择 **来源** > **MQTT**，并输入其主题，例如 `car/soc` 和 `car/range`。若使用 HTTP，请选择 **HTTP**，并参见[下文](#通过-http-发送数值)。
3. 对于续航，请选择 **km** 或 **mi**，即发送方使用的单位。Nova 不做换算。
4. 点按 **保存**。

开启 MQTT 时，保存后 Nova 会重新连接 Broker。若开启了用电保护，且电表数值通过 MQTT 接收，充电可能会短暂暂停。

## 从 Home Assistant 发送数值

新建一个自动化，以 YAML 方式打开，并粘贴以下内容。将两个传感器名称替换为电动车的传感器名称。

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

- 数值变化时发送，并跳过 `unavailable` 和 `unknown`。
- `retain: true` 让 Broker 保存最后一个数值，以便 Nova 在重启后仍能显示它。

### 剩余时间

Nova 只在**充电期间**显示剩余时间，车辆一发送新数值即显示。其他时间，即使 Broker 保存着旧值，Home Assistant 中该值也会显示为未知：旧值将不再正确。

Nova 要求使用**秒**。若车辆给出的是**小时**，请为剩余时间**另外**新建一个自动化，不要更改第一个：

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

然后在 Nova 中输入 `car/time_left`。

### 使用 TeslaMate

TeslaMate 已经以数字形式发送 `battery_level`、`est_battery_range_km` 和 `charge_limit_soc`：请在 Nova 中输入它们的主题。其 `time_to_full_charge` 以小时为单位。请用以下自动化进行换算，然后在 Nova 中输入 `car/time_left`：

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

## 通过 HTTP 发送数值

首先[创建令牌](home-meter.md#令牌)，然后在 **设置** > **车辆** 中为每个数值选择 **HTTP**，并点按 **保存**。请阅读令牌说明中关于 HTTP 的警告。

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

字段包括 `soc_pct`（电池，%）、`range_km` 或 `range_mi`（页面上选择的单位）、`charge_time_left_s`（**秒**）以及 `charge_limit_pct`（%）。接受小数。当车辆不再提供某个数值时，请发送 `null`：Nova 会立即停止显示它。

**只在数值变化时发送。** 重复发送的旧值看起来像新值，可能导致充电过早停止。请在页面上检查数值及其时间。

### 从 Home Assistant 发送

像电表那样把令牌放入 `secrets.yaml`（见[电表部分](home-meter.md#从-home-assistant-发送)），并在 `configuration.yaml` 中添加以下内容：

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

若已有 `rest_command:` 行，只需添加其下的内容。重启 Home Assistant，然后用这两个传感器创建以下自动化：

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

数值变化时发送；变为 `unavailable` 或 `unknown` 时发送 `null`；消息逐条发送。若使用英里，请写 `range_mi`。

充电桩重启或保存其设置后，数值会在下次变化时重新出现。

## 显示的内容

车辆插入期间，**充电** 屏幕会显示其电池电量，若无则显示续航。**详情** 显示每个数值及其到达时间。

灰色显示的数值超过一小时，或其时间未知。超过 24 小时没有新消息后，Nova 将停止显示它。拔出车辆不会清除这些数值。

**每台充电桩对应一辆车。** Nova 无法识别插入的是哪辆车。若有两辆车，主题必须对应正在充电的那辆。

## 按电池电量或续航停止

1. 打开 **充电限值** > **本次充电**。
2. 选择 **电池** 或 **续航**。只有在 Nova 获得该数值时，这些选项才会出现。
3. 设置数量，然后点按 **应用限值**。

屏幕会显示例如 **62 / 80 %**。拔出车辆即可取消限值。若车辆自身的限值更低，则车辆会先停止充电。

若车辆不再发送数值，充电将继续。限值只是一种便利：车辆本身仍会保护电池。

## 限值未生效或停止过晚

Nova 只在插入车辆后，收到**新**数值时才会停止充电。

- **车辆很少报告**，或处于休眠状态。充电会在下次报告时停止，可能远高于限值。
- **车辆重复之前的数值。** 若插入时电量为 85 %，限值为 80 %，则只有车辆报告另一个数字（例如 86 %）时，充电才会停止。屏幕会显示 **等待电动车提供新数值**。
- **Nova 刚刚重新连接到 Broker。** 此时 Broker 返回的数值（因 `retain: true` 而保留）会被显示，但绝不会停止充电。只有新消息才会。
- **续航的单位已更改。** 请取消限值，然后重新设置。

点按 **取消限制并继续** 后，不再保留任何限值。若某个自动化反复设置限值，充电会再次被停止。

自动化应只重复**一个**限值。若它同时重复 80 % 和 300 km，两者会互相替换：已停止的充电会再次开始，然后再次停止。

## Broker 拒绝访问时

若 Broker 设有访问规则，请允许 Nova **读取**每个车辆主题。对于 Mosquitto 访问文件：

```text
user nova
topic read car/soc
topic read car/range
```

被拒绝的主题会在 **设置** > **车辆** 中对应的行上标出。

使用 MQTT 3.1.1 时，超过 512 字节的消息会切断连接，随后用电保护会减慢或暂停充电。若该消息是保留消息，请在 Broker 上将其删除，或清空 Nova 中的该主题。

## 充电无法恢复

页面上的第三个开关 **手动开始** 是另一回事：请参见[每次充电都由自己开始](user-guide.md#start-each-charge-yourself)。

若充电能正常恢复，请保持两个选项关闭。否则，请先检查车辆自身的定时和充电限值。若车辆只有在解锁或重新插入后才开始充电，它可能已经进入休眠状态。

在 **设置** > **车辆** 中，每次只尝试一个选项。在开关下方点按 **保存**。更改立即生效，无需 MQTT。

- **唤醒电动车**。当 Nova 恢复充电、而车辆一分钟内都不要求电流时，Nova 会暂停，短暂中断发给车辆的信号，然后再次提供电力。第一次中断 10 秒，第二次 30 秒。每次中断期间，充电桩可能显示“Disabled”（已停用）。在 **太阳能** 模式下，每次尝试都会再次等待足够的阳光。
- **插入时短时充电**。若车辆需要等待阳光或定时时段，Nova 会在等待前先以最高 8 A 充电 30 秒。**这可能会从电网取电**，即使不在通常的时段内。下次插入车辆时请尝试此选项。手动暂停和用电保护仍然有效。

结果取决于车辆。两次尝试失败后，**充电** 屏幕会显示车辆未要求电流。车辆可能已充满、正在等待其自身的定时，或处于休眠状态。

无论两个选项是否有帮助，请[在 GitHub 上报告结果](https://github.com/KipK/openevse-nova/issues)。请写明车辆的型号和年份、充电模式、暂停充电的原因及时长、已开启的选项，以及充电是第一次尝试时恢复、第二次尝试时恢复，还是始终未能恢复。
