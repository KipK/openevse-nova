[English](../en/home-assistant.md) · [所有指南](README.md)

# Home Assistant 中的 Nova

Home Assistant 可以显示充电桩，并在允许的情况下控制它。开启之前，不会添加任何内容。

本页介绍如何在 Home Assistant 中显示充电桩。若只想在不使用 MQTT 的情况下发送电表或车辆数值，请参见[通过 HTTP 发送数值](home-meter.md#通过-http-发送数值)。

## 开启

需要 Home Assistant 及其 **MQTT** 集成，并且 Nova 要[连接到同一个 Broker](home-meter.md#连接-broker)。

1. 在 Nova 中，用安装人员密码打开 **设置** > **MQTT**。
2. 勾选 **Home Assistant**，然后点按 **保存**。
3. 在 30 秒内，Home Assistant 会在 **设置**（Settings） > **设备与服务**（Devices & services） > **MQTT** 下显示一个新设备，其名称与充电桩相同。

若要从 Home Assistant 控制充电桩，还需勾选 **接受命令**。**任何能在 Broker 上发布消息的人都可以控制充电。** 请让 Broker 留在家庭网络中，并设置密码。还可以[加密连接](home-meter.md#加密连接)。

若开启了用电保护或太阳能充电，请先阅读[此处](#更改设置前)，再保存。

## 仪表板卡片

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) 可以在仪表板上显示充电桩并控制它：状态、功率、电流限值、模式、Boost 以及充电限值。选择充电桩后，卡片会自动找到其余项目。

<img src="../images/home-assistant-card.png" alt="卡片：太阳能充电 2.5 kW，电池 64%，限值 80%，电流滑块、模式、暂停和 Boost" width="320">

需要 Home Assistant 2026.11 或更高版本，安装时还需要管理员账户。

1. 在 Home Assistant 中，打开 **设置**（Settings） > **Marketplace** > **从链接添加**（Add from link）。
2. 粘贴 `https://github.com/KipK/openevse-nova-card`，添加后安装 **OpenEVSE Nova Card**。
3. 重新加载页面。在仪表板上添加 **OpenEVSE Nova** 卡片，并选择充电桩。

未勾选 **接受命令** 时，卡片只显示信息。若要阅读说明，或出现问题，请参阅[卡片指南](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md)。

## 会显示哪些项目

这些名称均为英文，与 Home Assistant 使用的语言无关。充电桩没有电源或网络时，它们都会显示为不可用。

- **Charge**：Charge enabled、Status、Charging、Problem、Vehicle connected、Pause reason、Resumes in、Closed gates、Fault code、Controller link、Warnings、Current、Power、Voltage、Temperature、Session energy、Session charging time、Total energy、Wi-Fi signal。
- **限值和模式**：Charging mode、Current limit、Temporary limit、Temporary limit left、Permitted current、Limited by、Installer maximum、Boost、Boost time、Session limit、Session energy limit、Session energy limit used、Session time limit、Session time limit used、Session limit reached。
- **开启太阳能充电时**：Solar state、Solar reason、Solar hold left、Solar current、Solar power for the car、Battery power。
- **开启用电保护时**：Load shedding state、Load shedding reason、Load shedding current、Load shedding power limit。
- **二者之一开启时**：Grid power。
- **使用[车辆主题](vehicle.md)时**：Vehicle battery、Vehicle range、Vehicle charge time left、Vehicle charge limit，以及两个设置 Session battery limit 和 Session range limit。
- **[需要感应卡](badges.md)时**：Badge access、Start without badge allowed。从不显示感应卡的名称或编号。
- **开启定时计划时**：In a schedule slot、Schedule goal reached、Schedule goal、Next schedule change、Schedule slots。时段须在 Nova 中修改，而非在 Home Assistant 中。

在需要手动操作才能恢复充电时，**Charge enabled** 为关闭状态：模式为关闭、暂停、被其他因素停止、已达到本次充电限值，或车辆[正在等待开始](user-guide.md#start-each-charge-yourself)。Nova 只是在等待（例如等待定时或阳光）时，它保持开启。

**Current limit** 是所设定的值。**Permitted current** 是 Nova 当前允许的电流，**Limited by** 说明原因。**Current** 是车辆实际取用的电流。

**Total energy** 可以添加到能源仪表盘中。

## 示例：充电停止时收到通知

新建一个自动化，以 YAML 方式打开并粘贴以下内容。将两个实体 ID 替换为自己的：在设备页面上点击 **Charging**，再点击齿轮图标，然后复制 **实体标识符**（Entity ID）。对 **Session energy** 执行同样的操作。将 `notify.mobile_app_my_phone` 替换为自己的手机。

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

## 接受命令

勾选 **接受命令** 后，还可以使用以下功能：

- **Charge enabled** 变为开关：关闭即暂停，开启即恢复。若 Nova 拒绝恢复，开关保持关闭，**Command refused** 会说明原因。不要使用会不断开启它的自动化：这样会清除已达到的本次充电限值，充电会再次开始。若充电桩有故障，请以 **Status** 为准，而非此开关。若充电桩需要感应卡，则只有在允许[无卡启动](badges.md#无卡启动)时才会开始充电。
- 按钮：**Boost until unplugged**、**Stop Boost**、**Clear session limit**。
- **Temporary limit command**：电流（单位 mA）、一个空格、时长（单位秒，1 分钟至 24 小时）。`8000 7200` 表示 8 A 持续 2 小时。`0` 表示取消。必须已设置充电桩时钟。此栏可能显示最近发送的命令，即使它被拒绝也一样：请在 **Temporary limit** 和 **Temporary limit left** 中查看结果。
- **Command refused**：一个事件，说明命令未被执行的原因。

有五个数值可作为可调设置：**Charging mode**（列表）、**Current limit**（从 6 A 到安装最大值）、**Boost time**、**Session energy limit** 和 **Session time limit**。对于后三项，`0` 表示无。否则，Boost 时长至少为 15 分钟，电量至少为 1 kWh，时间至少为 5 分钟。若安装最大值低于 6 A，则无法更改 **Current limit**。

使用[车辆主题](vehicle.md)时，**Session battery limit**（%）和 **Session range limit**（km 或 mi）会在达到该值时停止充电。`0` 表示无。Nova 没有车辆数值时，会拒绝该限值。勾选或取消勾选 **接受命令** 也会替换这两项。

Nova 的限值和安装人员设置的限值仍然有效。任何安装人员设置都无法通过此处更改。

**勾选或取消勾选 接受命令 时**，这五项以及 **Charge enabled** 会被新的实体取代。为它们设置的名称和使用它们的自动化都会丢失：之后请检查自动化。因此请尽早决定。

### 带两个滑块的临时限值

新建一个脚本，以 YAML 方式打开并粘贴以下内容。将 ID 替换为 **Temporary limit command** 实体的 ID，并将 `16` 替换为自己的最大值。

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

运行时，Home Assistant 会询问电流和时长。

## 使用建议

- **命令可能丢失**，且不会有任何提示，例如在保存 **MQTT** 设置期间。发送重要命令后，请检查 **Status**。网络不佳时，命令最多可能延迟 45 秒才到达。
- **[添加语言](user-guide.md#choose-your-language)会使 MQTT 停止**，最长 30 秒。充电桩会显示为不可用，在此期间发送的命令会丢失。
- **不要反复发送同一个本次充电限值。** 每次都会从零开始计算，因此限值可能永远无法达到。
- **不要一直更改模式或电流限值**（例如整天每隔几秒或几分钟更改一次）。每次更改都可能写入充电桩的存储器，而存储器会磨损。
- **若停止命令被拒绝**（**Command refused** 显示 `busy` 或 `outcome_unknown`），请检查 **Status**。若车辆仍在充电，请重新发送。
- 若自行发布命令，切勿设置 `retain`。Nova 会忽略保留的命令，但使用 MQTT 3.1.1 时，旧命令可能会被当作新命令再次出现，例如两个 Broker 相互连接时。

## 更改设置前

保存 **MQTT** 设置（包括这两个勾选框）会使 Nova 忘记电表数值并重新连接。开启用电保护时，充电会暂停或降至 6 A，具体取决于设置，直到收到新数值为止。这可能需要一分钟以上。太阳能充电也会如此。请选择无关紧要的时间进行保存。

## 若 Broker 设有访问规则

使用 Mosquitto 插件且采用默认设置时，可跳过本节。

将 `nova/garage` 替换为 **MQTT** 页面中的 **已发布数值的基础主题**。Nova 需要：

- 写入 `nova/garage/#` 和 `homeassistant/#`；
- 读取 `nova/garage/set/+`（命令）和 `homeassistant/status`；
- 读取[测量主题](home-meter.md#选择测量项目)和[车辆主题](vehicle.md#broker-拒绝访问时)（如果使用）。

对于 Mosquitto 访问文件：

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

若命令没有任何效果，请检查是否允许读取 `set/+`。Mosquitto 不会为此给出任何提示；某些其他 Broker 会使 Nova 页面显示“Broker 不允许命令通过。”。测量仍然有效。若连接反复断开，请取消勾选这两个框，或更正规则。

使用 MQTT 3.1.1 时，命令主题上超过 512 字节的消息会切断连接。若该消息是保留消息，请在 Broker 上将其删除。

`nova/garage/set/` 下的命令主题包括：`mode`、`current_limit_ma`、`temporary_limit`、`boost_s`、`session_limit_wh`、`session_limit_s`、`session_limit_soc_pct`、`session_limit_range`、`charge_enabled`（发送 `ON` 恢复，`OFF` 暂停），以及 `boost`、`stop_boost`、`clear_session_limit`（发送 `PRESS`）。`mode` 可取 `normal`、`off`、`solar` 或 `scheduled`。其余主题接受名称结尾所示单位（mA、s、Wh、%）的整数；`session_limit_range` 采用为续航所选的单位（km 或 miles）；`temporary_limit` 接受 mA、一个空格、秒。

## 删除全部内容

1. 保持 MQTT 开启。在 **设置** > **MQTT** 中，取消勾选 **Home Assistant**（以及 **接受命令**），然后点按 **保存**。
2. 等待 30 秒：该设备会从 Home Assistant 中移除。

若设备仍然存在（期间充电桩重启过），请勾选 **Home Assistant** 并保存，然后取消勾选并再次保存。

若先关闭了 MQTT、更换了 Broker、更换了充电桩或将其恢复出厂设置，请在 Home Assistant 中删除该设备：**设置**（Settings） > **设备与服务**（Devices & services） > **MQTT**，打开该设备，然后在其菜单中点按 **删除**（Delete）。
