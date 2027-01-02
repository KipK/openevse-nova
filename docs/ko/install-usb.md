[English](../en/install-usb.md) · [모든 안내서](README.md)

# USB로 Nova 설치하기

새 보드이거나 충전기가 더 이상 응답하지 않을 때 써요. 충전기가 웹 페이지를 보여준다면 USB는 필요 없어요. [페이지에서 업데이트](user-guide.md#nova-업데이트)하거나 [원래 펌웨어에서 전환](switch-to-nova.md#nova-설치하기)하세요.

> **위험: 고압 전기, 감전 위험.** Wi-Fi 보드는 충전기 안에 있어요. 컴퓨터에 연결하기 **전에**, 자격을 갖춘 전기 기사가 차단기를 끄고 보드를 꺼내야 해요.

이 페이지는 **OpenEVSE WiFi V1** 보드용이에요. 컬러 화면도 네트워크 소켓도 없어요. Nova는 다른 보드에서는 작동하지 않아요.

## 설치 방법 두 가지

| | 새로 설치 | 업데이트 |
|---|---|---|
| 용도 | 새 보드, 다른 펌웨어, 켜지지 않는 보드 | 이미 Nova가 있는 보드 |
| 설정 | **모두 지워져요**, Wi-Fi 포함 | 유지돼요 |
| 가져갈 파일 | `usb-4mb.bin` 또는 `usb-16mb.bin`으로 끝나는 파일 | 이름에 `usb`가 없는 파일 |

확실하지 않으면 업데이트를 먼저 해 보세요. 설정을 지우지 않아요. Nova가 그래도 시작하지 않으면 새로 설치하세요.

## 보드 연결하기

컴퓨터와 USB-시리얼 어댑터가 필요해요. **어댑터를 3.3 V로 설정하세요.** 어댑터가 5 V만 준다면, 보드의 전원 핀에는 5 V를 연결해도 돼요.

1. 어댑터를 보드에 연결하세요: TX는 RX에, RX는 TX에, 그라운드(GND)는 그라운드에, 그리고 전원을 연결하세요.
2. 보드를 설치 모드로 만드세요: **`GPIO0` 버튼을 누른 채로** `RESET`을 눌렀다 놓고, 그다음 `GPIO0`을 놓으세요.

컴퓨터가 응답을 찾지 못하면 2단계를 다시 하세요. 명령을 실행할 때마다 필요할 수도 있어요.

## 브라우저로 하기

아무것도 설치할 필요 없는 가장 쉬운 방법이에요. 컴퓨터에서 Chrome, Edge 또는 Opera로 [**Nova 설치 페이지**](https://kipk.github.io/openevse-nova/install/)를 여세요. 보드의 메모리를 알아보고, 맞는 파일을 고르고, 두 가지 방법을 모두 보여줘요.

## 명령으로 하기

### 1. esptool 설치하기

[esptool](https://github.com/espressif/esptool)은 칩 제조사의 도구예요. 버전 5 이상을 쓰세요:

- **Windows, Mac, Linux**: [esptool 릴리스 페이지](https://github.com/espressif/esptool/releases)에서 내려받고, 압축을 풀고, 그 폴더에서 터미널을 여세요.
- **또는 Python으로**: `pip install esptool`.

내려받았다면 Windows에서는 `esptool` 대신 `.\esptool`을, Mac과 Linux에서는 `./esptool`을 입력하세요.

### 2. 보드 살펴보기

```bash
esptool flash-id
```

**Detected flash size** 줄을 읽으세요: `4MB` 또는 `16MB`예요. esptool이 잘못된 포트를 고르면 자신의 포트를 덧붙이세요. Windows에서는 `esptool --port COM5 flash-id`, Linux에서는 `esptool --port /dev/ttyUSB0 flash-id`예요.

### 3. 설치하기

[Nova 릴리스 페이지](https://github.com/KipK/openevse-nova/releases)에서 파일을 받고, 아래 이름을 자신의 파일 이름으로 바꾸세요.

**새로 설치: 보드의 모든 것이 지워져요.**

4 MB 보드라면:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

16 MB 보드라면:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**업데이트: 설정이 유지돼요.** 두 보드 모두 같은 명령 두 개를 이 순서대로 실행하세요:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

첫 번째 명령은 Nova를 기록해요. 두 번째 명령은 보드에 이전의 것이 아니라 이 버전을 시작하라고 알려 줘요.

Enter를 누르기 전에 주소를 확인하세요. 파일이 잘못된 자리에 있으면 보드가 시작하지 못해요. 그럴 때도 언제든지 새로 설치할 수 있어요.

## 보드 다시 넣기

1. 어댑터를 뽑으세요.
2. 차단기가 여전히 꺼진 상태에서, 전기 기사가 보드를 다시 넣고 충전기를 닫은 다음, 전원을 켜요.
3. 새로 설치한 뒤에는 [첫 설정](installation.md#첫-설정)을 하세요. 업데이트한 뒤에는 평소처럼 Nova를 여세요.

## 문제가 생기면

| 보이는 것 | 할 일 |
|---|---|
| `Failed to connect`, 또는 응답 없음 | 보드를 다시 설치 모드로 만드세요. TX와 RX가 엇갈려 연결되었는지 확인하세요 |
| 포트가 사용 중이거나 찾을 수 없음 | 포트를 쓰는 다른 프로그램을 닫으세요. 다른 USB 케이블을 써 보세요. 어떤 케이블은 전력만 전달해요 |
| 기록하는 중에 케이블이 빠짐 | 같은 설치를 다시 시작하세요. 영구적으로 망가지는 것은 없어요 |
| 16 MB 파일이 거부됨 | 보드는 4 MB예요. `usb-4mb.bin` 파일을 쓰세요 |
| 16 MB 보드가 추가한 언어를 세 개만 보관함 | 4 MB 파일이 설치되어 있어요. `usb-16mb.bin` 파일로 새로 설치해야만 바뀌어요 |
