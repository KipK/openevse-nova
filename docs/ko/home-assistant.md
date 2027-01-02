[English](../en/home-assistant.md) · [모든 안내서](README.md)

# Home Assistant의 Nova

Home Assistant는 충전기를 보여 줄 수 있고, 허용하면 제어도 할 수 있어요. 직접 켜기 전까지는 아무것도 추가되지 않아요.

이 페이지는 Home Assistant에 충전기를 보여 주는 내용이에요. MQTT 없이 계량기나 차량 값만 보내려면 [HTTP로 값 보내기](home-meter.md#http로-값-보내기)를 보세요.

## 켜기

**MQTT** 연동이 있는 Home Assistant와, [같은 브로커에 연결된](home-meter.md#브로커에-연결하기) Nova가 필요해요.

1. Nova에서 설치자 비밀번호로 **설정** > **MQTT**를 여세요.
2. **Home Assistant**를 체크하고 **저장**을 누르세요.
3. 30초 안에 Home Assistant의 **설정** > **기기 및 서비스** > **MQTT** 아래에 새 기기가 하나 나타나요. 이름은 충전기 이름이에요.

Home Assistant에서 충전기를 제어하려면 **명령 받기**도 체크하세요. **브로커에 게시할 수 있는 누구나 충전을 제어할 수 있어요**. 브로커는 집 네트워크 안에 두고 비밀번호를 설정하세요. [연결을 암호화](home-meter.md#연결-암호화하기)할 수도 있어요.

전력 조절이나 태양광 충전을 켰다면, 저장하기 전에 [이 내용](#옵션을-바꾸기-전에)을 읽으세요.

## 대시보드 카드

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card)는 대시보드에서 충전기를 보여 주고 제어해요: 상태, 전력, 전류 한도, 모드, Boost, 충전 한도. 충전기를 고르면 카드가 나머지를 찾아요.

<img src="../images/home-assistant-card.png" alt="카드: 2.5 kW 태양광 충전, 배터리 64%와 한도 80%, 전류 슬라이더, 모드, 일시정지와 Boost" width="320">

Home Assistant 2026.11 이상과, 설치할 수 있는 관리자 계정이 필요해요.

1. Home Assistant에서 **설정** > **Marketplace** > **링크로 추가**를 여세요.
2. `https://github.com/KipK/openevse-nova-card`를 붙여 넣고 추가한 다음 **OpenEVSE Nova Card**를 설치하세요.
3. 페이지를 새로고침하세요. 대시보드에서 카드 **OpenEVSE Nova**를 추가하고 충전기를 고르세요.

**명령 받기**가 없으면 카드는 보여 주기만 해요. 사용법이나 문제가 생겼을 때는 [카드 안내서](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md)를 보세요.

## 나타나는 항목

이름은 Home Assistant 언어와 관계없이 영어로 나타나요. 충전기에 전력이나 네트워크가 없으면 모두 사용할 수 없음으로 표시돼요.

- **충전**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **한도와 모드**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **태양광 충전을 켰을 때**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **전력 조절을 켰을 때**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **둘 중 하나라도 켰을 때**: Grid power.
- **[차량 토픽](vehicle.md)을 쓸 때**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, 그리고 두 설정 Session battery limit과 Session range limit.
- **[카드가 필요할 때](badges.md)**: Badge access, Start without badge allowed. 카드의 이름이나 번호는 절대 나타나지 않아요.
- **예약을 켰을 때**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. 시간대는 Home Assistant가 아니라 Nova에서 바꿔요.

**Charge enabled**는 사용자가 조치하기 전까지 충전이 멈춰 있을 때 꺼져요. 끔 모드, 일시정지, 다른 원인에 의한 정지, 도달한 세션 한도, 또는 [시작을 기다리는](user-guide.md#start-each-charge-yourself) 차량일 때요. Nova가 예약이나 태양광을 그저 기다리는 동안에는 켜진 상태로 남아요.

**Current limit**은 사용자가 고른 값이에요. **Permitted current**는 Nova가 지금 허용하는 값이고, **Limited by**는 이유를 알려 줘요. **Current**는 차량이 실제로 끌어 쓰는 값이에요.

**Total energy**는 에너지 대시보드에 추가할 수 있어요.

## 예: 충전이 멈추면 알림 받기

새 자동화를 만들고 YAML로 열어서 아래를 붙여 넣으세요. 두 엔티티 ID는 자신의 것으로 바꾸세요. 기기 페이지에서 **Charging**을 누른 다음 톱니바퀴를 누르고 **엔티티 ID**를 복사하세요. **Session energy**도 같은 방식으로 하세요. `notify.mobile_app_my_phone`은 자신의 휴대폰으로 바꾸세요.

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

## 명령 받기

**명령 받기**를 체크하면 다음도 얻어요.

- **Charge enabled**는 스위치가 돼요. 끄면 일시정지, 켜면 재개해요. Nova가 재개를 거부하면 스위치는 꺼진 채로 있고 **Command refused**가 이유를 알려 줘요. 이 스위치를 계속 켜는 자동화는 쓰지 마세요. 도달한 세션 한도가 사라지고 충전이 다시 시작될 수 있어요. 충전기에 고장이 있다면 이 스위치가 아니라 **Status**를 믿으세요. 충전기가 카드를 요구한다면, [카드 없이 시작](badges.md#카드-없이-시작하기)이 허용된 경우에만 충전을 시작해요.
- 버튼: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: mA 단위 전류, 공백, 초 단위 시간(1분에서 24시간)을 쓰세요. `8000 7200`은 2시간 동안 8 A를 뜻해요. `0`은 해제해요. 충전기 시계가 설정되어 있어야 해요. 이 칸은 거부된 경우에도 마지막으로 보낸 명령을 보여 줄 수 있어요. 결과는 **Temporary limit**과 **Temporary limit left**에서 확인하세요.
- **Command refused**: 명령이 적용되지 않은 이유를 알려 주는 이벤트.

다섯 값은 바꿀 수 있는 설정이 돼요: **Charging mode**(목록), **Current limit**(6 A부터 설치자 최대값까지), **Boost time**, **Session energy limit**, **Session time limit**. 마지막 세 값에서 `0`은 없음을 뜻해요. 0이 아니라면 Boost는 15분, 전력량은 1 kWh, 시간은 5분 이상이어야 해요. 설치자 최대값이 6 A보다 낮으면 **Current limit**은 바꿀 수 없어요.

[차량 토픽](vehicle.md)을 쓰면 **Session battery limit**(%)과 **Session range limit**(km 또는 mi)이 그 값에서 충전을 멈춰요. `0`은 없음이에요. Nova가 차량의 값을 아직 갖지 못했을 때는 한도가 거부돼요. **명령 받기**를 체크하거나 해제하면 이 둘도 새로 만들어져요.

Nova와 설치자의 한도는 여전히 적용돼요. 설치자 설정은 어떤 것도 바꿀 수 없어요.

**명령 받기**를 체크하거나 해제하면, 이 다섯 값과 **Charge enabled**는 새 엔티티로 교체돼요. 붙인 이름과 그것을 쓰는 자동화는 사라져요. 바꾼 뒤에는 자동화를 꼭 확인하세요. 그러니 일찌감치 결정하세요.

### 슬라이더 두 개로 임시 한도 정하기

스크립트를 만들고 YAML로 열어서 붙여 넣으세요. ID는 자신의 **Temporary limit command** 엔티티 ID로 바꾸고, `16`은 자신의 최대값으로 바꾸세요.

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

실행하면 Home Assistant가 전류와 시간을 물어봐요.

## 좋은 습관

- **명령은 소리 없이 사라질 수 있어요**. 예를 들어 **MQTT** 설정을 저장하는 동안에요. 중요한 명령 뒤에는 **Status**를 확인하세요. 네트워크가 나쁘면 명령이 최대 45초 늦게 도착할 수도 있어요.
- **[언어를 추가](user-guide.md#choose-your-language)하면 MQTT가 최대 30초 멈춰요**. 그동안 충전기는 사용할 수 없음으로 보이고, 그 사이에 보낸 명령은 사라져요.
- **같은 세션 한도를 계속 다시 보내지 마세요**. 그럴 때마다 계산이 0부터 다시 시작해서 한도에 영영 도달하지 않을 수 있어요.
- **모드나 전류 한도를 계속 바꾸지 마세요**(몇 초나 몇 분마다, 하루 종일). 바꿀 때마다 충전기 메모리에 기록될 수 있고, 메모리는 닳아요.
- **멈춤이 거부되면**(**Command refused**가 `busy` 또는 `outcome_unknown`이라고 하면) **Status**를 확인하세요. 차량이 여전히 충전 중이면 다시 보내세요.
- 명령을 직접 게시한다면 `retain`을 절대 설정하지 마세요. Nova는 유지된 명령을 무시하지만, MQTT 3.1.1에서는 오래된 명령이 새것처럼 다시 올 수 있어요. 예를 들어 두 브로커가 연결된 경우에요.

## 옵션을 바꾸기 전에

이 두 칸을 포함해 **MQTT** 설정을 저장하면, Nova가 계량기 값을 잊고 다시 연결해요. 전력 조절을 켰다면, 새 값이 도착할 때까지 설정에 따라 충전이 일시정지되거나 6 A로 낮아져요. 1분 넘게 걸릴 수도 있어요. 태양광 충전도 마찬가지예요. 그래도 괜찮은 때를 고르세요.

## 브로커에 접근 규칙이 있다면

Mosquitto 애드온을 기본 설정으로 쓴다면 이 부분은 건너뛰세요.

`nova/garage`를 **MQTT** 페이지의 **게시하는 값의 기본 토픽**으로 바꾸세요. Nova에는 다음이 필요해요.

- `nova/garage/#`과 `homeassistant/#`에 쓰기;
- `nova/garage/set/+`(명령)와 `homeassistant/status` 읽기;
- [계량기 토픽](home-meter.md#측정-고르기)과 [차량 토픽](vehicle.md#브로커가-거부할-때)을 쓴다면 그것들 읽기.

Mosquitto 접근 파일 예:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

명령이 작동하지 않으면 `set/+` 읽기가 허용됐는지 확인하세요. Mosquitto는 이에 대한 메시지를 주지 않아요. 일부 다른 브로커에서는 Nova 페이지에 `The broker does not let commands through`가 나와요. 측정은 계속 작동해요. 대신 연결이 계속 끊긴다면 두 칸을 해제하거나 규칙을 고치세요.

MQTT 3.1.1에서는 명령 토픽으로 512바이트를 넘는 메시지가 오면 연결이 끊겨요. 그 메시지가 유지되어 있었다면 브로커에서 지우세요.

`nova/garage/set/` 아래의 명령 토픽은 `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled`(재개하려면 `ON`, 일시정지하려면 `OFF`를 보내요), 그리고 `boost`, `stop_boost`, `clear_session_limit`(`PRESS`를 보내요)이에요. `mode`는 `normal`, `off`, `solar`, `scheduled`를 받아요. 나머지는 이름이 끝나는 단위(mA, s, Wh, %)의 정수를 받고, `session_limit_range`는 주행 거리 단위(km 또는 miles)의 값을 받아요. `temporary_limit`은 mA, 공백, 초를 받아요.

## 모두 제거하기

1. MQTT는 켜 둔 채로 두세요. **설정** > **MQTT**에서 **Home Assistant**(그리고 **명령 받기**)를 해제하고 **저장**을 누르세요.
2. 30초 기다리세요. 기기가 Home Assistant에서 사라져요.

그래도 남아 있다면(그사이 충전기가 재시작된 경우), **Home Assistant**를 체크하고 저장한 다음, 해제하고 다시 저장하세요.

MQTT를 먼저 껐거나, 브로커를 바꿨거나, 충전기를 교체하거나 초기화했다면, Home Assistant의 **설정** > **기기 및 서비스** > **MQTT**에서 기기를 열고 메뉴의 **삭제**로 기기를 지우세요.
