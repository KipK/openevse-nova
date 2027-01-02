[English](../en/vehicle.md) · [すべてのガイド](README.md)

# 車のバッテリー

[一時停止の後に充電が再開しませんか？](#充電が再開しない) この対処に使う 2 つのオプションは、MQTT がなくても動作します。

Nova は、車のバッテリー残量または航続距離を表示し、80 % または 300 km で充電を停止できます。

Nova は車と直接通信しません。これらの値は、家の中のどこかですでに把握されている必要があります（例：車の Home Assistant 連携や TeslaMate）。そして、MQTT または [HTTP](#http-で値を送る) で送られます。

## 必要なもの

- Nova が [MQTT ブローカーに接続されていること](home-meter.md#ブローカーに接続する)、または [HTTP 用のトークン](home-meter.md#トークン)があること。
- MQTT の場合は、持っている値ごとに **トピック**（メッセージ名）が 1 つずつ必要です。各メッセージには数値だけを入れてください。

| 値 | 送るもの | 例 |
|---|---|---|
| バッテリー残量 | パーセント、0〜100 | `62` |
| 航続距離 | km またはマイル、0〜2000 | `312.5` |
| 充電の残り時間 | **秒** | 1 時間 30 分の場合は `5400` |
| 車自身の充電上限 | パーセント、0〜100 | `90` |

4 つとも任意です。文字、単位、JSON は送らないでください。`62 %` や `{"level": 62}` は読み取られません。

## トピックを設定する

1. Nova で、設置者パスワードを使って **設定** > **車** を開きます。
2. 持っている値ごとに、**取得元** > **MQTT** を選び、トピックを入力します（例：`car/soc` や `car/range`）。HTTP の場合は **HTTP** を選び、[下の説明](#http-で値を送る)を参照してください。
3. 航続距離については、送信元が使う単位 **km** または **mi** を選んでください。Nova は変換しません。
4. **保存** を押してください。

MQTT が有効な場合、保存すると Nova はブローカーに再接続します。家の電力制限が有効で、メーターの値が MQTT で届く場合は、充電が一時的に止まることがあります。

## Home Assistant から値を送る

新しいオートメーションを作成し、YAML で開いて、次を貼り付けてください。2 つのセンサー名は、ご自身の車のものに置き換えてください。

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

- 値が変わったときに送り、`unavailable` と `unknown` は送りません。
- `retain: true` により、ブローカーは最後の値を保持するため、再起動後も Nova が表示できます。

### 残り時間

Nova は、充電中で、車が新しい値を送ったときにだけ残り時間を表示します。それ以外のときは、ブローカーが古い値を保持していても、Home Assistant では不明になります。古い値は、もう正しくないからです。

Nova は **秒** を想定しています。車が **時間** で値を出す場合は、残り時間だけのために **2 つ目の** オートメーションを作成してください。1 つ目は変更しないでください：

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

それから、Nova に `car/time_left` を入力してください。

### TeslaMate の場合

TeslaMate は、すでに `battery_level`、`est_battery_range_km`、`charge_limit_soc` を数値として送っています。そのトピックを Nova に入力してください。`time_to_full_charge` は時間単位です。次のオートメーションで変換し、それから Nova に `car/time_left` を入力してください：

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

## HTTP で値を送る

まず [トークンを作成](home-meter.md#トークン)し、**設定** > **車** で各値に **HTTP** を選んでから、**保存** を押してください。トークンの説明にある HTTP についての注意もお読みください。

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

フィールドは、`soc_pct`（バッテリー、%）、`range_km` または `range_mi`（ページで選んだ単位）、`charge_time_left_s`（秒）、`charge_limit_pct`（%）です。小数も使えます。車が値を出さなくなったら `null` を送ってください。Nova は直ちに表示をやめます。

**値は変わったときだけ送ってください。** 古い値を繰り返し送ると、新しい値のように見えて、充電を早く止めてしまうことがあります。ページで値と、その経過時間を確認してください。

### Home Assistant から

[メーターの場合](home-meter.md#home-assistant-から)と同じように、トークンを `secrets.yaml` に入れ、`configuration.yaml` に次を追加してください：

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

すでに `rest_command:` の行がある場合は、その下に書かれている部分だけを追加してください。Home Assistant を再起動してから、2 つのセンサーを使って次のオートメーションを作成してください：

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

値が変わったときに送ります。`unavailable` または `unknown` になったときは `null` を送ります。メッセージは 1 件ずつ順に送ります。マイルの場合は `range_mi` と書いてください。

充電器の再起動または設定の保存の後は、次に値が変わったときに、値が戻ります。

## 表示内容

車が接続されている間、**充電** 画面にはバッテリー残量が表示されます。それがなければ航続距離が表示されます。**詳細** には、すべての値と、その値が届いた時刻が表示されます。

グレーの値は、1 時間以上前のものか、経過時間が不明なものです。24 時間以上新しい情報がないと、Nova は表示をやめます。接続を外しても、値は消去されません。

**充電器 1 台につき車は 1 台です。** Nova は、どの車が接続されているかを判断できません。2 台の車がある場合、トピックは充電する車のものにしてください。

## バッテリー残量または航続距離で停止する

1. **充電の上限** > **今回の充電** を開きます。
2. **バッテリー** または **航続距離** を選びます。表示されるのは、Nova がその値を持っているときだけです。
3. 量を設定し、**上限を適用** を押します。

画面には、例えば **62 / 80 %** と表示されます。接続を外すと上限は解除されます。車自身の上限のほうが低い場合は、車が先に停止します。

車が応答しなくなっても、**充電は続きます**。上限は便利のための機能です。車は今も、自身のバッテリーを守っています。

## 上限で停止しない、または停止が遅れる場合

Nova は、接続後に送られた **新しい** 値でだけ停止します。

- **車は値をまれにしか送らない**、またはスリープします。充電は次の送信で止まりますが、上限をかなり超えていることがあります。
- **車が以前の値を繰り返す。** 85 % で接続し、上限が 80 % の場合、充電は車が 86 % などの別の数値を送ったときにだけ停止します。画面には **車からの新しい値を待っています** と表示されます。
- **Nova がブローカーに再接続したばかり。** そのとき（`retain: true` のおかげで保持された）ブローカーが返す値は表示されますが、充電を止めることはありません。新しいメッセージだけが止めます。
- **航続距離の単位を変更した。** 上限を解除して、もう一度設定してください。

**上限なしで再開** の後は、上限は残っていません。オートメーションが上限を何度も設定し直す場合、充電は再び停止します。

オートメーションは、**上限を 1 つだけ** 繰り返すべきです。80 % と 300 km の両方を繰り返すと、それぞれが互いを置き換えてしまいます。停止した充電が再開し、また停止します。

## ブローカーが拒否する場合

ブローカーにアクセスのルールがある場合は、Nova が車の各トピックを **読み取れる** ようにしてください。Mosquitto のアクセスファイルの場合：

```text
user nova
topic read car/soc
topic read car/range
```

拒否されたトピックには、**設定** > **車** の該当の行に印が付きます。

MQTT 3.1.1 では、512 バイトを超えるメッセージで接続が切れ、家の電力制限が充電を遅くするか一時停止します。そのメッセージが保持されていた場合は、ブローカーで削除するか、Nova でトピックの欄を空にしてください。

## 充電が再開しない

そこにある 3 つ目のスイッチ、**手動で開始** は別の機能です。[充電ごとに自分で開始する](user-guide.md#start-each-charge-yourself)を参照してください。

充電が正常に再開する場合は、両方のオプションをオフのままにしてください。そうでない場合は、まず車自身のタイマーと充電上限を確認してください。車が、ロックを解除するか接続し直したときにだけ再び始まる場合は、スリープしている可能性があります。

**設定** > **車** で、一度に 1 つずつオプションを試してください。スイッチのすぐ下の **保存** を押してください。変更はすぐに反映されます。MQTT は必要ありません。

- **車を起こす**。Nova が充電を再開したとき、車が 1 分間電流を求めない場合、Nova は一時停止し、車への信号を短時間中断してから、再び電力を提供します。中断は、1 回目は 10 秒、2 回目は 30 秒です。中断のたびに、充電器の画面に「Disabled」（無効）と表示されることがあります。ソーラーモードでは、各試行は再び十分な日射を待ちます。
- **接続時の短時間充電**。車が日射やスケジュールの時間帯を待つことになる場合、Nova は待つ前に、30 秒間の充電として最大 8 A を提供します。**これは、いつもの時間外でも系統の電力を使うことがあります。** 次に接続したときに、このオプションを試してください。手動の一時停止と家の電力制限は、引き続き適用されます。

結果は車によって異なります。2 回失敗すると、**充電** 画面には、車が電流を求めていないと表示されます。車が満充電になっているか、自身のタイマーを待っているか、スリープしている可能性があります。

どちらのオプションも効果がなかった場合でも、[GitHub で結果をお知らせください](https://github.com/KipK/openevse-nova/issues)。車の車種と年式、充電モード、何がどのくらいの時間、充電を一時停止させたか、有効にしたオプション、そして充電が 1 回目で再開したか、2 回目で再開したか、まったく再開しなかったかを記載してください。
