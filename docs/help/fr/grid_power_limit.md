# Limite de puissance reçue

Facultatif. Pour réduire la puissance disponible aux heures pleines, votre domotique envoie la limite en W ou VA.

Nova applique la plus basse des deux limites. **0 suspend la charge.**

- **MQTT** : envoyez-la avec **retain: true**.
- **HTTP** : envoyez-la une fois à chaque changement.

Tant qu’aucune valeur n’arrive, aussi après un redémarrage ou un enregistrement de MQTT ou Mesures, la limite de puissance du **Délestage** s’applique.

[Guide complet](../../fr/home-meter.md#limite-de-puissance-reçue)
