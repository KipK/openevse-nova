[English](../en/home-meter.md) · [모든 안내서](README.md)

# 전기 계량기를 Nova에 연결하기

이 안내서는 홈 자동화를 설정하는 분을 위한 내용이에요. 설정을 바꾸지 않고 충전을 이해하려면 [전력 조절](load-shedding.md)이나 [태양광 충전](solar-charging.md)을 보세요.

> 전력 조절이나 태양광 충전을 켜기 전에 값을 확인하세요.

홈 자동화는 값을 두 가지 방법으로 보낼 수 있어요. **MQTT**로 보내거나, 브로커 없이 **HTTP**로 보내요. **설정**에서 설치자 비밀번호로 [MQTT를 연결](#브로커에-연결하기)하거나 [HTTP용 토큰을 만든](#http로-값-보내기) 다음, [측정을 고르세요](#측정-고르기). **전력 조절**이나 **태양광**으로 넘어가기 전에 값이 정기적으로 도착하는지 확인하세요.

## 어떤 예시가 내 설정에 맞나요?

- [이미 MQTT로 숫자를 보내는 계량기](#스스로-보내는-계량기)
- [Home Assistant의 Linky](#home-assistant-자동화)와 [태양광 패널을 위한 변경](#태양광-패널이-있는-linky)
- [Home Assistant의 가정용 배터리나 태양광 패널](#home-assistant에서-배터리와-패널-값-보내기)
- [내보내기가 0인 태양광](#제로-내보내기)
- [MQTT 없이 HTTP로 보내기](#http로-값-보내기)
- ["한도 초과"라고 말하는 계량기](#한도-초과-신호-보내기)

**MQTT**는 기기들이 메시지를 주고받게 해요. **브로커**가 메시지를 전달해요. 각 값에는 이름이 있고, 그 이름이 **토픽**이에요. 예: `nova/meter/grid_power`. 브로커는 **유지된** 메시지를 저장했다가, 연결할 때 다시 보내요.

## 브로커에 연결하기

1. **설정** > **MQTT**를 열고 **MQTT 사용**을 체크하세요.
2. **브로커 호스트 (IP 주소 또는 DNS 이름, .local 제외)** 칸에 예를 들어 `192.168.1.10`을 입력하고, **브로커 포트**(대부분의 집에서는 `1883`)를 입력하세요. Mosquitto 애드온을 쓴다면 호스트는 Home Assistant의 주소예요.
3. 브로커가 요구하면 **사용자**와 **비밀번호**를 입력하세요.
4. 나머지 칸은 그대로 두고 **저장**을 누르세요. 나중에 브로커 주소나 포트를 바꾼다면 비밀번호를 다시 입력하세요(또는 지우세요). Nova는 새 주소에 비밀번호를 스스로 보내지 않아요.

**연결**에 `연결됨`이 나타나야 해요. **마지막 오류**에 `브로커의 응답을 읽을 수 없어요.`가 나오면, **프로토콜**에서 **MQTT 3.1.1**을 고르세요.

## 연결 암호화하기

암호화가 없으면 네트워크의 누군가가 브로커 비밀번호와 값을 읽을 수 있어요. 네트워크를 다른 사람들도 쓰거나 브로커가 집 밖에 있다면 암호화를 켜세요. 신뢰하는 집 네트워크라면 없이도 괜찮아요. 브로커는 **TLS 1.3**을 제공해야 해요. Home Assistant의 Mosquitto 애드온은 인증서가 생기면 이를 제공해요.

Nova는 연결하기 전에 브로커의 인증서를 확인해요. Nova에 무엇을 줘야 할지는 그 인증서가 어디서 왔는지에 따라 달라요.

| 브로커의 인증서 | Nova에서 고를 파일 |
|---|---|
| Let’s Encrypt | 없음 |
| 다른 공인 기관(ZeroSSL, Sectigo, DigiCert…) | 그 기관의 **루트** 인증서 |
| 직접 만든 것 | 직접 만든 기관의 인증서, 아래의 `ca.crt` |

인증서를 하나 주고 나면 Nova는 다른 것은 받지 않아요. 그 뒤로는 Let’s Encrypt 인증서도 거부되며, 인증서를 제거할 때까지 그래요.

**브로커에 이미 Let’s Encrypt 인증서가 있다면**(예: Home Assistant 주소의 인증서): Nova에서 그 이름을 브로커 호스트로 입력하고, **암호화 연결 (TLS)** 항목을 체크하세요. MQTT 비밀번호가 있다면 다시 입력하세요(포트가 바뀌어요). 그다음 **저장**을 누르세요. 고를 파일은 없어요. 그 이름은 집 네트워크에서도 브로커로 이어져야 해요.

**인증서가 다른 공인 기관에서 왔다면**: 그 기관의 웹사이트에서 루트 인증서를 내려받으세요. 인증서와 함께 `root`나 `CA` 같은 이름으로 들어 있기도 해요. Nova에서는 Let’s Encrypt와 같은 방식으로 하고, **저장**을 누르기 전에 이 파일도 고르세요. 파일에는 인증서가 하나만 있어야 해요. 예를 들어 `fullchain.pem`은 여러 개를 담고 있어서 거부돼요. 브로커 인증서를 갱신해도 루트가 그대로라면, Nova에서는 아무것도 바꿀 필요가 없어요.

**그렇지 않다면 직접 인증서를 만드세요.** OpenSSL 3이 있는 컴퓨터가 필요해요(예: Linux 컴퓨터). Windows에서는 Git for Windows와 함께 설치되는 Git Bash를 쓰고, 먼저 `export MSYS_NO_PATHCONV=1`을 입력하세요. macOS에서는 Homebrew로 `openssl@3`을 설치하고, `openssl` 대신 `$(brew --prefix openssl@3)/bin/openssl`을 쓰세요. 이 예시에서 브로커는 `192.168.1.10`에 있어요. 자신의 주소를 쓰세요. 이름을 쓰려면 `IP:` 대신 `DNS:`와 이름을 쓰세요.

1. 빈 폴더에서 다음 두 명령을 실행하세요. 첫 번째는 직접 만든 **기관**을, 두 번째는 그 기관이 서명한 브로커 인증서를 만들어요. 둘 다 10년 동안 유효해요.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. `mqtt-cert.pem`과 `mqtt-key.pem`을 Home Assistant의 `ssl` 폴더에 복사하세요.
3. Mosquitto 애드온 설정에서 **certfile**을 `mqtt-cert.pem`으로, **keyfile**을 `mqtt-key.pem`으로 정하고, 애드온을 재시작하세요. `ssl` 폴더의 다른 파일은 바꾸지 마세요. Home Assistant가 그것을 쓸 수 있어요.
4. Nova에서 **설정** > **MQTT**를 여세요. 브로커 호스트는 1단계의 주소나 이름과 정확히 같아야 해요. **암호화 연결 (TLS)** 항목을 체크하세요. 그러면 포트가 `8883`으로 바뀌어요. 그래서 MQTT 비밀번호가 있다면 다시 입력해야 해요. 파일 `ca.crt`를 고르고 **저장**을 누르세요.

`ca.key`는 안전한 곳에 보관하고, 어디에도 복사하지 마세요. 가진 사람이 브로커를 흉내 낼 수 있어요. 이름에 `key`가 들어간 파일은 비밀로 두세요. Nova는 그 파일을 절대 요구하지 않아요.

**Nova에는 기관 인증서(`ca.crt`)를 주고, 브로커 인증서는 주지 마세요.** 그러면 Nova를 건드리지 않고 브로커 인증서를 갱신할 수 있어요. 스스로 서명한 브로커 인증서만 있다면, 갱신될 때까지 Nova는 그 파일도 받아들여요.

알아두면 좋은 점:

- Nova는 **ECDSA P-256 또는 P-384** 키와 2048~4096비트의 **RSA** 키를 받아요. 파일마다 인증서 하나를 받아요. PEM이나 DER 형식이에요.
- 브로커는 짧은 체인을 보내야 해요. 브로커의 인증서와 한두 개의 기관 인증서, 모두 합쳐 약 4,000바이트예요. 그보다 긴 체인은 거부돼요.
- 날짜를 확인하려면 Nova에 시간이 필요해요. 인터넷이 없다면 **네트워크** 페이지의 시간 서버를 보세요.
- 인증서를 바꾸거나 지우려면, MQTT 페이지가 열려 있어도 설치자 비밀번호가 필요해요. 암호화를 끄려면 MQTT 비밀번호를 다시 입력하세요.
- **접근**에서 모든 사람이 MQTT 페이지를 열 수 있게 했다면, 네트워크의 누구나 브로커 설정을 바꿀 수 있어요.
- 암호화를 켠 뒤 Nova가 계속 재시작한다면, 브로커를 멈추고 Nova에서 암호화를 끄세요.

## 보낼 값

**토픽마다 숫자 하나만**(한도 초과 신호는 제외): `1240`이나 `230.5`. 단위, 글자, JSON, 소수점 쉼표는 안 돼요. 그 밖의 것은 오류로 표시돼요.

| **측정**의 행 | 값 |
|---|---|
| **전력망 전력** | 차량을 포함한 집 전체의 전력, W 또는 VA. 전력망에서 가져올 때는 양수, 보낼 때는 음수 |
| **전력망 전류 L1**(단상이면: **충전기가 연결된 상의 전류**) | 그 상의 암페어, 차량 포함 |
| **전력망 전류 L2**, **전력망 전류 L3** | 삼상일 때만 |
| **배터리 전력**(가정용 배터리가 있는 태양광 충전) | [배터리 전력](#배터리-전력)을 보세요 |
| **차량용 태양광 전력**(태양광 충전) | [차량용 태양광 전력](#차량용-태양광-전력)을 보세요 |
| **전압**(선택 사항) | 볼트. [전압](#전압)을 보세요 |
| **수신한 전력 한도**(선택 사항) | [수신한 전력 한도](#수신한-전력-한도)를 보세요 |
| **한도 초과 신호**(선택 사항) | 숫자가 아니라 `ON` 또는 `OFF`. [한도 초과 신호 보내기](#한도-초과-신호-보내기)를 보세요 |

전력 한도에는 **전력망 전력**이 필요해요. 전류 한도에는 충전기가 쓰는 각 상의 전류가 필요해요. 나머지 행은 비워 두세요.

**와트이고, 킬로와트가 아니에요.** 1.24 kW라면 `1240`을 보내세요. `1.24`를 보내면 전력 조절이 충전을 절대 늦추지 않아요.

**W 또는 VA.** 프랑스의 Linky 같은 일부 계량기는 VA로 값을 줘요. 있는 그대로 보내세요. Nova는 1 VA를 1 W로 계산해요. 전력 조절에서는 이것이 안전한 쪽이에요. 태양광 충전에서는 항상 그렇지는 않아요. 전력망으로 보내는 값이 실제보다 커 보일 수 있어요. 배터리가 없거나 **차량 우선**이라면 괜찮아요. **배터리 우선**일 때 Nova에는 W 값이 필요해요. 또는 [보정](#태양광-패널이-있는-linky)을 쓰세요. W로 측정하는 계량기가 있다면 그것을 쓰세요.

값이 바뀌지 않아도 **고정된 간격으로 보내세요**. 예를 들어 30초마다요. 그렇지 않으면 Nova는 계량기가 멈췄다고 생각해요.

**마지막 값을 다시 보내는 타이머는 절대 쓰지 마세요.** 죽은 계량기가 살아 있는 것처럼 보이고, Nova는 오래된 숫자로 계속 충전할 거예요. 타이머는 [여기](#home-assistant에서-배터리와-패널-값-보내기)처럼 먼저 센서가 아직 값을 보내는지 확인할 때만 안전해요.

## 측정 고르기

1. **설정** > **측정**을 여세요.
2. 필요한 행마다 **출처**를 고르세요. **MQTT**를 고르고 **MQTT 토픽**에 보내는 그대로 토픽을 입력하거나, [**HTTP**](#http로-값-보내기)를 고르세요. 나머지는 **사용 안 함**으로 두세요. 일부 행은 **그 밖의 측정** 아래에 있어요. 두 방법을 섞어 쓸 수도 있어요.
3. **저장**을 누르세요. Nova는 값을 잊고 새 값을 기다려요. 전력 조절이 켜져 있다면, 그동안 충전이 일시정지되거나 6 A로 낮아져요.

그다음 각 행에는 마지막 값과 그 값을 받은 지 지난 시간이 나타나요. 예: `집이 전력망에서 1,240 W를 가져가요`. 확인하세요. 주전자를 켜 보면 전력이 약 2,000 W 올라가야 해요. 방향이 반대라면 값을 보내는 곳에서 부호를 바꾸세요.

**무시된 메시지**에는 유지된 값, 알 수 없는 토픽, 너무 큰 메시지가 포함돼요. 연결할 때 유지된 값이 몇 개 오는 것은 정상이에요.

## Home Assistant 자동화

Home Assistant는 스스로 값을 보내지 않아요. 자동화가 필요해요. 이 자동화는 zigbee2mqtt를 통해 ZLinky가 읽은 Linky 계량기용이에요. 계량기가 메시지를 보낼 때마다, 그때만 실행돼요.

`zigbee2mqtt/zlinky`를 자신의 기기 토픽으로 바꾸고, zigbee2mqtt의 기기 페이지에서 값 이름을 확인하세요.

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

- **부호와 단위**: `factor`는 전력망 전력에서만 바꾸세요. 전압이나 전류에서는 절대 바꾸지 마세요. kW이면서 방향도 반대라면 `-1000`을 쓰세요.
- **표준 모드의 삼상 Linky**: `apparent_power`는 1상뿐이에요. `total_apparent_power`로 바꾸세요. 그렇지 않으면 전력 조절이 집이 쓰는 양의 약 3분의 1만 보게 돼요.
- **태양광 패널**: Linky의 피상 전력은 가져가는 양만 보여 줘요. [태양광 패널이 있는 Linky](#태양광-패널이-있는-linky)를 보세요.
- **`retain: false`를 유지하고**, zigbee2mqtt 기기의 `retain` 옵션은 꺼 두세요.
- **오래된 값**: zigbee2mqtt의 `cache_state` 옵션(기본값은 켜짐)이 켜져 있으면 각 메시지가 모든 값을 반복해요. 하나는 갱신을 멈췄는데 나머지는 계속 간다면, Nova는 그것을 알 수 없어요.
- **직접 만든 센서**: [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/)를 설정하고 `state` 트리거를 쓰세요. 그래야 같은 값도 다시 보내져요.

## 스스로 보내는 계량기

MQTT로 단순한 숫자를 보내는 계량기는 홈 자동화가 필요 없어요. Nova에서 그 토픽을 입력하기만 하면 돼요. Shelly Gen1 예: `shellies/<id>/emeter/0/power`.

zigbee2mqtt는 각 값을 자기 토픽으로 보낼 수도 있어요. 그 `configuration.yaml`에서:

```yaml
advanced:
  output: attribute_and_json
```

그다음 `zigbee2mqtt/zlinky/apparent_power`(표준 모드의 삼상: `total_apparent_power`)나 `zigbee2mqtt/zlinky/rms_current` 같은 토픽을 쓰세요. ZLinky는 `measurement_poll_interval`을 바꾸지 않으면 일부 값을 600초마다만 읽어요. 쓰는 각 값이 약 30초마다 도착하는지 확인하세요. `attribute`만 쓰지 마세요. Home Assistant가 갱신을 멈출 수 있어요. 이 설정은 Zigbee 기기 전부에 적용되고, 메시지 수를 대략 두 배로 늘려요. 토픽은 짧게(최대 52자) 유지하세요. 필요하면 기기 이름을 바꾸세요.

## 태양광 패널이 있는 Linky

태양광 충전에서 **전력망 전력**에는 부호가 있는 값이 하나 필요해요. 가져가는 양 **빼기** 보내는 양이에요. 두 값을 두 토픽으로 보내지 마세요.

zigbee2mqtt의 ZLinky에서는 가져가는 양이 `apparent_power`이고, 보내는 양이 `injected_v_a`예요. [위의 자동화](#home-assistant-자동화)에서 `apparent_power`의 세 줄(`key`, `topic`, `factor`)을 지워서, **전력망 전력**을 보내는 자동화가 하나만 남게 하세요. 그다음 이것을 추가하세요.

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

- 기기 페이지에서 두 값이 모두 있는지 확인하세요. 둘은 표준 모드의 Linky에서만 있어요. 둘 다 약 30초마다 도착해야 해요. [계량기 설정](#스스로-보내는-계량기)의 `measurement_poll_interval`을 보세요.
- **삼상 Linky**: 가져가는 양에는 `total_apparent_power`를 쓰세요. `apparent_power`는 1상뿐이에요.
- **배터리 우선, W 단위 계량기가 없을 때**: 보내는 양에서 300을 빼세요. `payload` 줄을 다음으로 바꾸세요.

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  배터리 시스템에 자체 전력망 값이 있다면, 부호와 함께 W 단위로 그 값을 대신 **전력망 전력**으로 보내세요.

## 배터리 전력

W 단위 값 하나: 배터리가 집에 전력을 공급할 때는 **양수**, 충전할 때는 **음수**예요. Home Assistant의 에너지 대시보드도 같은 부호를 써요. 센서가 반대라면 부호를 바꾸세요. kW라면 1000을 곱하세요.

배터리나 인버터가 스스로 MQTT로 숫자를 보낸다면, 그 토픽을 Nova에 입력하기만 하면 돼요. 그렇지 않다면 아래 자동화를 쓰세요.

## 차량용 태양광 전력

**Nova가 따르는 값**이 **차량용 태양광 전력**일 때 쓰여요. Nova는 그 값을 그대로 써요. 집이나 배터리를 빼지 않아요.

- 전력망으로 보내지만 계량기에 그것이 보이지 않는다면, **패널의 전력**을 보내는 것으로 충분해요. Nova는 집의 사용량을 빼지 않아서, 전력망 전력을 더 많이 끌어 쓸 수 있어요.
- **내보내기가 제한되거나 0이라면**, 패널의 전력을 보내지 마세요. [제로 내보내기](#제로-내보내기)를 보세요.

## Home Assistant에서 배터리와 패널 값 보내기

`sensor.battery_power`와 `sensor.solar_power`를 자신의 센서로 바꾸고, 필요 없는 부분은 지우세요.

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

자동화는 30초마다 보내지만, **센서가 여전히 보고하는 동안에만** 보내요. 이 검사를 지우지 마세요. 없으면 죽은 센서가 살아 있는 것처럼 보이고, 차량은 전력망에서 충전할 거예요.

시험하세요. 소스를 분리하고, 3분을 기다린 다음, **측정**에서 값이 도착을 멈췄는지 확인하세요. 일부 연동은 오래된 값을 새 값처럼 계속 보내요. 그런 센서는 쓰지 마세요. 값이 바뀔 때만 보고하는 센서는 값이 일정할 때 보내지 않아서, 충전이 일시정지돼요.

밤에 꺼지는 인버터는 그때 아무것도 보내지 않아요. Nova는 최근 값이 없다고 알려요. 이것은 정상이에요.

## 제로 내보내기

제로 내보내기에서는 쓰이지 않는 태양광이 어떤 계량기에도 나타나지 않아요. Home Assistant는 차량이 쓸 수 있는 전력을 계산해서 **차량용 태양광 전력**으로 보내야 해요.

**지금 패널이 낼 수 있는 전력 − 차량을 제외한 집 − 배터리가 먼저 받아야 할 양 − 여유**

- **패널이 낼 수 있는 전력**: 인버터가 보고하는 잠재 전력, 이 순간의 태양광 예보, 또는 지붕의 조도 센서를 와트로 환산한 값. 지금 패널이 생산하는 전력은 **아니에요**.
- **차량을 제외한 집**: 계량기는 차량을 포함해서 세요. 차량을 빼지 않으면 충전이 계속 스스로 멈춰요.
- **배터리**: 먼저 받아야 할 양을 빼세요. 차량이 먼저 가게 하려면 아무것도 빼지 마세요. 여기서는 Nova의 자체 **가정용 배터리** 설정이 무시돼요.
- **허용하는 전력망 전력**: 더하지 마세요. Nova가 더해요.
- **충전기 두 대**: 둘이 전력을 나누세요.

Nova는 차량의 전력을 게시해요. 이것을 `configuration.yaml`에서 Home Assistant에 추가한 다음 Home Assistant를 재시작하세요. `nova/<device id>`는 **MQTT** 페이지의 **게시하는 값의 기본 토픽**으로 바꾸세요.

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

`force_update: true`를 유지하세요. 없으면 Home Assistant는 변하지 않는 값을 기록하지 않아서, 아래 자동화가 보내기를 멈춰요. 직접 만든 MQTT 센서도 마찬가지예요.

그다음 이 자동화를 쓰세요. `sensor.solar_possible_power`와 `sensor.house_power`를 자신의 센서로, 차량의 센서 이름이 다르다면 `sensor.nova_charge_power`도 바꾸세요. 세 센서는 모두 W 단위여야 해요.

`sensor.house_power`는 계량기의 값이 **아니에요**. 어디서 오든(패널, 배터리 또는 전력망) 집의 가전이 쓰는 전체 양이에요. 차량을 포함하되, 배터리를 충전하는 양은 **제외**해요.

이름이 틀리면 아무것도 보내지 않고 오류 메시지도 없어요. **측정**에서 **차량용 태양광 전력**이 값을 보이는지 확인하세요. 보이지 않는다면 Home Assistant의 상태 목록에서 각 이름을 찾아보세요.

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

먼저 배터리를 충전해야 하는 경우, `battery` 줄은 이렇게 보일 수 있어요(95 %가 찰 때까지 2,000 W):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**예보**는 90초보다 덜 자주 바뀌어요. 그 줄에는 더 긴 자체 제한을 주세요. 두 번 갱신 사이 시간보다 조금 길게요(시간마다 갱신이라면 `timedelta(minutes=70)`). 그리고 여유를 더 크게 잡으세요. 여전히 추정값이에요.

## 한도 초과 신호 보내기

선택 사항이에요. 계량기가 계약 전력을 넘었을 때 알려 준다면 쓰세요. 전력 조절이 켜져 있을 때만 작동해요. Nova가 이것으로 무엇을 하는지: [한도 초과 신호](load-shedding.md#한도-초과-신호).

1. **설정** > **측정**에서 **그 밖의 측정**을 여세요. **한도 초과 신호** 아래에서 **출처**를 고르세요. MQTT라면 **MQTT 토픽**에 예를 들어 `nova/meter/grid_overrun`을 입력하세요. 그다음 **저장**하세요.
2. MQTT로는 `ON` 또는 `OFF`를 보내세요(`true`/`false`와 `1`/`0`도 돼요). HTTP로는 `true`, `false`를 보내고, 값을 잃었다면 `null`을 보내세요.
3. 그 행에 **예** 또는 **아니요**가, 방금 받은 값이라는 경과 시간과 함께 나타나는지 확인하세요.

규칙:

- 계량기 값과 **같은 메시지**에서 가져오고, 켜짐과 꺼짐 모두 **매번** 함께 보내세요.
- 마지막 상태를 반복하는 **타이머에서는 절대** 보내지 마세요. 죽은 계량기가 살아 있는 것처럼 보이니까요.
- **유지 옵션을 켜지 마세요.** Nova는 유지된 신호를 무시해요.
- **보내는 쪽은 하나만.** 둘이면 마지막 메시지가 이겨요.

Home Assistant에서는 [계량기 자동화](#home-assistant-자동화)의 `actions` 끝에 이것을 추가하세요. 표준 모드의 Linky를 ZLinky로 읽을 때 맞아요(`status_register_breakout`, `depassement_ref_pow`). 다른 계량기라면, 두 곳 모두에서 `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`를 `trigger.payload_json.get('name')`으로 바꾸세요. 여기서 `name`은 계량기 메시지에서 "한도 초과" 값의 이름이에요. 그 값은 모든 메시지에 있어야 해요.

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

**HTTP로** 보낼 때는 신호를 **자신의 요청으로** 보내세요. 그래야 읽을 수 없을 때도 전력 값은 계속 도착해요. [토큰](#토큰)과 [Home Assistant에서](#home-assistant에서)의 `secrets.yaml`을 쓰고, `configuration.yaml`의 `rest_command:` 아래에 이 명령을 추가한 다음 Home Assistant를 재시작하세요.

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

그다음 계량기의 각 메시지에서 실행되는 이 자동화를 쓰세요.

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

## 전압

선택 사항이에요. 에너지 수치를 더 정확하게 만들고, 전력 조절이 전력 한도를 암페어로 바꾸는 데 쓰여요. 없으면 Nova는 **설정** > **전기 설비**의 **상별 전압**을 써요.

**충전기 위치에서 한 상의** 전압을 보내세요. 유럽에서는 약 230 V, 미국에서는 240 V예요. 두 상 사이의 400 V도, 미국 콘센트의 120 V도 아니에요.

잘못된 값은 메인 차단기에 위험해요. 한도가 9000이고 집이 3000 W를 쓰는 단상에서, 230 V면 차량에 26 A를 허용해요. 토픽이 `120`을 보내면 Nova는 최대 50 A까지 허용해요.

Nova는 계량기가 멈춰도 받은 마지막 전압을 그대로 써요.

## 수신한 전력 한도

선택 사항이에요. 홈 자동화가 예를 들어 피크 시간에 전력 조절 한도를 낮출 수 있어요. **수신한 전력 한도**에는 숫자가 아니라, 그 홈 자동화가 쓰는 **토픽**을 입력하세요.

- Nova는 이 값과 자체 한도 중 낮은 쪽을 써요. 한도를 절대 올리지 않아요. `0`이면 충전이 일시정지돼요.
- **MQTT로 보낼 때는 유지(retained) 메시지로 보내세요.** Nova는 재시작할 때와 **MQTT** 또는 **측정**을 저장할 때마다 이 값을 잊고, 유지된 값을 곧바로 다시 받아요.
- **HTTP로 보낼 때는 바뀔 때마다 한 번 보내세요**(`grid_power_limit_w`). 재시작하거나 저장한 뒤에는, 다시 보내기 전까지 자체 한도만 적용돼요. 더 빨리 돌아오게 하려고 가끔 다시 보내도 돼요.
- 만료되지 않아요. 평소대로 돌아가려면 평소 한도를 보내세요.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

그러면 **전력 조절**의 **Nova가 보는 값** 아래에서 **적용 중인 전력 한도**에 `4,000 W`가 나타나요.

## HTTP로 값 보내기

MQTT 브로커가 없거나 보내는 장치에서 HTTP가 더 편하다면 이것을 쓰세요. 값, 단위, 부호는 MQTT와 같아요.

1. [토큰을 만드세요](#토큰).
2. **설정** > **측정**에서, 보내는 각 값의 **출처**로 **HTTP**를 고르고 **저장**하세요. 그러면 각 행에 주소와 값의 이름(*필드*)이 나타나요.
3. 아래처럼 값을 보내세요.
4. 행을 확인하세요. 값과 경과 시간을 보여 줘요. 주전자를 켜 보세요. 전력망 전력이 약 2,000 W 올라야 해요.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>`는 Nova 페이지를 열 때 입력하는 주소예요. 가능하면 IP 주소를 쓰세요. 충전기는 `{"accepted":true}`로 응답해요.

| 필드 | 값 |
|---|---|
| `grid_power_w` | 집의 전력, W 또는 VA. 전력망에서 가져오면 양수, 보내면 음수 |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | 각 상의 암페어 |
| `grid_voltage_v` | 볼트. [전압](#전압)을 보세요 |
| `grid_power_limit_w` | [수신한 전력 한도](#수신한-전력-한도)를 보세요 |
| `battery_power_w` | 양수: 배터리가 집에 전력을 공급; 음수: 충전 |
| `solar_power_w` | [차량용 태양광 전력](#차량용-태양광-전력) |
| `grid_overrun` | `true` 또는 `false`. [한도 초과 신호](#한도-초과-신호-보내기) |

- **소수점은 괜찮아요**: `2300.5`. 그냥 숫자이고, 점을 쓰고, 따옴표와 단위는 없어요.
- **W만, kW는 안 돼요.** 2.3 kW라면 `2300`을 보내세요. `2.3`을 보내면 Nova는 집이 2 W를 쓴다고 믿어서, 전력 조절이 더 이상 메인 차단기를 보호하지 못해요.
- 여러 값은 한 메시지에 넣을 수 있어요: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. 하나라도 거부되면 아무것도 받지 않아요.
- **잃어버린 값**: `null`을 보내세요. 예: `{"grid_power_w": null}`. 그러면 Nova는 계량기가 멈춘 것처럼 즉시 반응해요. 마지막 전압과 받은 전력 한도는 계속 쓰여요.
- **얼마나 자주**: MQTT와 같아요. 고정된 간격으로, 예를 들어 30초마다, 그리고 새 값만. 값이 멈추면 Nova는 **전력 조절**에서 정한 지연 뒤에 계량기가 멈췄을 때의 동작을 적용해요.
- **충전기 펌웨어 업데이트 중**에는 메시지가 거부될 수 있어요. 다음 메시지에 새 값을 보내세요. 오래된 값을 보관했다가 나중에 보내지 마세요.

### 토큰

토큰은 보내는 장치가 충전기에 값을 보내게 해 주는 긴 비밀 값이에요.

1. **설정** > **접근**을 여세요. **HTTP 토큰** 아래에서 **토큰 만들기**를 누르세요.
2. 설치자 비밀번호를 입력하고 확인하세요.
3. 바로 **복사**를 누르세요. 토큰은 한 번만 표시돼요.

- 모든 보내는 장치가 함께 쓰는 **토큰은 하나**이고, 만료되지 않아요. 재시작하거나 비밀번호를 바꿔도 남아 있어요. 공장 초기화를 하면 사라져요.
- **값을 보내는 것만** 할 수 있어요. 설정을 바꾸거나 충전을 제어할 수 없어요.
- 토큰을 잃어버렸거나 누군가 봤을지도 모른다고 생각되면 **토큰 바꾸기**를 하세요. 이전 토큰은 즉시 멈춰요. 새 토큰을 보내는 모든 장치에 주세요.
- HTTP를 더 이상 쓰지 않는다면 **토큰 폐기**를 하세요. 이미 받은 값은 보내는 장치가 멈췄을 때처럼 점점 오래된 값이 돼요. 마지막 전압과 마지막으로 받은 전력 한도는 재시작하거나 설정을 저장할 때까지 계속 쓰여요.

HTTP는 **암호화되지 않아요**. 같은 로컬 네트워크의 누군가가 토큰을 읽거나, 다시 보내거나, 잘못된 값을 보낼 수 있어요. 믿을 수 있는 네트워크에서만 쓰고, 절대 인터넷에 열지 마세요.

### Home Assistant에서

이렇게 하면 센서 하나의 값을 30초마다 그대로 보내요. 토큰을 `secrets.yaml`에 넣으세요. `Bearer` 단어 뒤에요.

```yaml
nova_authorization: "Bearer <token>"
```

`configuration.yaml`에 넣고 Home Assistant를 재시작하세요.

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

그다음 이 자동화를 쓰세요.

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

- 명령은 `sensor.grid_power`를 그대로 보내요. **W 단위**이고 표의 부호여야 해요. 그렇지 않다면, `payload`의 **마지막 줄 전체**를 맞는 한 줄로 바꾸세요.
  - kW 단위: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - W 단위, 부호는 반대: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - kW 단위 **이고** 부호는 반대: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- `unavailable`이나 `unknown` 상태의 센서는 `null`로 보내져요.
- 더 이상 보고하지 않는 센서는 **보내지 않아요**. 오래된 값이 새것처럼 보이는 일은 없어요. 이 검사를 지우지 마세요.
- `mode: single`은 아직 가고 있는 메시지가 있으면 두 번째 메시지를 시작하지 않고, `timeout: 5`는 5초 뒤에 포기해요.
- **다른 값**은 두 번째 명령과 두 번째 자동화를 같은 방식으로 만드세요. 그러면 각 센서가 자체 검사를 가져요. 전력 한도는 제외예요. 바뀔 때마다 한 번 보내지, 30초마다 보내지 않아요.

Home Assistant는 충전기가 메시지를 거부해도 오류를 보여 주지 않아요. **설정** > **시스템** > **로그**에서 `Status code`를 보고, [문제 해결](troubleshooting.md#values-sent-over-http)을 보세요.

## 늦은 값

일부 계량기는 와트보다 암페어를 늦게 보내서, 이유 없이 충전을 늦추거나 일시정지해요. 확인하려면 차량이 충전하지 않을 때:

1. **측정**에서 전력과 전류를 지켜보세요.
2. 주전자를 켰다가 1분 뒤에 끄세요.
3. 암페어 × 약 230은 와트와 함께 움직여야 해요(삼상이라면 세 상을 더하세요).

암페어가 뒤처지면 **상별 전류 한도 (A)** 칸을 비워 두고 전력 한도만 쓰세요. 삼상이라면 그때는 각 상이 따로 보호되지 않아요.

## 설정을 잃었을 때

Nova가 **MQTT 설정을 읽을 수 없어요**를 보이면, MQTT는 꺼져 있고 설정은 사라진 거예요. **MQTT**를 다시 입력하고 저장한 다음, **측정**의 모든 토픽을 다시 입력하세요. **수신한 전력 한도**를 잊지 마세요. 없으면 자체 한도만 적용되고, 아무도 알려 주지 않아요.

## 더 자세한 내용

**유지된 값.** **유지된 값 사용**은 꺼 두세요. 유지된 메시지는 몇 시간 전 것일 수 있어요. 꺼져 있으면 Nova는 그것을 무시하고 **무시된 메시지**에 세요. 켜져 있으면 Nova는 `유지됨, 측정 경과 시간 알 수 없음`으로 보여 줘요. 전력 조절에서는 전류를 낮추는 데만 쓸 수 있어요. **수신한 전력 한도**는 어느 쪽이든 받아들여요.

**토픽.** `+`나 `#`, 양 끝의 `/`, 맨 앞의 `$`는 안 돼요. 각 토픽은 한 번만 쓰세요. Nova의 자체 **게시하는 값의 기본 토픽**(바꾸지 않았다면 `nova/<device id>`) 아래에 있으면 안 돼요. Nova는 `<base>/availability`에 `online` 또는 `offline`을 게시해요.

**계량기 없이 시험하기.** L1 행에 `nova/meter/grid_current_l1`이 있다면, 이 명령은 `12.5 A`를 보여 줘요.

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

브로커가 비밀번호를 요구하면, 시험 명령에 `-u <user> -P <password>`를 더하세요.
