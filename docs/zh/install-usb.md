[English](../en/install-usb.md) · [所有指南](README.md)

# 通过 USB 安装 Nova

适用于全新的板，或充电桩不再响应的情况。如果您的充电桩显示其网页，则无需 USB：可以[通过网页更新](user-guide.md#更新-nova)，也可以[从原始固件切换](switch-to-nova.md#安装-nova)。

> **危险：市电电压。** Wi-Fi 板位于充电桩内部。必须由合格的电工先切断断路器，再取出该板，**之后**才能连接电脑。

本页面适用于 **OpenEVSE WiFi V1** 板：没有彩色屏幕，也没有网线接口。Nova 无法用于其他板。

## 两种安装方式

| | 全新安装 | 更新 |
|---|---|---|
| 适用于 | 全新的板、其他固件、无法启动的板 | 已经装有 Nova 的板 |
| 您的设置 | **全部清除**，包括 Wi-Fi | 保留 |
| 要使用的文件 | 以 `usb-4mb.bin` 或 `usb-16mb.bin` 结尾 | 文件名中不含 `usb` 的那个 |

如果不确定，请先尝试更新：它不会清除任何设置。如果 Nova 仍然无法启动，再进行全新安装。

## 连接板

您需要一台电脑和一个 USB 转串口适配器。**请将适配器设为 3.3 V。** 如果您的适配器只能输出 5 V，板的电源引脚也可以接受 5 V。

1. 将适配器连接到板上：TX 接 RX，RX 接 TX，地线（GND）接地线，再接上电源。
2. 让板进入安装模式：**按住 `GPIO0` 按钮**，按下并松开 `RESET`，然后松开 `GPIO0`。

如果电脑没有收到回应，请重做第 2 步。每条命令之前都可能需要这样做。

## 使用浏览器

最简单的方法，无需安装任何软件：在电脑上用 Chrome、Edge 或 Opera 打开 **[Nova 安装页面](https://kipk.github.io/openevse-nova/install/)**。它会识别板的内存，选取正确的文件，并提供两种安装方式。

1. 勾选安全确认框，然后按 **选择端口并连接**，并选择适配器的端口。
2. 选择 **更新，保留我的设置** 或 **全新安装**。
3. 等待显示 **完成**，期间不要拔下任何东西：最多约四分钟。

如需重新连接，请先让板再次进入安装模式。

## 使用命令

### 1. 安装 esptool

[esptool](https://github.com/espressif/esptool) 是芯片制造商提供的工具。请使用 5 或更高版本：

- **Windows、Mac、Linux**：从 [esptool 发布页面](https://github.com/espressif/esptool/releases)下载，解压后在其文件夹中打开终端；
- **或者使用 Python**：`pip install esptool`。

如果您是下载的，请在 Windows 上输入 `.\esptool` 代替 `esptool`，在 Mac 和 Linux 上输入 `./esptool`。

### 2. 查看板

```bash
esptool flash-id
```

查看 **Detected flash size** 这一行：`4MB` 或 `16MB`。如果 esptool 选错了端口，请加上您的端口：Windows 上为 `esptool --port COM5 flash-id`，Linux 上为 `esptool --port /dev/ttyUSB0 flash-id`。

### 3. 安装

从 [Nova 发布页面](https://github.com/KipK/openevse-nova/releases)获取文件，并将下面的文件名替换为您的文件名。

**全新安装：板上的全部内容都会被清除。**

4 MB 的板：

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

16 MB 的板：

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**更新：保留您的设置。** 两种板使用相同的两条命令，顺序如下：

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

第一条写入 Nova。第二条告诉板启动此版本，而不是之前的版本。

按下回车前请检查地址：文件放错位置会导致板无法启动。出现这种情况时，您随时可以进行全新安装。

## 装回板

1. 拔下适配器。
2. 断路器仍处于断开状态时，由电工将板装回，合上充电桩外壳，然后接通电源。
3. 全新安装后，请进行[首次设置](installation.md#首次设置)。更新后，照常打开 Nova。

## 出现问题时

| 您看到的情况 | 应该怎么做 |
|---|---|
| `Failed to connect`，或无回应 | 让板重新进入安装模式。检查 TX 和 RX 是否交叉连接 |
| 端口被占用或找不到 | 关闭其他正在使用该端口的程序。尝试另一根 USB 线：有些线只能供电 |
| 写入过程中线缆脱落 | 重新执行同一安装。不会造成永久性损坏 |
| 16 MB 文件被拒绝 | 板是 4 MB：请使用 `usb-4mb.bin` 文件 |
| 16 MB 的板只保留三种附加语言 | 它装的是 4 MB 文件。只有用 `usb-16mb.bin` 文件进行全新安装才能改变这一点 |
