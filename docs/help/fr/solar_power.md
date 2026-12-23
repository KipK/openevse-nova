# Puissance solaire pour la voiture

Une puissance que la voiture peut utiliser, de préférence en W (les VA sont acceptés), pas en kW. Tapez le **topic**, pas un nombre. Exemple : nova/meter/solar_power.

Elle sert quand **Ce que Nova suit** est Puissance solaire pour la voiture. Nova la prend telle quelle : il ne retire ni la maison ni la batterie.

Ce peut être :

- **la production de vos panneaux**, si vous envoyez au réseau sans que votre compteur le montre. La maison n’est alors pas retirée : la voiture achète davantage ;
- **une valeur calculée par votre domotique** : ce que les panneaux pourraient donner maintenant, moins la consommation de la maison **sans la voiture**, moins ce que la batterie doit recevoir d’abord.

Retirez la voiture de la consommation de la maison, sinon la charge s’arrête d’elle-même sans cesse. Si l’envoi au réseau est limité ou nul, la production seule ne convient pas : les panneaux sont bridés.

Envoyez-la à intervalle fixe, et seulement tant que sa source donne des nouvelles. Une ancienne valeur ferait charger la voiture sur le réseau.

[Guide complet](../../fr/home-meter.md#puissance-solaire-pour-la-voiture)
