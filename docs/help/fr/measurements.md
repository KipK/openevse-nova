# Mesures

Pour chaque valeur, choisissez une **Source** :

- **MQTT** : connectez d’abord Nova au broker, puis saisissez le nom du message, appelé **topic**, par exemple nova/meter/grid_power.
- **HTTP** : votre émetteur donne la valeur à Nova. Créez d’abord un jeton dans **Accès**.

Pour limiter la puissance, renseignez **Puissance réseau**. Pour limiter le courant, renseignez chaque phase utilisée. Laissez les autres désactivées.

Après **Enregistrer**, Nova attend de nouvelles mesures. Le délestage peut suspendre la charge ou la limiter à 6 A en attendant.

[Guide complet](../../fr/home-meter.md#choisir-les-mesures)
