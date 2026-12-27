[English](../en/https-access.md) · [Tous les guides](README.md)

# Ajouter Nova à votre téléphone

Pour accéder rapidement à la borne, [ouvrez Nova](user-guide.md#retrouver-la-borne) et ajoutez la page à vos favoris.

Pour installer l’application avec sa propre icône, il vous faut une adresse **https://**. Si votre adresse commence par **http://**, vous pouvez continuer à utiliser votre favori ou demander à la personne qui gère votre réseau de [configurer HTTPS](#ce-quil-faut).

## Installer Nova sur votre téléphone

Ouvrez d’abord votre adresse en `https://`.

**Android, avec Chrome** (pas en navigation privée) :

1. Ouvrez **Réglages** dans Nova.
2. Appuyez sur **Installer sur mon téléphone**, puis confirmez.

Pas de bouton ? Ouvrez le menu de Chrome et choisissez **Ajouter à l’écran d’accueil**, puis **Installer**. Le bouton est aussi absent quand Nova est déjà installé. Pour créer l’application, Chrome envoie l’adresse de la page à Google.

**iPhone ou iPad, avec Safari**

1. Touchez le bouton **Partager**.
2. Touchez **Sur l’écran d’accueil**.

Si vous aviez déjà ajouté Nova à l’écran d’accueil en `http://`, retirez cette icône et recommencez.

---

## Configurer HTTPS sur le réseau

Nova utilise HTTP. Pour fournir une adresse HTTPS, un serveur ou une box doit relayer les demandes vers Nova. C’est le rôle du **proxy inverse**. Remplacez `nova.example.org` par votre nom de domaine dans les exemples.

### Ce qu’il faut

- Un certificat valable pour ce nom : le navigateur ne doit afficher aucun avertissement.
- Un nom réservé à Nova : `https://nova.example.org/` fonctionne, `https://example.org/nova/` non.

**Réfléchissez avant de l’ouvrir sur Internet.** Toute personne qui atteint Nova peut lancer et arrêter une charge, et utiliser toutes les pages qui [ne demandent pas le mot de passe](installation.md#choisir-les-pages-qui-demandent-le-mot-de-passe) : avec **Firmware** ouverte, elle peut prendre le contrôle de la borne. Un proxy ouvert sur Internet doit demander sa propre connexion.

### Régler Nova

Faites-le depuis l’adresse habituelle en `http://` de la borne.

1. Ouvrez **Réglages** > **Réseau** et déverrouillez avec le mot de passe installateur.
2. Dans **Noms d’hôte supplémentaires**, saisissez le nom seul, par exemple `nova.example.org`.
3. Appuyez sur **Enregistrer**, puis sur **Redémarrer Nova**.

N’ajoutez que des noms que vous contrôlez.

### Régler le proxy

Pour la personne qui gère le proxy. Il doit :

- garder les en-têtes `Host` et `Origin` tels que le navigateur les envoie : Nova s’en sert pour refuser les autres sites ;
- n’ajouter aucun en-tête CORS (`Access-Control-…`) et ne pas répondre lui-même aux demandes `OPTIONS` : il les transmet à Nova. Sinon un autre site pourrait modifier une page ouverte depuis votre navigateur ;
- transmettre les connexions WebSocket, pour les valeurs en direct ;
- accepter des demandes d’au moins 2 Mo, pour les mises à jour du firmware ;
- s’il demande une connexion, utiliser une **page de connexion**, pas la fenêtre de mot de passe du navigateur (HTTP Basic) ;
- ne pas transmettre les cookies à Nova, qui n’a que très peu de place pour eux ;
- demander une connexion s’il est accessible depuis Internet.

Un exemple nginx à adapter : nom, fichiers du certificat et adresse de la borne. Il n’a **aucune connexion** : ajoutez la vôtre avant de l’ouvrir sur Internet.

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name nova.example.org;

    ssl_certificate     /etc/nginx/certs/nova.example.org.pem;
    ssl_certificate_key /etc/nginx/certs/nova.example.org.key;

    # Firmware updates are larger than the 1 MB that nginx allows by default.
    client_max_body_size 2m;

    location / {
        proxy_pass http://192.168.1.50;    # the address of your charger
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Cookie "";
    }
}
```

#### Quand quelque chose ne va pas

| Ce que vous voyez | Pourquoi | Que faire |
|---|---|---|
| Seulement une erreur `origin_rejected` | Nova ne connaît pas le nom, ou le proxy modifie `Host` | Ajoutez le nom dans **Noms d’hôte supplémentaires** et redémarrez. Vérifiez que le proxy garde `Host` |
| **Connexion à la borne perdue**, **La borne a refusé la connexion en direct** ou **Résultat inconnu**, avec **Recharger la page** | Votre connexion au proxy a peut-être expiré, ou la borne est éteinte | Appuyez sur **Recharger la page** et reconnectez-vous. Une page d’erreur signifie que le proxy ne joint pas la borne |
| La page s’ouvre mais n’affiche jamais les valeurs en direct | Le proxy ne transmet pas WebSocket | Vérifiez les lignes `Upgrade` et `Connection` |
| Une mise à jour reste à 100 % jusqu’à une minute | Le proxy reçoit d’abord le fichier entier | Attendez |
| Une mise à jour échoue avec `Connexion interrompue ou réponse inattendue` | Le proxy refuse les grosses demandes | Autorisez au moins 2 Mo, ou faites la mise à jour depuis l’adresse `http://` |
| Certains enregistrements échouent, ou la page affiche `Unexpected EOF while reading request` | Le cookie de connexion arrive jusqu’à Nova | Supprimez les cookies dans le proxy (`proxy_set_header Cookie "";`) |
| Le navigateur redemande sans cesse un mot de passe | Le proxy utilise la fenêtre de mot de passe du navigateur | Utilisez une page de connexion |
