# Limite de puissance reçue

Facultatif. Votre domotique peut baisser la limite de puissance dans la journée, par exemple aux heures pleines.

Ne tapez pas de limite ici. Tapez le **topic** sur lequel votre domotique l’envoie, par exemple nova/meter/grid_power_limit.

Exemple : votre limite dans Délestage est de 9000. Votre domotique envoie 4000 aux heures pleines, puis de nouveau 9000. Aux heures pleines, la voiture n’a droit qu’à ce que la maison laisse libre sur ces 4000 W.

- Nova utilise la plus basse des deux limites. La valeur reçue ne peut jamais relever la vôtre. La valeur 0 met la charge en pause.
- La valeur est en W ou VA. Nova compte 1 VA pour 1 W, car les deux sont très proches dans une maison.
- Envoyez-la en message **retenu** (dans Home Assistant, **retain: true**) : le broker la garde et la redonne à Nova.

Nova oublie la limite reçue quand il redémarre, et quand vous enregistrez MQTT ou Mesures. Tant qu’elle n’est pas revenue, seule la limite de Délestage s’applique. Un message retenu revient tout de suite, même si **Utiliser les valeurs retenues** est décoché.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#5-power-limit-topic-optional)
