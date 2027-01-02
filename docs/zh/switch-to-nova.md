[English](../en/switch-to-nova.md) · [所有指南](README.md)

# 切换到 Nova

您的 OpenEVSE 充电桩是否已有网页？您可以通过浏览器在其上安装 Nova。无需打开或拆卸任何部件，并且您可以[恢复原始固件](#恢复原始固件)。

**您当前的设置不会被保留。** 开始之前，请先记下这些设置。

[能否在我的充电桩上使用？](#能否在我的充电桩上使用) · [有哪些变化](#有哪些变化) · [安装 Nova](#安装-nova) · [恢复原始固件](#恢复原始固件) · [通过 USB 安装](#通过-usb-安装-nova)

## 能否在我的充电桩上使用？

打开充电桩当前的网页，然后进入 **Settings**（设置）> **Firmware**（固件）。查看两行内容：

| 行 | 您需要的内容 |
|---|---|
| **Device Build Environment**（设备构建环境） | `openevse_wifi_v1` 或 `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware**（OpenEVSE 固件版本） | **8.2.3 或更高版本** |

不同版本中的名称可能会略有不同。

- **第一行的名称不同？** Nova 不适用。配有大型彩色触摸屏或网络（以太网）接口的充电桩即属此类。
- **第二行的数字较小？** 请先更新充电桩的控制器。[原因如下](installation.md#安装-nova-前)。

## 有哪些变化

您会找回大部分主要功能，只是有时名称不同：

| 原有功能 | 在 Nova 中 |
|---|---|
| Eco mode（节能模式）、Solar Divert（太阳能分流） | [**太阳能** 模式](solar-charging.md) |
| Current Shaper（电流调节器） | [**用电保护**](load-shedding.md) |
| Charge Manager（充电管理器）、定时规则 | [**定时** 模式](scheduled-charging.md) |
| Session limit（本次充电限值） | [按时间、电量、电池或续航设置的限值](user-guide.md#按时间或电量结束本次充电) |
| RFID 感应卡 | [感应卡](badges.md)，需要重新添加 |
| Home Assistant 的 OpenEVSE 集成 | [通过 MQTT 自动发现](home-assistant.md)，并配有专用卡片 |

**Nova 不提供** OCPP、Emoncms、与 Tesla 账户的直接连接、多台充电桩之间的电流共享，或内置的 HTTPS。若您必须使用其中任何一项，请保留原始固件。

**您的自动化需要重新制作。** 原有的 Home Assistant 集成、MQTT 主题和 API 无法与 Nova 配合使用。

## 安装 Nova

### 1. 记下您的设置

截图即可：

- 最大电流，以及充电桩是单相还是三相；
- Wi-Fi 的名称和密码；
- MQTT Broker 的地址和用户名，以及电表的主题；
- 您的充电时段。

充电历史不会被保留。如需保留，请先下载。

### 2. 下载 Nova

在 [Nova 的 Releases 页面](https://github.com/KipK/openevse-nova/releases)上，选择文件名中**不含** `usb` 的 `.bin` 文件。所有受支持的充电桩都使用同一个文件。

### 3. 安装

1. **拔出车辆。**
2. 在充电桩当前的网页上，打开 **Settings**（设置）> **Firmware**（固件）。
3. 在 **Firmware update**（固件更新）下选择文件，然后点按 **Install firmware**（安装固件）。
4. **在不切断电源**的情况下等待两分钟。旧网页将停止响应：这是正常现象。

### 4. 设置充电桩

此时会出现一个新的 Wi-Fi 网络，名称为 `nova-` 加六个字符，密码为 `openevse`。请连接该网络，并按照[首次设置](installation.md#首次设置)操作。

> **请设置正确的电路最大电流**，即您之前记下的数值。若不确定，请咨询电工。

然后恢复您原有的设置：[电表](home-meter.md)、[用电保护](load-shedding.md#快速设置)、[太阳能](solar-charging.md#快速设置)、[定时](scheduled-charging.md)、[感应卡](badges.md#添加感应卡)。

若要保留您的电量总计，请打开 **设置** > **电量计数**，然后点按 **导入控制器总量**。

### 5. 试用

插上车辆并开始充电。在 **充电** 屏幕上检查 **允许的最大值** 是否为您预期的数值。

### 没有出现 `nova-` 网络？

| 您看到的内容 | 发生了什么 | 应该怎么做 |
|---|---|---|
| 旧网页仍能响应 | 文件未成功安装 | 检查文件并重试 |
| 重新出现 `OpenEVSE_` 网络 | Nova 未能启动，充电桩已恢复原有固件 | 连接该网络，密码为 `openevse`，然后重新输入您的设置。之后即可重试 |
| 5 分钟后毫无反应 | 充电桩可能未重新启动 | 在断路器上断电一分钟，然后再通电。若仍无反应，还可以使用 [USB](#通过-usb-安装-nova) |

## 恢复原始固件

Nova 的设置将会丢失：若您以后可能换回 Nova，请[将设置保存到文件](installation.md#保存和恢复设置)。

1. 从[原始固件的 Releases 页面](https://github.com/OpenEVSE/openevse_esp32_firmware/releases)下载固件。选择您原来使用的版本：`openevse_wifi_v1.bin` 或 `openevse_wifi_v1_16mb.bin`。
2. **拔出车辆。** 车辆插着时，Nova 会拒绝安装。
3. 在 Nova 中，打开 **设置** > **固件**，并选择该文件。
4. 点按 **检查安装**。Nova 会提醒您此固件来自其他项目：请确认。
5. 等待 `OpenEVSE_` 网络出现（密码为 `openevse`），然后重新设置充电桩。

原始固件有其自身的保护功能和限值：在充电前请检查最大电流。

## 通过 USB 安装 Nova

仅适用于全新的板，或充电桩已无法响应的情况。

> **危险：市电电压。** Wi-Fi 板位于充电桩内部。必须由合格的电工先切断断路器，再取出该板，**之后**才能连接电脑。

您需要一个 **3.3 V** 的 USB 转串口适配器，以及 [esptool](https://github.com/espressif/esptool) 程序。

**1. 确定您的板型。** 板上的内存为 4 MB 或 16 MB：

```bash
esptool flash_id
```

查看 **Detected flash size**（检测到的闪存大小）这一行。

**2. 选择对应的文件**，下载自 [Nova 的 Releases 页面](https://github.com/KipK/openevse-nova/releases)：

| 检测到的闪存大小 | 文件名以此结尾 |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. 安装。** 将文件名替换为您的文件：

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**板上的全部内容都会被擦除**，包括设置。请将板装回，接通电源，然后进行[首次设置](installation.md#首次设置)。

**是否把 4 MB 的文件装到了 16 MB 的板上？** Nova 可以运行，但只能保留三种附加语言，而非全部。只有通过 USB 重新安装才能改变这一点：从网页进行的更新从不改变内存的划分方式。16 MB 的文件无法装入 4 MB 的板：esptool 会拒绝它。
