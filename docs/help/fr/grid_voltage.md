# Tension

Facultatif. La tension d’**une phase à la borne** : environ 230 V en Europe, 240 V aux États-Unis. Tapez le **topic**, pas le nombre de volts. Exemple : nova/meter/grid_voltage.

- N’envoyez pas 400 V : en Europe, c’est la tension entre deux phases.
- N’envoyez pas 120 V : en Amérique du Nord, c’est la tension d’une prise murale, pas celle d’une borne en 240 V.

Nova s’en sert deux fois : pour compter l’énergie de la charge, et pour convertir en ampères la limite de puissance du délestage.

Une valeur fausse a de vraies conséquences. Exemple : votre limite est de 9000 et la maison consomme 3000 W sans la voiture, en monophasé. À 230 V, la voiture peut prendre 26 A. Si le topic envoie 120, Nova autorise jusqu’à 50 A, bien plus que votre limite.

Si vous laissez cette ligne vide, Nova utilise la tension réglée dans **Réglages, Installateur**. C’est aussi le cas après un redémarrage ou un enregistrement, tant qu’aucune valeur n’est arrivée.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#6-voltage)
