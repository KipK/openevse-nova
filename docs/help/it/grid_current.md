# Corrente di rete

Compila questo campo solo se il limite casa limita la corrente per fase.

Imposta una sorgente per ogni fase usata dalla wallbox (un topic MQTT come nova/meter/grid_current_l1, oppure HTTP). Ogni lettura deve coprire tutta la fase, auto compresa, in ampere.

Controlla che ampere e watt cambino insieme. Letture in ritardo possono causare pause inutili.

[Guida completa](../../it/home-meter.md#valori-in-ritardo)
