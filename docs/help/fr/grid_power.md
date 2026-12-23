# Puissance réseau

La puissance de **toute la maison**, voiture comprise : le total, si vous êtes en triphasé. Une limite de puissance dans Délestage en a besoin.

Tapez le **topic**, pas un nombre. Exemple : nova/meter/grid_power. Choisissez la puissance (W ou VA), pas l’énergie (kWh).

- **Positive** : la maison consomme du réseau.
- **Négative** : la maison renvoie du courant vers le réseau. Sans panneaux solaires, cela ne doit jamais s’afficher.

Exemple : la maison consomme 1,24 kW. Le topic doit envoyer 1240, pas 1.24.

Pour vérifier, allumez une bouilloire : la valeur doit monter d’environ 2 000 W.

- **Sens inversé ?** Inversez le signe dans votre domotique. Dans la recette A du guide, mettez **factor: -1**.
- **Environ 1000 fois trop petit ?** Votre compteur envoie des kW. Convertissez en W : dans la recette A, mettez **factor: 1000**. Sinon, le délestage ne ralentit jamais la charge.

**W ou VA ?** Certains compteurs, comme le Linky, donnent des VA. Envoyez la valeur telle quelle : Nova compte 1 VA pour 1 W. Le nombre de VA n’est jamais plus petit que le nombre de W : Nova ne peut donc être qu’un peu plus prudent.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#2-recipe-a-home-assistant-automation-recommended-for-json-only-sources)
