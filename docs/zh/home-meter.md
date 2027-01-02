[English](../en/home-meter.md) · [所有指南](README.md)

# 将电表连接到 Nova

本指南面向设置家庭自动化的人员。若要在不更改设置的情况下了解充电，请参见[用电保护](load-shedding.md)或[太阳能充电](solar-charging.md)。

> 启用用电保护或太阳能充电前，请先检查读数。

家庭自动化可以通过两种方式发送读数：通过 **MQTT**，或通过 **HTTP**（无需 Broker）。在 **设置** 中，使用安装人员密码[连接 MQTT](#连接-broker)或[为 HTTP 创建令牌](#通过-http-发送数值)，然后[选择测量项目](#选择测量项目)。在进入 **用电保护** 或 **太阳能** 设置之前，请确认读数定期到达。

## 哪个示例适合当前配置？

- [已通过 MQTT 发布数字的电表](#自行发送数据的电表)
- [Home Assistant 中的 Linky](#home-assistant-自动化)和[针对太阳能光伏板的改动](#linky-与太阳能光伏板)
- [家庭电池或太阳能光伏板与 Home Assistant](#从-home-assistant-发送电池和光伏板数值)
- [零送出的太阳能](#零送出)
- [通过 HTTP 发送，不使用 MQTT](#通过-http-发送数值)
- [会报告“超限”的电表](#发送超限信号)

**MQTT** 让设备之间交换消息。**Broker** 负责转发这些消息。每个读数都有一个名称，即其**主题**，例如 `nova/meter/grid_power`。Broker 会存储**保留**消息，并在连接时再次发送。

## 连接 Broker

1. 打开 **设置** > **MQTT**，并勾选 **启用 MQTT**。
2. 输入 **Broker 主机（IP 地址或 DNS 名称，不要用 .local）**，例如 `192.168.1.10`，以及 **Broker 端口**（多数家庭为 `1883`）。若使用 Mosquitto 插件，主机填写 Home Assistant 的地址。
3. 若 Broker 要求登录，请填写 **用户名** 和 **密码**。
4. 其他栏保持不变，然后点按 **保存**。以后若更改 Broker 地址或端口，请重新输入密码（或将其清空）：Nova 不会自行把密码发送到新地址。

**连接** 应显示“已连接”。若 **最近错误** 显示“无法读取 Broker 的应答。”，请在 **协议** 下选择 **MQTT 3.1.1**。

## 加密连接

未加密时，网络上的其他人可以读取 Broker 密码和读数。若网络上还有其他人使用，或 Broker 不在家中，请开启加密。在可信的家庭网络中，可以不开启。Broker 必须支持 **TLS 1.3**。Home Assistant 的 Mosquitto 插件在获得证书后即支持。

Nova 在连接前会检查 Broker 的证书。提供给 Nova 的文件取决于证书来源：

| Broker 的证书 | 在 Nova 中选择的文件 |
|---|---|
| Let’s Encrypt | 无 |
| 其他公共机构（ZeroSSL、Sectigo、DigiCert 等） | 该机构的**根**证书 |
| 自制证书 | 自建机构的证书，即下文的 `ca.crt` |

提供证书后，Nova 就不接受其他证书：此时 Let’s Encrypt 证书会被拒绝，直到删除该证书为止。

**若 Broker 已有 Let’s Encrypt 证书**（例如 Home Assistant 地址的证书）：在 Nova 中，将该名称填入 Broker 主机，勾选 **加密连接（TLS）**，若有 MQTT 密码，请重新输入（端口会改变），然后点按 **保存**。无需选择文件。该名称还必须能从家庭网络连接到 Broker。

**若证书来自其他公共机构**：从该机构的网站下载根证书。它有时与证书一同提供，名称类似 `root` 或 `CA`。在 Nova 中，按照 Let’s Encrypt 的步骤操作，并在点按 **保存** 之前同时选择此文件。文件中只能包含一个证书：例如 `fullchain.pem` 包含多个证书，会被拒绝。续订 Broker 证书时，只要根证书不变，Nova 中就无需任何更改。

**若不满足上述情况，请自行制作证书。** 需要一台安装了 OpenSSL 3 的电脑，例如 Linux 电脑。在 Windows 上，请使用随 Git for Windows 安装的 Git Bash，并先输入 `export MSYS_NO_PATHCONV=1`。在 macOS 上，请用 Homebrew 安装 `openssl@3`，并用 `$(brew --prefix openssl@3)/bin/openssl` 代替 `openssl`。本例中 Broker 地址为 `192.168.1.10`：请填写自己的地址。若使用名称，请写 `DNS:` 加名称，代替 `IP:` 加地址。

1. 在一个空文件夹中运行以下两条命令。第一条创建自建的**机构**（authority），第二条创建由该机构签署的 Broker 证书。两者有效期均为十年。

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. 将 `mqtt-cert.pem` 和 `mqtt-key.pem` 复制到 Home Assistant 的 `ssl` 文件夹。
3. 在 Mosquitto 插件的设置中，将 **certfile** 设为 `mqtt-cert.pem`，将 **keyfile** 设为 `mqtt-key.pem`，然后重启该插件。不要替换 `ssl` 文件夹中的其他文件：Home Assistant 可能会使用它们。
4. 在 Nova 中打开 **设置** > **MQTT**。Broker 主机必须与第 1 步中的地址或名称完全一致。勾选 **加密连接（TLS）**：端口会变为 `8883`。因此，若有 MQTT 密码，请重新输入。选择文件 `ca.crt`，然后点按 **保存**。

请妥善保管 `ca.key`，不要复制到任何地方：持有它的人可以冒充 Broker。文件名中含 `key` 的文件须保密，Nova 从不会索要它们。

**请向 Nova 提供机构的证书（`ca.crt`），而非 Broker 的证书。** 这样，续订 Broker 证书时无需改动 Nova。若只有自签名的 Broker 证书，Nova 也接受该文件，直到证书续订为止。

需要了解：

- Nova 接受 **ECDSA P-256 或 P-384** 密钥，以及 2048 至 4096 位的 **RSA** 密钥。每个文件只能包含一个证书，格式为 PEM 或 DER。
- Broker 必须发送简短的证书链：其证书加一至两个机构证书，总共约 4,000 字节。Nova 会拒绝更长的证书链。
- 检查证书有效期时，Nova 需要准确的时间。没有互联网时，请参阅 **网络** 页面上的时间服务器。
- 更改或删除证书需要安装人员密码，即使 MQTT 页面已设为无需密码。要关闭加密，请重新输入 MQTT 密码。
- 若让所有人都能打开 MQTT 页面（**访问**），网络上的任何人都能更改 Broker 设置。
- 开启加密后，若 Nova 反复重启，请先停止 Broker，然后在 Nova 中关闭加密。

## 发送什么

**每个主题只发送一个纯数字**（超限信号除外）：`1240` 或 `230.5`。不要带单位、文字、JSON，也不要用逗号作小数点。其他内容都会显示为错误。

| **测量** 中的项目 | 数值 |
|---|---|
| **电网功率** | 整个家庭的功率，包括电动车，单位为 W 或 VA。从电网取电时为正，送回电网时为负 |
| **电网电流 L1**（单相时：**充电桩所在相的电流**） | 该相的安培数，包括电动车 |
| **电网电流 L2**、**电网电流 L3** | 仅限三相 |
| **电池功率**（使用家庭电池的太阳能充电） | 参见[电池功率](#电池功率) |
| **供电动车使用的太阳能功率**（太阳能充电） | 参见[供电动车使用的太阳能功率](#供电动车使用的太阳能功率) |
| **电压**（可选） | 伏特，参见[电压](#电压) |
| **接收的功率限值**（可选） | 参见[接收的功率限值](#接收的功率限值) |
| **超限信号**（可选） | `ON` 或 `OFF`，不是数字：参见[发送超限信号](#发送超限信号) |

功率限值需要 **电网功率**。电流限值需要充电桩所用每一相的电流。其他项目留空。

**使用瓦数，而非千瓦。** 对于 1.24 kW，请发送 `1240`。若发送 `1.24`，用电保护将永远不会减慢充电。

**W 或 VA。** 有些电表（例如法国的 Linky）给出 VA。按原样发送即可：Nova 将 1 VA 计为 1 W。对于用电保护，这种做法偏于谨慎。对于太阳能充电则不一定：送入电网的功率可能看起来比实际更大。没有电池，或使用 **电动车优先** 时，这样做没有问题。使用 **电池优先** 时，Nova 需要以 W 为单位的数值，或使用[校正方法](#linky-与太阳能光伏板)。若有以 W 计量的电表，请优先使用。

**按固定间隔发送**，即使数值没有变化，例如每 30 秒一次。否则，Nova 会以为电表已停止工作。

**切勿使用会重复发送上一个数值的定时器。** 已失效的电表会显得仍在工作，Nova 会依据旧数字继续充电。定时器只有在先检查传感器是否仍在报告数值时才是安全的，如[此处](#从-home-assistant-发送电池和光伏板数值)所示。

## 选择测量项目

1. 打开 **设置** > **测量**。
2. 在每个需要的项目中选择 **来源**：选择 **MQTT**，然后在 **MQTT 主题** 中输入主题，须与发送的完全一致；或选择 [**HTTP**](#通过-http-发送数值)。其他项目保持 **已关闭**。部分项目位于 **其他测量** 下。两种方式可以混用。
3. 点按 **保存**。Nova 会忘记已有数值并等待新数值。开启用电保护时，在此期间充电会暂停或降至 6 A。

之后，每一行都会显示最近的数值及其时间，例如 `家里从电网取用 1,240 W`。请检查：打开电热水壶，功率应增加约 2,000 W。若方向相反，请在发送数值处更改正负号。

**已忽略的消息** 包括保留的读数、未知主题和超大消息。连接时出现少量保留消息属正常现象。

## Home Assistant 自动化

Home Assistant 不会自动发送数值：需要一个自动化。此自动化适用于通过 zigbee2mqtt 的 ZLinky 读取的 Linky 电表。它仅在电表每次发送消息时运行。

将 `zigbee2mqtt/zlinky` 替换为设备的主题，并在 zigbee2mqtt 的设备页面上核对数值名称：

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

- **正负号和单位**：仅修改电网功率的 `factor`，切勿修改电压或电流的。若同时为 kW 且方向相反，请使用 `-1000`。
- **标准模式下的三相 Linky**：`apparent_power` 仅代表第 1 相。请将其替换为 `total_apparent_power`，否则用电保护看到的将只是家里用电量的约三分之一。
- **太阳能光伏板**：Linky 的视在功率只显示取用的电量。参见[Linky 与太阳能光伏板](#linky-与太阳能光伏板)。
- **保持 `retain: false`**，并关闭 zigbee2mqtt 设备的 `retain` 选项。
- **旧数值**：zigbee2mqtt 的 `cache_state` 选项（默认开启）会使每条消息重复所有数值。若其中一个停止更新而其他仍在更新，Nova 无法察觉。
- **自有传感器**：设置 [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/)，并使用 `state` 触发器，以便重复发送相同的数值。

## 自行发送数据的电表

通过 MQTT 发送纯数字的电表无需家庭自动化：只需在 Nova 中输入其主题。Shelly Gen1 的示例：`shellies/<id>/emeter/0/power`。

zigbee2mqtt 也可以把每个数值单独发送到各自的主题。在其 `configuration.yaml` 中：

```yaml
advanced:
  output: attribute_and_json
```

然后使用类似 `zigbee2mqtt/zlinky/apparent_power`（标准模式下的三相：`total_apparent_power`）或 `zigbee2mqtt/zlinky/rms_current` 的主题。ZLinky 除非更改其 `measurement_poll_interval`，否则某些数值只每 600 秒读取一次：请检查所用的每个数值是否约每 30 秒到达一次。不要单独使用 `attribute`：Home Assistant 会停止更新。此设置适用于所有 Zigbee 设备，并使其消息数量约翻倍。主题应保持简短（最多 52 个字符）：必要时请重命名设备。

## Linky 与太阳能光伏板

用于太阳能充电时，**电网功率** 需要一个带正负号的数值：取用的电量**减去**送出的电量。切勿将两者分别发送到两个主题。

使用 zigbee2mqtt 中的 ZLinky 时，取用的电量为 `apparent_power`，送出的电量为 `injected_v_a`。在上方的自动化中，删除 `apparent_power` 的三行（`key`、`topic`、`factor`），使只有一个自动化发送 **电网功率**。然后添加以下自动化：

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

- 在设备页面上检查两个数值是否都存在。它们仅在 Linky 处于标准模式时存在。两者都必须约每 30 秒到达一次：参见[电表设置](#自行发送数据的电表)中的 `measurement_poll_interval`。
- **三相 Linky**：取用的电量使用 `total_apparent_power`。`apparent_power` 仅代表第 1 相。
- **电池优先，且电表不以 W 计量**：从送出的电量中减去 300。将 `payload` 行替换为：

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

若电池系统自带以 W 为单位、带正负号的电网读数，请改为将该读数作为 **电网功率** 发送。

## 电池功率

一个以 W 为单位的数值：电池为家里供电时为**正**，充电时为**负**。这也是 Home Assistant 能源仪表盘所用的正负号。若传感器的符号与此相反，请更改正负号。若为 kW，则乘以 1000。

若电池或逆变器自身通过 MQTT 发送纯数字，只需在 Nova 中输入其主题。否则，请使用下方的自动化。

## 供电动车使用的太阳能功率

当 **Nova 跟踪的数值** 为 **供电动车使用的太阳能功率** 时使用。Nova 直接使用该数值：不会扣除家里或电池的用电量。

- 若送入电网但电表未显示该功率，**光伏板的功率**即可满足需要。Nova 不会扣除家庭用电，因此可能会从电网取用更多电力。
- **送出受限或为零时**，切勿发送光伏板的功率：参见[零送出](#零送出)。

## 从 Home Assistant 发送电池和光伏板数值

将 `sensor.battery_power` 和 `sensor.solar_power` 替换为自己的传感器，并删除不需要的部分。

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

该自动化每 30 秒发送一次，但**仅在传感器本身仍在报告数值时**发送。切勿删除此检查：没有它，失效的传感器会显得仍在工作，而电动车会从电网取电充电。

测试方法：断开数据源，等待 3 分钟，并在 **测量** 中检查数值是否已停止到达。有些集成会将旧数值当作新数值继续提供；请勿使用此类传感器。仅在数值变化时才报告的传感器，在数值稳定时就不再发送，充电会暂停。

夜间关机的逆变器在此期间不会发送任何数据。Nova 会提示没有最近的数值：这属正常现象。

## 零送出

在零送出的情况下，未被利用的阳光不会显示在任何电表上。Home Assistant 必须计算电动车可以使用的功率，并将其作为 **供电动车使用的太阳能功率** 发送：

**光伏板当前可发出的功率 − 不含电动车的家庭用电 − 电池需要优先获得的功率 − 余量**

- **光伏板可发出的功率**：逆变器报告的潜在功率、此刻的太阳能预报，或屋顶光照传感器换算为瓦数的数值。光伏板当前实际产生的功率**不是**此项。
- **不含电动车的家庭用电**：电表会计入电动车。须扣除电动车的用电，否则充电会反复自行停止。
- **电池**：扣除电池应优先获得的功率。若要让电动车优先，则不扣除任何值。此处 Nova 会忽略其自身的 **家庭电池** 设置。
- **可接受的电网功率**：不要加入计算，Nova 会自行加入。
- **两台充电桩**：在两者之间分配功率。

Nova 会发布电动车的功率。请在 Home Assistant 的 `configuration.yaml` 中添加它，然后重启 Home Assistant。将 `nova/<device id>` 替换为 **MQTT** 页面中的**已发布数值的基础主题**：

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

保留 `force_update: true`：没有它，Home Assistant 不会记录保持不变的数值，下方的自动化便会停止发送。自有 MQTT 传感器同理。

然后是此自动化。将 `sensor.solar_possible_power` 和 `sensor.house_power` 替换为自己的传感器；若电动车的传感器名称不同，也请替换 `sensor.nova_charge_power`。三者都必须以 W 为单位。

`sensor.house_power` **不是**电网电表的数值。它是家里所有电器的用电量，无论来自何处（光伏板、电池或电网），包括电动车，但**不含**为电池充电的电量。

若名称有误，将不会发送任何内容，也不会显示错误信息。请检查 **测量** 中 **供电动车使用的太阳能功率** 是否显示数值。若没有，请在 Home Assistant 的状态列表中查找每个名称。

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

若电池应优先充电，`battery` 行可写成如下（在充满 95 % 之前为 2,000 W）：

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**预报**的变化频率低于每 90 秒一次。为其数据单独设置一个时限，略大于其两次更新之间的时间（若每小时更新一次，则为 `timedelta(minutes=70)`），并预留更大的余量。它仍只是估算值。

## 发送超限信号

可选。若电表能报告订购功率何时被超出，可使用此项。仅在开启用电保护时生效。Nova 如何处理它：参见[超限信号](load-shedding.md#超限信号)。

1. 在 **设置** > **测量** 中，打开 **其他测量**。在 **超限信号** 下选择 **来源**。若选择 MQTT，请输入 **MQTT 主题**，例如 `nova/meter/grid_overrun`。然后点按 **保存**。
2. 通过 MQTT 发送 `ON` 或 `OFF`（`true`/`false` 以及 `1`/`0` 也可以）。通过 HTTP 发送 `true`、`false`，若数值丢失则发送 `null`。
3. 检查该行是否显示 **是** 或 **否**，且时间较新。

规则：

- 信号须取自与电表数值**相同的消息**，并**与每个数值一同**发送，无论开启还是关闭。
- **切勿使用重复上一状态的定时器**：失效的电表会显得仍在工作。
- **不得为保留消息**。Nova 会忽略保留的信号。
- **只能有一个发送方**。若有两个，最后收到的消息生效。

在 Home Assistant 中，将此内容添加到[电表自动化](#home-assistant-自动化)的 `actions` 末尾。它适用于由 ZLinky 读取的标准模式 Linky（`status_register_breakout`、`depassement_ref_pow`）。对于其他电表，需在两处将 `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` 替换为 `trigger.payload_json.get('name')`，其中 `name` 是电表消息中“超限”数值的名称。该数值必须出现在每条消息中：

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

**通过 HTTP** 时，请将信号放在**单独的请求中**：若信号无法读取，功率数值仍能到达。使用[令牌](#令牌)以及[从 Home Assistant 发送](#从-home-assistant-发送)中的 `secrets.yaml`，在 `configuration.yaml` 的 `rest_command:` 下添加此命令，然后重启 Home Assistant：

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

然后添加此自动化，它会在电表的每条消息上运行：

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

## 电压

可选。它可使电量数据更准确，用电保护还借此将功率限值换算为安培。没有它时，Nova 使用 **设置** > **电气安装** 中的 **每相电压**。

请发送充电桩处**一相**的电压：欧洲约为 230 V，美国为 240 V。不要发送两相之间的 400 V，也不要发送美国墙壁插座的 120 V。

错误的数值会危及总断路器。单相情况下，若限值为 9000，家里用电 3000 W，230 V 时允许电动车使用 26 A。若主题发送的是 `120`，Nova 最多允许 50 A。

即使电表停止，Nova 也会保留最后收到的电压。

## 接收的功率限值

可选。家庭自动化可以降低用电保护的限值，例如在用电高峰时段。请在 **接收的功率限值** 中输入其使用的**主题**，而不是数字。

- Nova 采用此数值与自身限值中较低的那个。它绝不会提高限值。`0` 表示暂停充电。
- **通过 MQTT 发送时，请使用保留消息。** 每次重启以及每次保存 **MQTT** 或 **测量** 后，Nova 都会忘记该值，并立即重新获得保留消息。
- **通过 HTTP 发送时，每次变化发送一次**（`grid_power_limit_w`）。重启或保存后，在重新发送之前，只适用自身的限值。可以不时重新发送，以便更快恢复。
- 它永不过期：若要恢复正常，请发送正常的限值。

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

在 **用电保护** 的 **Nova 看到的情况** 下，**正在应用的功率限值** 随后会显示 `4,000 W`。

## 通过 HTTP 发送数值

若没有 MQTT Broker，或发送方更喜欢 HTTP，请使用此方式。数值、单位和正负号与 MQTT 相同。

1. [创建令牌](#令牌)。
2. 在 **设置** > **测量** 中，为每个要发送的数值将 **来源** 选为 **HTTP**，然后点按 **保存**。此后，每行会显示地址以及该数值的名称（即*字段*）。
3. 按下文方式发送数值。
4. 检查该行：它会显示数值及其时间。打开电热水壶：电网功率应增加约 2,000 W。

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` 是用于打开 Nova 页面的地址，最好使用其 IP 地址。充电桩会回复 `{"accepted":true}`。

| 字段 | 数值 |
|---|---|
| `grid_power_w` | 家里的功率，单位为 W 或 VA：从电网取电为正，送回电网为负 |
| `grid_current_l1_a`、`grid_current_l2_a`、`grid_current_l3_a` | 每相的安培数 |
| `grid_voltage_v` | 伏特，参见[电压](#电压) |
| `grid_power_limit_w` | 参见[接收的功率限值](#接收的功率限值) |
| `battery_power_w` | 正值：电池为家里供电；负值：电池充电 |
| `solar_power_w` | [供电动车使用的太阳能功率](#供电动车使用的太阳能功率) |
| `grid_overrun` | `true` 或 `false`：[超限信号](#发送超限信号) |

- **可以使用小数**：`2300.5`。纯数字，使用小数点，不加引号，也不带单位。
- **只用 W，绝不用 kW。** 对于 2.3 kW，请发送 `2300`。若发送 `2.3`，Nova 会认为家里只用了 2 W：用电保护将无法再保护总断路器。
- 一条消息中可以包含**多个数值**：`{"grid_power_w": 2300, "grid_voltage_v": 231}`。若其中一个被拒绝，则全部不接收。
- **数值丢失**：发送 `null`，例如 `{"grid_power_w": null}`。Nova 会立即做出反应，如同电表已停止。最后的电压和接收的功率限值仍继续使用。
- **发送频率**：与 MQTT 相同，按固定间隔发送，例如每 30 秒一次，且只发送最新数值。数值停止后，Nova 会在 **用电保护** 中设定的延迟之后，执行所选的电表停止时的操作。
- **充电桩固件更新期间**，消息可能会被拒绝。请在下一条消息中发送新的数值。切勿保留旧数值以便稍后发送。

### 令牌

令牌是一串很长的秘密字符串，允许发送方向充电桩提供数值。

1. 打开 **设置** > **访问**。在 **HTTP 令牌** 下，点按 **创建令牌**。
2. 输入安装人员密码并确认。
3. 立即点按 **复制**：令牌只显示一次。

- 所有发送方共用**一个令牌**，且不会过期。重启或更改密码后仍然有效。恢复出厂设置会将其删除。
- 它**只能发送数值**。不能更改设置，也不能控制充电。
- 若令牌丢失或可能已被他人看到，请**更换令牌**。旧令牌会立即失效：须将新令牌交给每个发送方。
- 不再使用 HTTP 时，请**撤销令牌**。已收到的数值会逐渐过期，如同发送方已停止。最后的电压和最后接收的功率限值仍会继续使用，直到重启或保存设置。

HTTP **未加密**：本地网络上的任何人都可以读取令牌、重放令牌，或发送错误数值。仅在可信的网络上使用，切勿向互联网开放。

### 从 Home Assistant 发送

此方式每 30 秒发送一个传感器的数值，原样不变。将令牌放入 `secrets.yaml`，位于 `Bearer` 一词之后：

```yaml
nova_authorization: "Bearer <token>"
```

在 `configuration.yaml` 中添加，然后重启 Home Assistant：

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

然后添加此自动化：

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

- 该命令原样发送 `sensor.grid_power`：它必须**以 W 为单位**，且正负号须符合上表。若不符合，请将 `payload` 的**最后一行整行**替换为符合的一行：
  - 若为 kW：`{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - 若为 W，但正负号相反：`{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - 若为 kW **且**正负号相反：`{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- 状态为 `unavailable` 或 `unknown` 的传感器会以 `null` 发送。
- 不再报告的传感器**不会被发送**：旧数值绝不会显得是新的。切勿删除此检查。
- `mode: single` 在上一条消息仍在途中时，绝不会开始第二条消息；`timeout: 5` 会在 5 秒后放弃。
- **若要发送另一个数值**，请以同样方式创建第二个命令和第二个自动化，使每个传感器各自进行检查。功率限值除外：它是每次变化时发送一次，而非每 30 秒发送一次。

充电桩拒绝消息时，Home Assistant 不会显示错误：请在 Home Assistant 的 **设置**（Settings） > **系统**（System） > **日志**（Logs） 中查找 `Status code`，并参见[故障排除](troubleshooting.md#values-sent-over-http)。

## 数值延迟

有些电表发送安培数的时间晚于瓦数，这会无故减慢或暂停充电。检查方法：在电动车未充电时：

1. 在 **测量** 中观察功率和电流。
2. 打开电热水壶，一分钟后再关闭。
3. 安培数乘以约 230 应与瓦数同步变化（三相时，将三相相加）。

若安培数滞后，请将 **每相电流限值（A）** 留空，只使用功率限值。此时三相中任何一相都得不到单独保护。

## 若设置丢失

若 Nova 显示 **MQTT 设置无法读取**，则 MQTT 已关闭，设置已丢失。请重新输入 **MQTT** 设置并保存，然后重新输入 **测量** 中的所有主题。切勿忘记 **接收的功率限值**：没有它，只适用自身的限值，而且不会有任何提示。

## 更多详情

**保留数值。** 请保持 **使用保留数值** 关闭。保留消息可能已是数小时前的。关闭时，Nova 会忽略它，并将其计入 **已忽略的消息**。开启时，Nova 会将其显示为“保留消息，测量时间未知”；对于用电保护，它只能降低电流。无论是否开启，**接收的功率限值** 都会被接受。

**主题。** 不得含 `+` 或 `#`，两端不得为 `/`，开头不得为 `$`，且每个主题只能使用一次。不得位于 Nova 自身的**已发布数值的基础主题**之下（除非已更改，否则为 `nova/<device id>`）。Nova 会在 `<base>/availability` 上发布 `online` 或 `offline`。

**无电表时的测试。** 若在 L1 行中填写 `nova/meter/grid_current_l1`，以下命令将显示 `12.5 A`：

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

若 Broker 要求密码，请在测试命令中添加 `-u <user> -P <password>`。
