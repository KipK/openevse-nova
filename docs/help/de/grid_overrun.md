# Signal Grenzüberschreitung

Optional. Ihr Zähler oder Ihre Hausautomatisierung meldet **ON**, wenn Ihre vertraglich vereinbarte Leistung überschritten wird, sonst **OFF**. Das Signal kann den Strom nur senken.

Kommt innerhalb der Verzögerung kein Zählerwert über der Grenze an, fällt das Laden auf 6 A. Ein Auto mit 7,4 kW erreicht 6 A nach höchstens 23 Sekunden, bei einem verspäteten Wert nach 38 Sekunden. Lassen Sie 15 Sekunden. Mit 10 Sekunden haben Sie bei 6 kVA mehr Spielraum (18 und 28 Sekunden).

Bei 6 A pausiert das Signal das Laden nur, wenn keine aktuellen Zählerwerte vorliegen, und dann so lange, bis es ausgeschaltet wird, selbst wenn der Zähler sofort wieder antwortet.

Verwenden Sie für das Signal und in Nova dieselbe Grenze.

Senden Sie das Signal mit jeder Zählernachricht, ob es ein- oder ausgeschaltet ist, nie mit einem Timer, der den letzten Zustand wiederholt. Ein ON, das nicht erneut gesendet wird, gilt höchstens 15 Minuten.

[Vollständige Anleitung](../../de/load-shedding.md#das-signal-grenzüberschreitung)
