# Tensione

Facoltativa. Senza lettura, Nova usa la tensione impostata in **Impianto elettrico**.

Invia la **tensione per fase alla wallbox**, tramite un topic MQTT come nova/meter/grid_voltage, oppure tramite HTTP. Per una wallbox a 230 V, evita la lettura di 400 V tra le fasi. Per una wallbox a 240 V, evita la lettura di una presa a 120 V.

Una lettura troppo bassa può far sì che il limite casa lasci passare più potenza di quella consentita dalla fornitura.

[Guida completa](../../it/home-meter.md#tensione)
