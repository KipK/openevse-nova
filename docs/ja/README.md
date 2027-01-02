[English](../en/README.md)

# OpenEVSE Nova

車の充電の進み具合を確認し、いつ充電するかをスマートフォンやパソコンから選べます。

## やりたいことは？

- [Nova を開いて車を充電する](user-guide.md)
- [夜間に充電する](scheduled-charging.md)、または [ブーストですぐに開始する](scheduled-charging.md#今すぐ車が必要な場合)
- [ソーラーの余剰電力を使う](solar-charging.md)
- [カードを持つ人だけが充電できるようにする](badges.md)
- [車のバッテリーを確認し、80 % で停止する](vehicle.md)
- [家の電力使用量が増えると充電が遅くなる理由を調べる](load-shedding.md)
- [スマートフォンに Nova を追加する](https-access.md)
- [自分の言語でページを使う](user-guide.md#言語を選ぶ)
- **[車が充電できない、または充電器が見つからない](troubleshooting.md)**

Wi-Fi に接続している人は誰でも、充電の開始や停止、スケジュールの変更ができます。開始時に [カードを必須にする](badges.md) こともできます。そのほかの設定には設置者のパスワードが必要です。ただし、[ページを開放する](installation.md#ページごとにパスワードを求めるかを選ぶ) 場合は除きます。

## Nova のインストールと設定

- **[オリジナルのファームウェアから Nova に切り替える](switch-to-nova.md)**
- [USB で Nova をインストールする](install-usb.md)：新しい基板、または応答しなくなった充電器
- [初回設定、Wi-Fi、アップデート](installation.md)
- [最大電流、安全確認、電流の校正](charger-settings.md)（設置者向け）
- [電力メーターとホームオートメーションを接続する](home-meter.md)
- [HTTP と WebSocket API で連携を作る](../../api/README.md)
- [Home Assistant で Nova を表示・操作する](home-assistant.md)
- [家の電力制限](load-shedding.md#簡単な設定) と [ソーラーの設定](solar-charging.md#簡単な設定)
- [HTTPS で安全にアクセスする](https-access.md#必要なもの)

充電器の設置は、資格を持つ電気工事士に依頼してください。回路に対して最大電流を高く設定しすぎると、配線が過熱するおそれがあります。
