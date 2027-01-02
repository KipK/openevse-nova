[English](../en/home-assistant.md) · [すべてのガイド](README.md)

# Home Assistant での Nova

Home Assistant で充電器を表示できます。許可すれば操作もできます。オンにするまで、何も追加されません。

このページは、Home Assistant で充電器を表示する方法についてです。MQTT を使わずに、メーターや車の値だけを送りたい場合は、[HTTP で値を送る](home-meter.md#http-で値を送る)を参照してください。

## オンにする

**MQTT** 連携を有効にした Home Assistant と、[同じブローカーに接続された](home-meter.md#ブローカーに接続する) Nova が必要です。

1. Nova で、設置者パスワードを使って **設定** > **MQTT** を開きます。
2. **Home Assistant** にチェックを入れ、**保存** を押します。
3. 30 秒以内に、Home Assistant の **設定** > **デバイスとサービス** > **MQTT** に、新しい機器が 1 つ表示されます。名前は充電器の名前です。

Home Assistant から充電器を操作するには、**コマンドを受け付ける** にもチェックを入れてください。**その場合、ブローカーに発行できる人は誰でも充電を操作できます。** ブローカーは、パスワードを設定して、家庭のネットワーク内に置いてください。[接続を暗号化する](home-meter.md#接続を暗号化する)こともできます。

家の電力制限またはソーラー充電を有効にしている場合は、保存する前に[こちら](#設定を変更する前に)をお読みください。

## ダッシュボード用のカード

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) は、ダッシュボードから充電器を表示し、操作できます。表示内容は、状態、電力、電流の上限、モード、Boost、充電の上限です。充電器を選ぶと、残りの項目はカードが見つけます。

<img src="../images/home-assistant-card.png" alt="カード：ソーラー充電 2.5 kW、バッテリー 64%（上限 80%）、電流のスライダー、モード、一時停止と Boost" width="320">

インストールには、Home Assistant 2026.11 以降と、管理者アカウントが必要です。

1. Home Assistant で、**設定** > **Marketplace** > **リンクから追加** を開きます。
2. `https://github.com/KipK/openevse-nova-card` を貼り付けて追加し、次に **OpenEVSE Nova Card** をインストールします。
3. ページを再読み込みします。ダッシュボードで、カード **OpenEVSE Nova** を追加し、充電器を選んでください。

**コマンドを受け付ける** がオフの場合、カードは表示するだけです。カードの見方や、問題が起きたときは、[カードのガイド](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md)を参照してください。

## 表示される項目

名前は、Home Assistant の言語に関係なく英語です。充電器に電力もネットワークもない場合は、すべて「利用できません」と表示されます。

- **充電**：Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **上限とモード**：Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **ソーラー充電を有効にしている場合**：Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **家の電力制限を有効にしている場合**：Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **どちらか一方を有効にしている場合**：Grid power.
- **[車の値のトピック](vehicle.md)を設定している場合**：Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, および 2 つの設定 Session battery limit と Session range limit。
- **[カードが必要な場合](badges.md)**：Badge access, Start without badge allowed. カードの名前や番号は、決して表示されません。
- **スケジュールを有効にしている場合**：In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. 時間帯は Home Assistant ではなく、Nova で変更します。

**Charge enabled** は、あなたが操作するまで充電が停止しているとき、オフになります：モードがオフの場合、一時停止、ほかの理由による停止、到達した今回の充電の上限、または[開始を待っている](user-guide.md#start-each-charge-yourself)車のときです。Nova が、例えばスケジュールや日射を待つだけのときは、オンのままです。

**Current limit** は、あなたが選んだ値です。**Permitted current** は、Nova が今許可している電流で、**Limited by** はその理由を示します。**Current**（電流）は、車が実際に使っている電流です。

**Total energy**（累計電力量）は、エネルギーダッシュボードに追加できます。

## 例：充電が止まったときに通知を受け取る

新しいオートメーションを作成し、YAML で開いて、次を貼り付けてください。2 つのエンティティ ID は、ご自身のものに置き換えてください。機器のページで **Charging**（充電中）をクリックし、歯車アイコンを押して、**エンティティ ID** をコピーしてください。**Session energy**（今回の電力量）も同じようにコピーしてください。`notify.mobile_app_my_phone` は、ご自身のスマートフォンに置き換えてください。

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

## 操作を許可する

**コマンドを受け付ける** にチェックを入れると、次の機能も使えるようになります：

- **Charge enabled** はスイッチになります：オフで一時停止、オンで再開します。Nova が再開を拒否した場合、スイッチはオフのままになり、**Command refused** に理由が表示されます。スイッチを繰り返しオンにするオートメーションは使わないでください。到達した今回の充電の上限が解除され、充電が再び始まってしまいます。充電器に不具合がある場合は、このスイッチではなく **Status** を信じてください。充電器がカードを求める場合は、[カードなしで開始](badges.md#カードなしで開始する)が許可されている場合にだけ、充電を開始します。
- ボタン：**Boost until unplugged**、**Stop Boost**、**Clear session limit**。
- **Temporary limit command**：mA 単位の電流、空白、秒単位の時間（1 分から 24 時間）。`8000 7200` は、2 時間の 8 A を意味します。`0` で解除します。充電器の時計が合っている必要があります。この欄には、拒否された場合でも最後に送ったコマンドが表示されることがあります。結果は **Temporary limit** と **Temporary limit left** で確認してください。
- **Command refused**：コマンドが適用されなかった理由を示すイベントです。

5 つの値は、変更できる設定になります：**Charging mode**（充電モード、一覧から選択）、**Current limit**（6 A から設置の最大値まで）、**Boost time**、**Session energy limit**、**Session time limit**。最後の 3 つでは、`0` は「なし」を意味します。それ以外では、Boost には少なくとも 15 分、エネルギーには 1 kWh、時間には 5 分を指定してください。設置の最大値が 6 A より低い場合、**Current limit** は変更できません。

[車の値のトピック](vehicle.md)を設定していると、**Session battery limit**（%）と **Session range limit**（km または mi）は、その値で充電を止めます。`0` は「なし」です。Nova が車の値を持っていない間は、上限は拒否されます。**コマンドを受け付ける** にチェックを入れる、または外すと、これら 2 つも置き換えられます。

Nova と設置者の上限は引き続き適用されます。設置者の設定は、どれも変更できません。

**コマンドを受け付けるにチェックを入れる、または外すと**、これら 5 つと **Charge enabled** は新しいエンティティに置き換えられます。付けた名前と、それを使うオートメーションは失われます。後でオートメーションを確認してください。そのため、早めに決めてください。

### スライダー 2 つで一時的な上限を設定する

スクリプトを作成し、YAML で開いて次を貼り付けてください。ID は、ご自身の **Temporary limit command** エンティティの ID に置き換え、`16` はご自身の最大値に置き換えてください。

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

実行すると、Home Assistant が電流と時間を尋ねます。

## 使い方のコツ

- **コマンドは失われることがあります**。例えば **MQTT** の設定を保存している間などは、メッセージなしで失われます。重要なコマンドの後は **Status** を確認してください。ネットワークが不安定な場合、コマンドは最大 45 秒遅れて届くこともあります。
- **[言語を追加](user-guide.md#choose-your-language)すると MQTT が止まります**。最長 30 秒間、充電器は利用できないと表示されます。その間に送られたコマンドは失われます。
- **今回の充電の上限を、同じ値で何度も送らないでください。** そのたびにカウントが 0 から始まり、上限に届かないことがあります。
- **モードや電流の上限を絶えず変更しないでください**（数秒ごとや数分ごと、一日中）。変更のたびに充電器のメモリに書き込まれることがあり、メモリは劣化します。
- **停止が拒否された場合**（**Command refused** に `busy` または `outcome_unknown` と表示される）は、**Status** を確認してください。車がまだ充電している場合は、もう一度送ってください。
- コマンドを自分で発行する場合は、`retain` を決して設定しないでください。Nova は保持されたコマンドを無視しますが、MQTT 3.1.1 では、古いコマンドが新しいものとして戻ることがあります。例えば、2 つのブローカーが連携されている場合です。

## 設定を変更する前に

これら 2 つのチェックボックスを含め、**MQTT** の設定を保存すると、Nova はメーターの値を忘れて再接続します。家の電力制限が有効な場合、設定どおりに、新しい値が届くまで充電は一時停止するか、6 A まで下がります。これには 1 分以上かかることがあります。ソーラー充電も同じです。その影響が問題にならない時間を選んでください。

## ブローカーにアクセスのルールがある場合

Mosquitto アドオンを既定の設定で使っている場合は、この部分を読み飛ばしてください。

`nova/garage` は、**MQTT** ページの **公開する値の基本トピック** に置き換えてください。Nova には次が必要です：

- `nova/garage/#` と `homeassistant/#` に書き込めること；
- `nova/garage/set/+`（コマンド）と `homeassistant/status` を読み取れること；
- 使っている場合は、[測定値のトピック](home-meter.md#測定値を選ぶ)と[車のトピック](vehicle.md#ブローカーが拒否する場合)を読み取れること。

Mosquitto のアクセスファイルの場合：

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

コマンドを送っても何も起こらない場合は、`set/+` の読み取りが許可されているか確認してください。Mosquitto はこれについてメッセージを出しません。ほかのブローカーでは、Nova のページに `ブローカーがコマンドを通しません。` と表示されることがあります。測定値は引き続き使えます。代わりに接続が切れ続ける場合は、2 つのチェックボックスを外すか、ルールを修正してください。

MQTT 3.1.1 では、コマンドのトピック上で 512 バイトを超えるメッセージが接続を切断します。そのメッセージが保持されていた場合は、ブローカーで削除してください。

`nova/garage/set/` の下のコマンドトピックは、`mode`、`current_limit_ma`、`temporary_limit`、`boost_s`、`session_limit_wh`、`session_limit_s`、`session_limit_soc_pct`、`session_limit_range`、`charge_enabled`（`ON` で再開、`OFF` で一時停止）、そして `boost`、`stop_boost`、`clear_session_limit`（`PRESS` を送る）です。`mode` には `normal`、`off`、`solar`、`scheduled` を指定します。ほかのトピックは、名前の末尾の単位（mA、s、Wh、%）の整数を指定します。`session_limit_range` は、航続距離に選んだ単位（km またはマイル）で指定します。`temporary_limit` は、mA、空白、秒を指定します。

## すべてを削除する

1. MQTT を有効なままにしてください。**設定** > **MQTT** で、**Home Assistant**（および **コマンドを受け付ける**）のチェックを外し、**保存** を押してください。
2. 30 秒待つと、機器が Home Assistant から消えます。

機器が残る場合（その間に充電器が再起動した場合）は、**Home Assistant** にチェックを入れて保存し、次にチェックを外して、もう一度保存してください。

先に MQTT をオフにした場合、ブローカーを変更した場合、充電器を交換した場合、またはリセットした場合は、Home Assistant で機器を削除してください：**設定** > **デバイスとサービス** > **MQTT** を開き、機器を開いてから、メニューの **削除** を押してください。
