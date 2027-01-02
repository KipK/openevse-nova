# Netzstrom

Tragen Sie dies nur ein, wenn das Lastmanagement den Strom je Phase begrenzt.

Richten Sie eine Quelle für jede Phase ein, die die Wallbox nutzt (ein MQTT-Topic wie nova/meter/grid_current_l1 oder HTTP). Jeder Wert muss die ganze Phase erfassen, das Auto eingeschlossen, in Ampere.

Prüfen Sie, dass Ampere und Watt sich gemeinsam ändern. Verspätete Werte können unnötige Pausen verursachen.

[Vollständige Anleitung](../../de/home-meter.md#verspätete-werte)
