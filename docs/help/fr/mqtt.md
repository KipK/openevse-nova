# MQTT

Nova lit votre compteur via un **broker** : un serveur de votre réseau qui transmet des messages. Il fait souvent partie de la domotique.

Cochez **Activer MQTT**, puis remplissez :

- **Hôte du broker** : son adresse IP, par exemple 192.168.1.10. Avec le module complémentaire Mosquitto, c’est l’adresse IP de Home Assistant. Un nom qui finit par .local ne fonctionne pas.
- **Port du broker** : 1883 dans la plupart des cas.
- **Utilisateur** et **Mot de passe** : ceux du broker, s’il en demande.
- **Identifiant client** et **Topic de base des valeurs publiées** : laissez-les vides. Nova utilise alors des noms formés avec l’identifiant de l’appareil.

Après avoir enregistré, **Connexion** doit indiquer Connecté. Si la dernière erreur est « La réponse du broker est illisible. », choisissez **MQTT 3.1.1** dans **Protocole**.

**Messages ignorés** compte ce que Nova n’a pas utilisé :

- **retenus** : d’anciennes valeurs gardées par le broker. Il est normal d’en voir quelques-uns.
- **topic inconnu** : un message que Nova n’a pas demandé.
- **trop gros** : un message qui ne peut pas être un simple nombre.

Ouvrez ensuite **Mesures** pour choisir les valeurs.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#connect)
