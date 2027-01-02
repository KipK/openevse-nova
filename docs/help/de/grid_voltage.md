# Spannung

Optional. Ohne Messwert verwendet Nova die Spannung, die unter **Elektroinstallation** eingestellt ist.

Senden Sie die **Spannung pro Phase an der Wallbox**, über ein MQTT-Topic wie nova/meter/grid_voltage oder über HTTP. Bei einer Wallbox für 230 V vermeiden Sie den Messwert von 400 V zwischen den Phasen. Bei einer Wallbox für 240 V vermeiden Sie einen Messwert von 120 V aus einer Steckdose.

Ein zu niedriger Messwert kann dazu führen, dass das Lastmanagement mehr Leistung zulässt, als Ihre Grenze erlaubt.

[Vollständige Anleitung](../../de/home-meter.md#spannung)
