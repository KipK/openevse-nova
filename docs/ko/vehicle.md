[English](../en/vehicle.md) · [모든 안내서](README.md)

# 내 차량의 배터리

[일시정지 뒤 충전이 재개되지 않나요?](#충전이-재개되지-않을-때) 이 문제를 위한 두 옵션은 MQTT 없이도 작동해요.

Nova는 차량의 배터리 수준이나 주행 거리를 보여 줄 수 있고, 80 %나 300 km에서 충전을 멈출 수 있어요.

Nova는 차량과 직접 통신하지 않아요. 집 안의 무언가가 이 값을 이미 알고 있어야 해요. 예를 들어 차량의 Home Assistant 연동이나 TeslaMate가 있고, 이것이 MQTT 또는 [HTTP](#http로-값-보내기)로 값을 보내야 해요.

## 필요한 것

- Nova가 [MQTT 브로커에 연결](home-meter.md#브로커에-연결하기)되어 있거나, [HTTP용 토큰](home-meter.md#토큰)이 있어야 해요.
- MQTT라면 가진 값마다 **토픽**(메시지 이름)이 하나씩 필요해요. 각 메시지에는 숫자 하나만 담겨요.

| 값 | 보낼 형식 | 예 |
|---|---|---|
| 배터리 수준 | 퍼센트, 0~100 | `62` |
| 주행 거리 | km 또는 마일, 0~2000 | `312.5` |
| 충전 남은 시간 | **초** | 1시간 30분이면 `5400` |
| 차량 자체의 충전 한도 | 퍼센트, 0~100 | `90` |

네 값 모두 선택 사항이에요. 글자, 단위, JSON을 보내지 마세요. `62 %`나 `{"level": 62}`는 읽히지 않아요.

## 토픽 설정하기

1. Nova에서 설치자 비밀번호로 **설정** > **차량**을 여세요.
2. 가진 값마다 **출처** > **MQTT**를 고르고 토픽을 입력하세요. 예: `car/soc`와 `car/range`. HTTP라면 **HTTP**를 고르고 [아래](#http로-값-보내기)를 보세요.
3. 주행 거리는 보내는 쪽이 쓰는 단위인 **km** 또는 **mi**를 고르세요. Nova는 변환하지 않아요.
4. **저장**을 누르세요.

MQTT가 켜져 있으면 저장할 때 Nova가 브로커에 다시 연결해요. 전력 조절이 켜져 있고 계량기가 MQTT로 연결되어 있다면, 충전이 잠시 일시정지될 수 있어요.

## Home Assistant에서 값 보내기

새 자동화를 만들고 YAML로 열어서 아래를 붙여 넣으세요. 두 센서 이름은 자신의 차량 센서로 바꾸세요.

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

- 값이 바뀔 때 보내고, `unavailable`과 `unknown`은 건너뛰어요.
- `retain: true`는 브로커가 마지막 값을 보관하게 해서, 재시작 뒤에도 Nova가 그 값을 보여 줘요.

### 남은 시간

Nova는 남은 시간을 **충전 중에만** 보여 줘요. 차량이 새 값을 보내는 즉시요. 그 밖의 때에는 브로커가 오래된 값을 보관하고 있어도 Home Assistant에서는 알 수 없음으로 남아요. 그 값은 더 이상 맞지 않기 때문이에요.

Nova는 **초**를 기대해요. 차량이 **시간**을 준다면, 남은 시간만을 위한 **두 번째** 자동화를 만드세요. 첫 번째 자동화는 바꾸지 마세요.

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

그다음 Nova에 `car/time_left`를 입력하세요.

### TeslaMate 사용 시

TeslaMate는 이미 `battery_level`, `est_battery_range_km`, `charge_limit_soc`를 숫자로 보내요. 이 토픽들을 Nova에 입력하세요. 그 `time_to_full_charge`는 시간 단위예요. 다음 자동화로 변환한 다음, Nova에 `car/time_left`를 입력하세요.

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

## HTTP로 값 보내기

먼저 [토큰을 만드세요](home-meter.md#토큰). 그다음 **설정** > **차량**에서 각 값에 **HTTP**를 고르고 **저장**을 누르세요. HTTP와 토큰에 관한 경고를 읽으세요.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

필드는 `soc_pct`(배터리, %), `range_km` 또는 `range_mi`(페이지에서 고른 단위), `charge_time_left_s`(**초**), `charge_limit_pct`(%)예요. 소수점도 받아요. 차량이 더 이상 값을 주지 않으면 `null`을 보내세요. Nova는 그 값을 즉시 보여 주지 않아요.

**값이 바뀔 때만 보내세요.** 같은 오래된 값을 반복해서 보내면 새 값처럼 보여서, 충전이 너무 일찍 멈출 수 있어요. 페이지에서 값과 경과 시간을 확인하세요.

### Home Assistant에서

토큰을 `secrets.yaml`에 [계량기와 같은 방식으로](home-meter.md#home-assistant에서) 넣고, `configuration.yaml`에 다음을 추가하세요.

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

`rest_command:` 줄이 이미 있다면 그 아래에 있는 내용만 추가하세요. Home Assistant를 재시작한 다음, 두 센서를 넣어 이 자동화를 만드세요.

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

값이 바뀔 때 보내고, 센서가 `unavailable`이나 `unknown`이 되면 `null`을 보내며, 메시지는 하나씩 차례로 보내요. 마일이라면 `range_mi`라고 쓰세요.

충전기를 재시작하거나 설정을 저장한 뒤에는, 다음에 값이 바뀔 때 값이 돌아와요.

## 보이는 것

차량이 연결돼 있으면 **충전** 화면에 배터리 수준이 나타나고, 없으면 주행 거리가 나타나요. **자세히**에는 모든 값과 도착 시각이 나와요.

회색으로 표시된 값은 1시간보다 오래됐거나 경과 시간을 알 수 없는 값이에요. 24시간 동안 소식이 없으면 Nova는 그 값을 더 이상 보여 주지 않아요. 분리해도 값은 지워지지 않아요.

**충전기 하나당 차량 하나.** Nova는 어떤 차량이 연결됐는지 알 수 없어요. 차량이 두 대라면 토픽은 충전하는 차량에 관한 것이어야 해요.

## 배터리 수준이나 주행 거리에서 멈추기

1. **충전 한도** > **이번 충전**을 여세요.
2. **배터리** 또는 **주행 거리**를 고르세요. Nova가 그 값을 가지고 있을 때만 나타나요.
3. 수치를 정하고 **한도 적용**을 누르세요.

화면에는 예를 들어 **62 / 80 %** 표시가 나타나요. 분리하면 한도가 지워져요. 차량 자체의 한도가 더 낮다면 차량이 먼저 멈춰요.

차량이 말이 없으면 **충전은 계속돼요**. 한도는 편의를 위한 기능이에요. 차량은 여전히 스스로 배터리를 보호해요.

## 한도가 멈추지 않거나 늦게 멈출 때

Nova는 연결한 뒤에 보내진 **새** 값에서만 멈춰요.

- **차량이 드물게 보고하거나**, 잠들어 있을 때. 충전은 다음 보고 때 멈추는데, 그때는 한도보다 훨씬 높을 수도 있어요.
- **차량이 이전 값을 반복할 때.** 85 %에 연결됐고 한도가 80 %라면, 차량이 86 %처럼 다른 숫자를 보낼 때에만 충전이 멈춰요. 화면에는 **차량에서 새 값을 기다리는 중이에요**라고 나와요.
- **Nova가 브로커에 방금 다시 연결했을 때.** 그때 브로커가 돌려준 값(`retain: true` 덕분에 보관된 값)이 표시되지만, 충전을 멈추지는 않아요. 새 메시지만 멈춰요.
- **주행 거리의 단위를 바꿨을 때.** 한도를 해제한 다음 다시 설정하세요.

**한도 없이 재개**를 누르면 남은 한도가 없어요. 자동화가 한도를 계속 다시 설정한다면, 충전이 또 멈출 거예요.

자동화는 **한 가지 한도만** 반복해야 해요. 80 %와 300 km를 모두 반복하면 서로를 덮어써서, 멈춘 충전이 다시 시작됐다가 또 멈춰요.

## 브로커가 거부할 때

브로커에 접근 규칙이 있다면, Nova가 차량 토픽마다 **읽기**를 할 수 있게 허용하세요. Mosquitto 접근 파일 예:

```text
user nova
topic read car/soc
topic read car/range
```

거부된 토픽은 **설정** > **차량**의 해당 줄에 표시돼요.

MQTT 3.1.1에서는 512바이트를 넘는 메시지가 연결을 끊어요. 그러면 전력 조절이 충전을 늦추거나 일시정지할 수 있어요. 그 메시지가 유지되어 있었다면 브로커에서 지우거나, Nova에서 그 토픽을 비우세요.

## 충전이 재개되지 않을 때

그곳의 세 번째 스위치인 **수동 시작**은 다른 기능이에요. [충전을 직접 시작하기](user-guide.md#start-each-charge-yourself)를 보세요.

충전이 정상적으로 재개된다면 두 옵션을 모두 꺼 두세요. 그렇지 않다면 먼저 차량 자체의 타이머와 충전 한도를 확인하세요. 차량의 잠금을 풀거나 케이블을 다시 꽂아야만 충전이 다시 시작된다면, 차량이 잠든 것일 수 있어요.

**설정** > **차량**에서 옵션을 하나씩 시험하세요. 스위치 바로 아래의 **저장**을 누르세요. 변경 사항은 MQTT 없이도 즉시 적용돼요.

- **차량 깨우기**. Nova가 충전을 재개했는데 차량이 1분 동안 전류를 요구하지 않으면, Nova는 일시정지하고, 차량으로 가는 신호를 잠깐 끊었다가 다시 전력을 제공해요. 끊기는 시간은 첫 시도에는 10초, 두 번째에는 30초예요. 각 중단 동안 충전기가 "Disabled"(비활성)를 표시할 수 있어요. 태양광 모드에서는 매번 시도가 햇빛이 다시 충분해질 때까지 기다려요.
- **연결 시 짧은 충전**. 차량이 태양광이나 예약 시간을 기다려야 한다면, Nova는 기다리기 전에 30초 동안 최대 8 A를 제공해요. **이때 전력망 전력을 쓸 수 있어요**. 평소 시간이 아니어도요. 다음에 연결할 때 이 옵션을 시험해 보세요. 수동 일시정지와 전력 조절은 여전히 적용돼요.

결과는 차량에 따라 달라요. 두 번 시도해도 실패하면 **충전** 화면에 차량이 전류를 요구하지 않는다고 나와요. 차량이 완충됐거나, 자체 타이머를 기다리거나, 잠들어 있을 수 있어요.

두 옵션 모두 도움이 되지 않았더라도 [GitHub에 결과를 알려주세요](https://github.com/KipK/openevse-nova/issues). 차량 모델과 연식, 충전 모드, 무엇이 충전을 멈췄고 얼마 동안이었는지, 켠 옵션, 그리고 충전이 첫 시도에, 두 번째에, 아니면 전혀 재개되지 않았는지를 함께 적어 주세요.
