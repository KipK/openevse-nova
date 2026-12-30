# Courant réseau

Remplissez ce champ seulement si le délestage limite le courant par phase.

Choisissez une source par phase utilisée par la borne (un topic MQTT comme nova/meter/grid_current_l1, ou HTTP). Chaque mesure doit inclure toute la consommation de cette phase, voiture comprise, en ampères.

Vérifiez que les ampères et les watts évoluent ensemble. Des mesures décalées peuvent provoquer des pauses inutiles.

[Guide complet](../../fr/home-meter.md#valeurs-en-retard)
