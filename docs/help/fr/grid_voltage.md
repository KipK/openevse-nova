# Tension

Facultatif. Sans mesure, Nova utilise la tension réglée dans **Installation électrique**.

Envoyez la tension **par phase à la borne**, par un topic MQTT comme nova/meter/grid_voltage, ou en HTTP. Pour une borne en 230 V, évitez la mesure de 400 V entre phases. Pour une borne en 240 V, évitez celle d’une prise en 120 V.

Une valeur trop basse peut fausser le délestage et permettre de dépasser votre abonnement.

[Guide complet](../../fr/home-meter.md#tension)
