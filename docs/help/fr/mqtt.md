# MQTT

Le **broker** transmet les mesures du compteur à Nova. Activez MQTT et saisissez son adresse IP, son port (souvent **1883**) et ses identifiants si nécessaire. Les noms en .local ne fonctionnent pas.

Avec Mosquitto installé dans Home Assistant, utilisez l’adresse IP de Home Assistant.

La **Connexion chiffrée (TLS)** cache votre mot de passe et vos mesures aux autres appareils du réseau. Activez-la si votre broker la propose, en général sur le port **8883**. Le certificat à choisir dépend de celui du broker :

- **Let’s Encrypt** : aucun.
- **Autre autorité publique** : le certificat racine de cette autorité.
- **Fait par vous** : celui de votre autorité (le fichier **ca.crt** du guide).

Une fois un certificat enregistré, Nova n’accepte plus que lui. Ne choisissez jamais un fichier qui contient une clé. L’hôte du broker doit être le nom ou l’adresse écrits dans son certificat.

Appuyez sur **Enregistrer**. Quand **Connexion** indique **Connecté**, ouvrez **Mesures**.

[Guide complet](../../fr/home-meter.md#se-connecter-au-broker)
