# Napětí

Volitelné. Bez údaje použije Nova napětí nastavené v části **Elektroinstalace**.

Posílejte **napětí na každé fázi u nabíjecí stanice** přes topic MQTT, například nova/meter/grid_voltage, nebo přes HTTP. U nabíjecí stanice 230 V se vyhněte údaji 400 V mezi fázemi. U nabíjecí stanice 240 V se vyhněte údaji zásuvky 120 V.

Nízký údaj může způsobit, že omezení odběru dovolí víc, než je limit vaší přípojky.

[Celý návod](../../cs/home-meter.md#napětí)
