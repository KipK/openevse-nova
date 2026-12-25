# Limite de puissance reçue

Facultatif. Pour réduire la puissance disponible aux heures pleines, saisissez le topic MQTT de la limite en W ou VA, par exemple nova/meter/grid_power_limit.

Nova applique la plus basse des deux limites. **0 suspend la charge.**

Envoyez cette limite avec **retain: true**. Après un redémarrage ou un enregistrement de MQTT ou Mesures, seule la limite locale s’applique jusqu’au prochain message.

[Guide complet](../../fr/home-meter.md#limite-de-puissance-reçue)
