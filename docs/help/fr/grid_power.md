# Puissance réseau

La puissance de **toute la maison**, voiture comprise : le total, si vous êtes en triphasé. Le délestage avec une limite de puissance en a besoin, comme la charge solaire qui suit le réseau.

Tapez le **topic**, pas un nombre. Exemple : nova/meter/grid_power. Choisissez la puissance (W ou VA), pas l’énergie (kWh).

- **Positive** : la maison consomme du réseau.
- **Négative** : la maison renvoie du courant vers le réseau. Sans panneaux solaires, cela ne doit jamais s’afficher.

Exemple : la maison consomme 1,24 kW. Le topic doit envoyer 1240, pas 1.24.

Pour vérifier, allumez une bouilloire : la valeur doit monter d’environ 2 000 W.

- **Sens inversé ?** Inversez le signe dans votre domotique (**factor: -1** dans l’exemple du guide).
- **Environ 1000 fois trop petit ?** Votre compteur envoie des kW : convertissez en W (**factor: 1000**).

**W ou VA ?** Certains compteurs, comme le Linky, donnent des VA (voltampères), une unité proche du watt : dans le même sens, le nombre de VA n’est jamais plus petit que celui de W. Nova compte 1 VA pour 1 W. C’est prudent pour le délestage, pas toujours pour la charge solaire : avec la batterie d’abord, il faut des W.

**Linky avec panneaux solaires :** envoyez une seule valeur, soutiré moins injecté, jamais deux topics. **Linky triphasé en mode standard :** le soutiré est total_apparent_power.

[Guide complet](../../fr/home-meter.md#automatisation-home-assistant)
