[English](../en/home-meter.md) · [すべてのガイド](README.md)

# 電力メーターを Nova に接続する

このガイドは、ホームオートメーションを設定する人向けです。設定を変えずに充電を理解するには、[家の電力制限](load-shedding.md)または[ソーラー充電](solar-charging.md)を参照してください。

> 家の電力制限またはソーラー充電を有効にする前に、測定値を確認してください。

ホームオートメーションは、測定値を 2 通りの方法で送れます。**MQTT** を使う方法、または（ブローカーなしで）**HTTP** を使う方法です。**設定** で、設置者パスワードを使って [MQTT に接続](#ブローカーに接続する)するか、[HTTP 用のトークンを作成](#http-で値を送る)してから、[測定値を選びます](#測定値を選ぶ)。**家の電力制限** または **ソーラー** に進む前に、測定値が定期的に届いていることを確認してください。

## どの例があなたの構成に合いますか？

- [すでに MQTT で数値を送っているメーター](#自分で値を送るメーター)
- [Home Assistant の Linky](#home-assistant-のオートメーション) と [ソーラーパネル向けの変更](#ソーラーパネルがある場合の-linky)
- [Home Assistant でのバッテリーまたはソーラーパネル](#home-assistant-からバッテリーとパネルの値を送る)
- [売電ゼロのソーラー](#売電ゼロ)
- [MQTT を使わず HTTP で送る](#http-で値を送る)
- [「上限超過」を知らせるメーター](#上限超過の信号を送る)

**MQTT** では、機器同士がメッセージをやり取りできます。**ブローカー** がそれらを転送します。各測定値には名前があり、それが **トピック** です（例：`nova/meter/grid_power`）。ブローカーは **保持された** メッセージを保存し、接続時に再送します。

## ブローカーに接続する

1. **設定** > **MQTT** を開き、**MQTT を有効にする** にチェックを入れます。
2. **ブローカーのホスト（IPアドレスまたは DNS 名。.local は不可）**（例：`192.168.1.10`）と、**ブローカーのポート**（多くの家庭では `1883`）を入力します。Mosquitto アドオンを使う場合、ホストは Home Assistant のアドレスです。
3. ブローカーが求める場合は、**ユーザー名** と **パスワード** を入力します。
4. ほかの欄はそのままにして、**保存** を押します。後で、ブローカーのアドレスやポートを変えた場合は、パスワードをもう一度入力してください（または欄を空にしてください）。Nova は新しいアドレスへ自動では送りません。

**接続** に `接続済み` と表示されるはずです。**直近のエラー** に `ブローカーの応答を読み取れません。` と表示された場合は、**プロトコル** で **MQTT 3.1.1** を選んでください。

## 接続を暗号化する

暗号化しないと、ネットワーク上の誰でも、ブローカーのパスワードと測定値を読み取れます。ほかの人が自分のネットワークを使う場合、またはブローカーが家の外にある場合は、暗号化をオンにしてください。信頼できる家庭のネットワークでは、暗号化なしでも構いません。ブローカーは **TLS 1.3** を提供している必要があります。Home Assistant の Mosquitto アドオンは、証明書を用意すれば対応しています。

Nova は、接続する前にブローカーの証明書を確認します。Nova に渡すものは、その証明書の発行元によって異なります：

| ブローカーの証明書 | Nova で選択するファイル |
|---|---|
| Let’s Encrypt | なし |
| 別の公的な認証局（ZeroSSL、Sectigo、DigiCert など） | その認証局の **ルート** 証明書 |
| 自分で作成した証明書 | 自分の認証局の証明書（下の `ca.crt`） |

証明書を渡すと、Nova はそれ以外を受け付けません。その場合、Let’s Encrypt の証明書は、削除するまで拒否されます。

**ブローカーがすでに Let’s Encrypt の証明書を持っている場合**（例：Home Assistant のアドレスの証明書）：Nova で、その名前をブローカーのホストとして入力し、**暗号化接続（TLS）** にチェックを入れます。パスワードがある場合は MQTT パスワードをもう一度入力し（ポートが変わります）、**保存** を押してください。選ぶファイルはありません。また、家庭のネットワーク内でも、その名前でブローカーにつながる必要があります。

**証明書が別の公的な認証局から来ている場合**：その認証局のウェブサイトから、ルート証明書をダウンロードしてください。証明書と一緒に、`root` や `CA` のような名前で付いてくることがあります。Nova では Let’s Encrypt の場合と同じようにして、**保存** を押す前に、このファイルも選んでください。ファイルには証明書を 1 つだけ含める必要があります。例えば `fullchain.pem` は複数を含むため、拒否されます。ブローカーの証明書を更新しても、ルートが同じであれば、Nova では何も変わりません。

**それ以外の場合は、自分で証明書を作成してください。** OpenSSL 3 が入ったコンピューターが必要です（例：Linux）。Windows では、Git for Windows に含まれる Git Bash を使い、先に `export MSYS_NO_PATHCONV=1` と入力してください。macOS では、Homebrew で `openssl@3` をインストールし、`openssl` の代わりに `$(brew --prefix openssl@3)/bin/openssl` と書いてください。この例では、ブローカーは `192.168.1.10` にあります。ご自身のアドレスを入れてください。名前を使う場合は、`IP:` とアドレスの代わりに、`DNS:` と名前を書いてください。

1. 空のフォルダーで、次の 2 つのコマンドを実行します。1 つ目は、自分の **認証局** を作り、2 つ目は、それで署名されたブローカーの証明書を作ります。どちらも有効期間は 10 年です。

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. `mqtt-cert.pem` と `mqtt-key.pem` を、Home Assistant の `ssl` フォルダーにコピーします。
3. Mosquitto アドオンの設定で、**certfile** を `mqtt-cert.pem`、**keyfile** を `mqtt-key.pem` に設定し、アドオンを再起動します。`ssl` フォルダーの他のファイルは置き換えないでください。Home Assistant が使っている可能性があります。
4. Nova で、**設定** > **MQTT** を開きます。ブローカーのホストは、手順 1 のアドレスまたは名前と完全に一致させてください。**暗号化接続（TLS）** にチェックを入れると、ポートが `8883` に変わります。そのため、パスワードがある場合は MQTT パスワードをもう一度入力してください。ファイル `ca.crt` を選び、**保存** を押してください。

`ca.key` は安全な場所に保管し、どこにもコピーしないでください。持っている人は、ブローカーになりすますことができます。名前に `key` を含むファイルは秘密にしてください。Nova がそれらを求めることは決してありません。

**ブローカーの証明書ではなく、認証局（`ca.crt`）を Nova に渡してください。** そうすれば、Nova に触れずにブローカーの証明書を更新できます。ブローカーの証明書が自分自身で署名されたもの（自己署名）しかない場合は、更新されるまで、そのファイルも Nova は受け付けます。

知っておくとよいこと：

- Nova は **ECDSA P-256 または P-384** の鍵と、2048〜4096 ビットの **RSA** の鍵を受け付けます。ファイルごとに 1 つの証明書を受け取り、形式は PEM または DER です。
- ブローカーは短い証明書チェーンを送る必要があります：ブローカーの証明書と、1 つか 2 つの認証局で、合計約 4,000 バイトです。Nova はそれより長いチェーンを拒否します。
- 日付を確認するため、Nova には時刻が必要です。インターネットがない場合は、**ネットワーク** ページの時刻サーバーを参照してください。
- 証明書を変更または削除するには、MQTT ページを開放していても、設置者パスワードが必要です。暗号化をオフにするには、MQTT パスワードをもう一度入力してください。
- **アクセス** の設定で、誰でも MQTT ページを開けるようにしている場合、ネットワーク上の誰でもブローカーの設定を変更できます。
- 暗号化をオンにした後、Nova が何度も再起動を繰り返す場合は、ブローカーを停止してから、Nova で暗号化をオフにしてください。

## 送る値

**トピックごとに、数字だけを 1 つ**（[上限超過の信号](#上限超過の信号を送る)を除く）：`1240` または `230.5`。単位、文字、JSON は使えません。小数の区切りにカンマは使えません。それ以外は、エラーとして表示されます。

| **測定値** の行 | 値 |
|---|---|
| **系統の電力** | 車を含む家全体の電力（W または VA）。系統から受け取るときはプラス、系統へ送るときはマイナス |
| **系統の電流 L1**（単相の場合は **充電器がつながっている相の電流**） | その相の電流（A）、車を含む |
| **系統の電流 L2**、**系統の電流 L3** | 三相の場合のみ |
| **バッテリーの電力**（家庭用バッテリーがあるソーラー充電） | [バッテリーの電力](#バッテリーの電力)を参照 |
| **車に使える太陽光の電力**（ソーラー充電） | [車に使える太陽光の電力](#車に使える太陽光の電力)を参照 |
| **電圧**（任意） | ボルト（V）、[電圧](#電圧)を参照 |
| **受信した電力上限**（任意） | [受信した電力上限](#受信した電力上限)を参照 |
| **上限超過の信号**（任意） | 数値ではなく `ON` または `OFF`：[上限超過の信号を送る](#上限超過の信号を送る)を参照 |

電力の上限には **系統の電力** が必要です。電流の上限には、充電器が使う各相の電流が必要です。ほかの行は空欄のままにしてください。

**ワットであって、キロワットではありません。** 1.24 kW なら `1240` を送ってください。`1.24` を送ると、家の電力制限は充電を決して遅くしません。

**W または VA。** フランスの Linky など、一部のメーターは VA で値を出します。そのまま送ってください。Nova は 1 VA を 1 W として数えます。家の電力制限にとっては、これは安全側に働きます。ソーラー充電では、必ずしもそうとは限りません。系統へ送る電力が実際より大きく見えることがあるからです。バッテリーがない場合、または **車を優先** の場合は問題ありません。**バッテリーを優先** の場合は、Nova には W の値が必要です。または、[その補正](#ソーラーパネルがある場合の-linky)を使ってください。W のメーターがあれば、そちらを優先してください。

**一定の間隔で送ってください。** 値が変わらなくても、例えば 30 秒ごとに送ります。そうしないと、Nova はメーターが止まったと判断します。

**直前の値を再送するタイマーは決して使わないでください。** 止まったメーターが生きているように見え、Nova は古い数値で充電を続けてしまいます。タイマーが安全なのは、センサーがまだ値を報告しているかを最初に確認する場合だけです。[こちら](#home-assistant-からバッテリーとパネルの値を送る)のように。

## 測定値を選ぶ

1. **設定** > **測定値** を開きます。
2. 必要な各行で、**取得元** を選びます：**MQTT** を選んだ場合は、**MQTT トピック** にトピックを入力します（送信されるとおりに正確に）。または [**HTTP**](#http-で値を送る) を選びます。ほかは **無効** のままにしてください。一部の行は **その他の測定値** の下にあります。両方を組み合わせることもできます。
3. **保存** を押します。Nova は値を忘れて、新しい値を待ちます。家の電力制限が有効な場合、その間、充電は一時停止するか、6 A まで下がります。

そのあと、各行には最後の値と、その経過時間が表示されます。例：`家が系統から 1,240 W を受け取っています`。確認してください：ケトルの電源を入れると、電力が約 2,000 W 上がるはずです。向きが逆なら、値を送っている場所で符号を変えてください。

**無視されたメッセージ** には、保持された測定値、不明なトピック、大きすぎるメッセージが含まれます。接続時に保持されたメッセージが少し届くのは正常です。

## Home Assistant のオートメーション

Home Assistant は、自分では値を送りません。オートメーションが必要です。これは、zigbee2mqtt 経由で ZLinky が読み取る Linky メーター向けです。メーターがメッセージを送るたびに実行され、その時だけ実行されます。

`zigbee2mqtt/zlinky` は、ご自身の機器のトピックに置き換えてください。また、zigbee2mqtt の機器のページで、値の名前を確認してください：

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

- **符号と単位**：`factor` は系統の電力にだけ変更してください。電圧や電流には決して変更しないでください。kW と逆向きの両方の場合は、`-1000` を使ってください。
- **標準モードの三相 Linky**：`apparent_power` は 1 相だけの値です。`total_apparent_power` に置き換えてください。そうしないと、家の電力制限は、家が使う電力の約 3 分の 1 しか見なくなります。
- **ソーラーパネル**：Linky の皮相電力は、受け取る電力だけを示します。[ソーラーパネルがある場合の Linky](#ソーラーパネルがある場合の-linky)を参照してください。
- **`retain: false` のままにしてください。** zigbee2mqtt の機器の `retain` オプションもオフにしてください。
- **古い値**：zigbee2mqtt の `cache_state` オプション（既定でオン）では、各メッセージにすべての値が繰り返し含まれます。ある値の更新が止まり、ほかの値が続く場合、Nova はそれを見分けられません。
- **自分のセンサー**：[`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) を設定し、`state` トリガーを使ってください。同じ値も再び送られるようにするためです。

## 自分で値を送るメーター

MQTT で数字だけを送るメーターには、ホームオートメーションは不要です。そのトピックを Nova に入力してください。例：Shelly Gen1 の場合は `shellies/<id>/emeter/0/power`。

zigbee2mqtt では、各値を個別のトピックで送ることもできます。その `configuration.yaml` に：

```yaml
advanced:
  output: attribute_and_json
```

その後は、`zigbee2mqtt/zlinky/apparent_power`（標準モードの三相では `total_apparent_power`）や `zigbee2mqtt/zlinky/rms_current` のようなトピックを使います。ZLinky は、`measurement_poll_interval` を変更しない限り、一部の値を 600 秒ごとにしか読み取りません。使う各値が約 30 秒ごとに届くか確認してください。`attribute` だけは使わないでください。Home Assistant の更新が止まってしまいます。この設定は、Zigbee 機器すべてに適用され、メッセージ数がおよそ 2 倍になります。トピックは短くしてください（最大 52 文字）。必要ならば機器の名前を変更してください。

## ソーラーパネルがある場合の Linky

ソーラー充電では、**系統の電力** には符号付きの値が 1 つ必要です：受け取る電力 **から** 送る電力を引いた値。2 つの値を 2 つのトピックで送ることは決してしないでください。

zigbee2mqtt の ZLinky では、受け取る電力は `apparent_power`、送る電力は `injected_v_a` です。[上のオートメーション](#home-assistant-のオートメーション)で、`apparent_power` の 3 行（`key`、`topic`、`factor`）を削除し、**系統の電力** を送るオートメーションが 1 つだけになるようにしてください。それから、次を追加します：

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

- 機器のページで、両方の値があることを確認してください。これらは、標準モードの Linky でだけ存在します。両方とも約 30 秒ごとに届く必要があります。[メーターの設定](#自分で値を送るメーター)の `measurement_poll_interval` を参照してください。
- **三相の Linky**：受け取る電力には `total_apparent_power` を使ってください。`apparent_power` は 1 相だけです。
- **バッテリーを優先、W のメーターがない場合**：送る電力から 300 を差し引いてください。`payload` の行を次に置き換えてください：

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  バッテリーシステムが独自に系統の値を持っていて、それが W で符号付きの場合は、代わりにその値を **系統の電力** として送ってください。

## バッテリーの電力

W 単位の値が 1 つ：バッテリーが家に電力を供給しているときは **プラス**、充電しているときは **マイナス**。これは、Home Assistant がエネルギーダッシュボードで使う符号でもあります。センサーが逆なら、符号を変えてください。kW の場合は、1000 を掛けてください。

バッテリーまたはインバーターが、MQTT で数字だけを直接送る場合は、そのトピックを Nova に入力するだけです。そうでない場合は、下のオートメーションを使ってください。

## 車に使える太陽光の電力

**Nova が追う値** が **車に使える太陽光の電力** の場合に使われます。Nova は値をそのまま使います。家やバッテリーの分は差し引きません。

- **パネルの電力** で十分なのは、系統へ電力を送っているのに、メーターがそれを示していない場合です。Nova は家庭の使用分を差し引かないため、系統からより多くの電力を受け取ることがあります。
- **売電が制限されている、またはゼロの場合**は、パネルの電力を送らないでください。[売電ゼロ](#売電ゼロ)を参照してください。

## Home Assistant からバッテリーとパネルの値を送る

`sensor.battery_power` と `sensor.solar_power` は、ご自身のセンサーに置き換えてください。不要な部分は削除してください。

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

このオートメーションは 30 秒ごとに送りますが、**センサー自身がまだ値を報告している間だけ** 送ります。この確認は削除しないでください。確認がないと、止まったセンサーが生きているように見え、車は系統から充電してしまいます。

試してください：値の元になる機器の電源を抜き、3 分待って、**測定値** で値が届かなくなったことを確認してください。古い値を新しい値として出し続ける連携もあります。そのようなセンサーは使わないでください。値が変わったときだけ報告するセンサーは、値が一定のとき送られなくなり、充電は一時停止します。

夜に停止するインバーターは、その間は何も送りません。Nova は、最近の値がないと表示します。これは正常です。

## 売電ゼロ

売電ゼロの場合、使われなかった太陽の電力はどのメーターにも表示されません。Home Assistant は、車が使ってよい電力を計算し、**車に使える太陽光の電力** として送る必要があります：

**今パネルが出せる電力 − 車を除いた家の消費 − バッテリーが先に必要とする電力 − 余裕分**

- **パネルが出せる電力**：インバーターが報告する潜在的な電力、この時点の太陽光の予測、または屋根の光センサーをワットに換算した値。パネルが今発電している電力は、**これではありません**。
- **車を除いた家の消費**：メーターは車の分も数えています。車の分を差し引いてください。差し引かないと、充電が自動で何度も止まってしまいます。
- **バッテリー**：先に受け取るべき分を差し引いてください。車を先にするには、何も差し引かないでください。ここでは、Nova 自身の **家庭用バッテリー** の設定は無視されます。
- **受け入れる系統の電力**：加えないでください。Nova が加えます。
- **充電器が 2 台**：電力を 2 台で分け合ってください。

Nova は車の電力を公開します。`configuration.yaml` に追加して、Home Assistant を再起動してください。`nova/<device id>` は、**MQTT** ページの **公開する値の基本トピック** に置き換えてください：

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

`force_update: true` は残してください。これがないと、Home Assistant は変わらない値を記録せず、下のオートメーションが送信を止めてしまいます。自分で作った MQTT センサーも同様です。

次に、このオートメーションです。`sensor.solar_possible_power` と `sensor.house_power` は、ご自身のセンサーに置き換えてください。車のセンサーが別の名前の場合は、`sensor.nova_charge_power` も置き換えてください。3 つとも W 単位である必要があります。

`sensor.house_power` は、系統のメーターの値**ではありません**。供給元（パネル、バッテリー、系統）にかかわらず、家の機器が使うすべての電力で、車の分も含みます。ただし、バッテリーを充電する電力は**含みません**。

名前が間違っていると、エラーメッセージなしで何も送られません。**車に使える太陽光の電力** が **測定値** に値を表示しているか確認してください。表示されない場合は、Home Assistant の状態の一覧で、各名前を確認してください。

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

バッテリーを先に充電する場合、`battery` の行は次のようになります（95 % に達するまで 2,000 W）：

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**予測値** が変わる間隔は、90 秒より長くなります。その行には、独自の時間制限を与えてください。予測値の 2 回の更新の間隔より少し長く（1 時間ごとに更新される場合は `timedelta(minutes=70)`）、余裕分も大きくとってください。予測値は、あくまで見積もりのままです。

## 上限超過の信号を送る

任意です。メーターが契約電力を超えたときに知らせる場合に使ってください。家の電力制限が有効なときにだけ動作します。Nova がこれをどう扱うかは、[上限超過の信号](load-shedding.md#上限超過の信号)を参照してください。

1. **設定** > **測定値** で、**その他の測定値** を開きます。**上限超過の信号** の下で、**取得元** を選びます。MQTT の場合は、**MQTT トピック** を入力します（例：`nova/meter/grid_overrun`）。それから **保存** を押します。
2. MQTT では、`ON` または `OFF` を送ります（`true`/`false` と `1`/`0` も使えます）。HTTP では、`true`、`false`、または値が失われた場合は `null` を送ります。
3. 行に **はい** または **いいえ** と、新しい経過時間が表示されていることを確認してください。

規則：

- **測定値と同じメッセージから** 取り、**毎回** 送ってください。ON も OFF も同様です。
- **直前の状態を繰り返すタイマーからは決して送らないでください。** 止まったメーターが生きているように見えてしまいます。
- **保持しないでください。** Nova は保持された信号を無視します。
- **送信元は 1 つだけ。** 2 つあると、最後のメッセージが優先されます。

Home Assistant では、[メーターのオートメーション](#home-assistant-のオートメーション)の `actions` の最後に、これを追加してください。ZLinky で読み取る標準モードの Linky に適しています（`status_register_breakout`、`depassement_ref_pow`）。ほかのメーターの場合は、`(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` を、両方の箇所で、`trigger.payload_json.get('name')` に置き換えてください。`name` は、メーターのメッセージの「上限超過」の値の名前です。その値は、すべてのメッセージに含まれている必要があります：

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

**HTTP の場合**は、信号を**専用のリクエストで**送ってください。そうすれば、信号が読み取れない場合でも、電力の値は届きます。[トークン](#トークン)と、[Home Assistant から](#home-assistant-から)の `secrets.yaml` を使って、`configuration.yaml` の `rest_command:` の下に次のコマンドを追加し、Home Assistant を再起動してください：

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

次に、メーターのメッセージごとに実行される、このオートメーションです：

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

## 電圧

任意です。電力量の数値をより正確にし、家の電力制限が電力の上限をアンペアに換算するために使います。ない場合は、Nova は **設定** > **電気設備** の **相ごとの電圧** を使います。

**充電器の位置での 1 相の電圧** を送ってください：ヨーロッパでは約 230 V、アメリカでは 240 V です。2 相の間の 400 V や、アメリカのコンセントの 120 V は送らないでください。

誤った値は、**主幹ブレーカー** にとって危険です。単相で上限 9000、家が 3000 W 使っている場合、230 V では車に 26 A を許可します。トピックが `120` を送ると、Nova は最大 50 A まで許可してしまいます。

メーターが止まっても、Nova は最後に受け取った電圧を保持します。

## 受信した電力上限

任意です。ホームオートメーションで、例えばピーク時間帯に家の電力制限の上限を下げることができます。**受信した電力上限** には、数値ではなく、それが使う **トピック** を入力してください。

- Nova は、この値と自分で設定した上限のうち低いほうを使います。上限を上げることは決してできません。`0` で充電を一時停止します。
- **MQTT では、保持されたメッセージとして送ってください。** Nova は、再起動や **MQTT** または **測定値** を保存するたびに、それを忘れます。そして保持されたメッセージを、すぐに受け取り直します。
- **HTTP では、変更のたびに 1 回送ってください**（`grid_power_limit_w`）。再起動または保存の後は、再び送られるまで、自分で設定した上限だけが適用されます。時々もう一度送ると、より早く戻せます。
- 期限はありません。通常に戻すには、通常の上限を送ってください。

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

**家の電力制限** の **Nova が見ている状態** で、**適用中の電力の上限** に `4,000 W` と表示されます。

## HTTP で値を送る

MQTT ブローカーがない場合、または送信元が HTTP を好む場合に使ってください。値、単位、符号は MQTT と同じです。

1. [トークンを作成](#トークン)します。
2. **設定** > **測定値** で、送る各値の **取得元** に **HTTP** を選び、次に **保存** を押してください。その後、各行にアドレスと値の名前（*フィールド*）が表示されます。
3. 次のように値を送ります。
4. 行を確認してください：値と経過時間が表示されます。ケトルの電源を入れると、系統の電力が約 2,000 W 上がるはずです。

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` は、Nova のページを開くために入力するアドレスです。できれば IP アドレスを使ってください。充電器は `{"accepted":true}` で応答します。

| フィールド | 値 |
|---|---|
| `grid_power_w` | 家の電力（W または VA）：系統から受け取る場合はプラス、系統へ送る場合はマイナス |
| `grid_current_l1_a`、`grid_current_l2_a`、`grid_current_l3_a` | 各相の電流（A） |
| `grid_voltage_v` | ボルト（V）、[電圧](#電圧)を参照 |
| `grid_power_limit_w` | [受信した電力上限](#受信した電力上限)を参照 |
| `battery_power_w` | プラス：バッテリーが家に電力を供給している、マイナス：充電している |
| `solar_power_w` | [車に使える太陽光の電力](#車に使える太陽光の電力) |
| `grid_overrun` | `true` または `false`：[上限超過の信号](#上限超過の信号を送る) |

- **小数は使えます**：`2300.5`。ピリオドを使う数字だけ。引用符も単位も付けないでください。
- **W であり、決して kW ではありません。** 2.3 kW なら `2300` を送ってください。`2.3` を送ると、Nova は家が 2 W しか使っていないと判断します。家の電力制限は、もはや主幹ブレーカーを守れなくなります。
- **複数の値**は、1 つのメッセージに入れられます：`{"grid_power_w": 2300, "grid_voltage_v": 231}`。1 つでも拒否されると、どれも受け付けられません。
- **失われた値**：`null` を送ってください。例：`{"grid_power_w": null}`。Nova は、メーターが止まったかのように、すぐに反応します。最後の電圧と受信した電力上限は、引き続き使われます。
- **頻度**：MQTT と同様に、例えば 30 秒ごとなど一定の間隔で、新しい値だけを送ってください。値が止まった場合、Nova は **家の電力制限** で設定した時間が経過した後、止まったメーターに対して選んだ動作を適用します。
- **充電器のファームウェア更新中**は、メッセージが拒否されることがあります。次のメッセージは、新しい値で送ってください。古い値を後で送るために取っておくことは、決してしないでください。

### トークン

トークンは、送信元が充電器に値を渡せるようにする長い秘密の文字列です。

1. **設定** > **アクセス** を開きます。**HTTP トークン** の下で、**トークンを作成** を押します。
2. 設置者パスワードを入力して、確定します。
3. すぐに **コピー** を押してください。トークンは 1 回しか表示されません。

- 送信元すべてに **トークンは 1 つ** で、期限はありません。再起動やパスワードの変更の後も残ります。初期化すると削除されます。
- **値を送ることだけ** ができます。設定を変えたり、充電を操作したりすることはできません。
- 紛失した場合、または誰かに見られたと思う場合は、**トークンを変更** してください。古いトークンは直ちに使えなくなります。新しいトークンを、すべての送信元に渡してください。
- HTTP を使わなくなったら、**トークンを無効化** してください。すでに受け取った値は、送信元が止まったかのように古くなります。最後の電圧と最後に受信した電力上限は、再起動または設定の保存まで使われ続けます。

HTTP は**暗号化されません**。同じローカルネットワーク上の人が、トークンを読み取ったり、再送したり、偽の値を送ったりすることがあります。信頼できるネットワークでだけ使い、インターネットに公開することは決してしないでください。

### Home Assistant から

これは、1 つのセンサーの値を、変えずに 30 秒ごとに送ります。トークンを `secrets.yaml` に、`Bearer` の後に入れてください：

```yaml
nova_authorization: "Bearer <token>"
```

`configuration.yaml` に書き、Home Assistant を再起動してください：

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

次に、このオートメーションです：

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

- コマンドは `sensor.grid_power` をそのまま送ります。値は**W 単位**で、上の表の符号である必要があります。そうでない場合は、`payload` の**最後の行全体**を、合う 1 行に置き換えてください：
  - kW の場合：`{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - W で、符号を逆にする場合：`{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - kW **かつ** 符号を逆にする場合：`{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- `unavailable` または `unknown` のセンサーは、`null` として送られます。
- もう報告しないセンサーは **送られません**。古い値が新しく見えることは決してありません。この確認は削除しないでください。
- `mode: single` は、送信中のメッセージがあるうちは、2 つ目のメッセージを決して始めません。`timeout: 5` は 5 秒で諦めます。
- **ほかの値**の場合は、同じ方法で 2 つ目のコマンドと 2 つ目のオートメーションを作成し、各センサーが独自の確認を持つようにしてください。受信した電力上限には使わないでください。電力上限は、30 秒ごとではなく、変更のたびに 1 回送られます。

充電器がメッセージを拒否しても、Home Assistant はエラーを表示しません。**設定** > **システム** > **ログ** で `Status code` を確認し、[トラブルシューティング](troubleshooting.md#values-sent-over-http)を参照してください。

## 遅れた値

メーターによっては、電流（A）を電力（W）より遅れて送るものがあります。その場合、理由もなく充電が遅くなったり一時停止したりします。確認するには、車が充電していないときに、次を行ってください：

1. **測定値** で電力と電流を見ます。
2. ケトルの電源を入れ、1 分後に切ります。
3. 電流（A）× 約 230 は、電力（W）と同じように変化するはずです（三相の場合は、3 つの相を足します）。

電流が遅れる場合は、**相ごとの電流の上限（A）** を空欄にして、電力の上限だけを使ってください。三相の場合、そうすると、どの相も単独では保護されなくなります。

## 設定が失われた場合

Nova に **MQTT の設定を読み取れません** と表示される場合、MQTT はオフになり、設定は失われています。**MQTT** の設定を入力し直して保存し、次に **測定値** のすべてのトピックを入力してください。**受信した電力上限** を忘れないでください。これがないと、自分で設定した上限だけが適用され、それを知らせるものはありません。

## 詳細

**保持された値。** **保持された値を使う** はオフのままにしてください。保持されたメッセージは、何時間も前のものかもしれません。オフの場合、Nova はそれを無視し、**無視されたメッセージ** に数えます。オンの場合、Nova は `保持された値、測定の経過時間は不明` と表示します。家の電力制限では、電流を下げることだけができます。**受信した電力上限** は、どちらの設定でも受け付けられます。

**トピック。** `+` と `#` は使えません。先頭と末尾に `/` は使えません。先頭に `$` は使えません。それぞれ 1 回だけ使ってください。Nova 自身の **公開する値の基本トピック**（変更しない限り `nova/<device id>`）の下にあってはいけません。Nova は `<base>/availability` に `online` または `offline` を公開します。

**メーターなしでテスト。** L1 の行に `nova/meter/grid_current_l1` を設定している場合、次のコマンドで `12.5 A` と表示されます：

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

ブローカーがパスワードを求める場合は、テストコマンドに `-u <user> -P <password>` を追加してください。

