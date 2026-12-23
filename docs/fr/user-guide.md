[English](../en/user-guide.md) · [Tous les guides](README.md)

# Guide d’utilisation

Pour l’usage quotidien. Pour mettre en service une borne neuve, voyez le [guide d’installation](installation.md).

> Nova est au début de son développement et pas encore validé avec une vraie voiture. Toute personne connectée à votre Wi-Fi peut lancer ou arrêter la charge.

## Retrouver la borne

Depuis un téléphone ou un ordinateur connecté à votre Wi-Fi, ouvrez au choix :

- le nom, par exemple `http://nova-a1b2c3.local` ;
- le numéro, par exemple `http://192.168.1.50`. La liste des appareils de votre box l’indique.

Certains appareils ne comprennent pas les noms en `.local` : utilisez alors le numéro. Gardez la page en favori.

La page est en français ou en anglais, selon la langue de votre téléphone. Vous pouvez la changer dans **Réglages**, sous **Langue**.

## Recharger la voiture

Branchez la voiture. En mode **Normal**, la charge démarre toute seule, sauf si vous l’aviez mise en pause.

## L’écran Charge

![L’écran Charge : puissance, maximum autorisé, courant, énergie, durée, mode et bouton Mettre en pause](../images/fr/charging.png)

Le haut de l’écran dit ce qui se passe, par exemple **Véhicule débranché**, **Véhicule branché**, **Charge en cours** ou **Charge en pause**.

| À l’écran | Signification |
|---|---|
| **Puissance** | la vitesse de la charge, en kW |
| **Maximum autorisé** | le courant le plus fort que la voiture peut prendre en ce moment |
| **Limite choisie** | la limite que vous avez choisie |
| **Courant mesuré** | ce que la voiture prend maintenant |
| **Énergie fournie** | l’énergie donnée depuis le branchement |
| **Durée de charge** | le temps passé à charger depuis le branchement |

**Détails** montre toutes les limites et ce qui bloque la charge. Une valeur grisée est ancienne. L’onglet **Historique** ne fait rien pour l’instant.

## Les modes de charge

- **Normal** : la voiture charge dès qu’elle le peut. C’est le mode habituel.
- **Solaire** : la voiture charge avec l’électricité solaire que la maison n’utilise pas. Proposé quand la [charge solaire](solar-charging.md) est activée.
- **Arrêt** : la borne ne charge pas tant que vous ne choisissez pas **Normal**. L’arrêt reste actif même après une coupure de courant.

## Pause et reprise

Appuyez sur **Mettre en pause** pour arrêter un moment, et sur **Reprendre** pour continuer. Un appui court sur le bouton de la borne fait de même dans les modes **Normal** et **Solaire**.

Une coupure de courant ou un redémarrage annule une pause : la borne peut alors repartir, ou afficher **Mise en pause par le contrôleur.** et attendre **Reprendre**. En mode **Solaire**, la voiture peut aussi repartir au prochain soleil. Pour qu’elle reste arrêtée, choisissez **Arrêt**.

Après une pause, la borne attend au moins 30 secondes avant de repartir. L’écran affiche **Reprise dans** et le temps restant. Appuyez sur **Maintenir la pause** si vous ne voulez pas qu’elle reparte.

## Régler une limite de charge

1. Appuyez sur **Limite de charge**. Sur un ordinateur, elle est déjà à droite.
2. Choisissez **Permanente**, ou **Temporaire** pour une limite qui s’arrête toute seule.
3. Choisissez le courant avec **−** et **+**. Le minimum est de 6 A, le maximum est celui de l’installation.
4. Pour **Temporaire**, choisissez la **Durée**, de 1 minute à 24 heures.
5. Appuyez sur **Appliquer la limite**.

**Annuler la limite temporaire** revient à votre limite permanente. Une limite temporaire demande que la borne connaisse l’heure, qu’elle prend sur Internet.

## Pourquoi la charge est-elle limitée ou en pause ?

La limite la plus basse l’emporte toujours. Le message de l’écran Charge la nomme.

| Message | Signification |
|---|---|
| **Votre réglage fixe le maximum.** | Vous avez choisi cette limite. Relevez-la si vous voulez |
| **Limite de l’installation** | Le maximum réglé par l’installateur |
| **Le câble limite la charge** | Votre câble de recharge ne supporte pas plus |
| **Limite du contrôleur** | Le maximum de la borne elle-même |
| **Limite liée à la communication avec le contrôleur** | Une limite de sécurité quand les deux parties de la borne se perdent de vue |
| Un message sur le **soleil** | Mode **Solaire** : voyez [Charge solaire](solar-charging.md#les-messages-de-lécran-charge) |
| Un message sur la **maison** ou le **compteur** | Le [délestage](load-shedding.md) protège votre disjoncteur général |
| **Défaut de la borne** | La borne s’est arrêtée par sécurité. Voyez [le tableau plus bas](#en-cas-de-problème) |

Une étiquette d’**alerte** en haut de l’écran Charge signale quelque chose à vérifier. Appuyez dessus pour en savoir plus.

## L’énergie

L’écran Charge affiche l’énergie et la durée de charge depuis le branchement. Ces chiffres restent après le débranchement, jusqu’à la voiture suivante.

Le total depuis le début est dans **Réglages** > **État de la borne**, sous **Énergie totale**.

Nova calcule lui-même ces chiffres. Prenez-les comme un repère, pas comme une facture.

## Les réglages

![L’écran Réglages](../images/fr/settings.png)

| Sur l’écran Réglages | Ce qu’on y trouve | Mot de passe |
|---|---|---|
| **État de la borne** | énergie totale, température, réseau, versions, avertissements | non |
| **Préférences** (sur l’écran même) | **Langue** et **Thème** : **Automatique**, **Clair** ou **Sombre** | non |
| **Wi-Fi** | le réseau utilisé ; en changer | pour changer |
| **Installateur** | [les réglages principaux de la borne et les mises à jour](installation.md#la-page-installateur) | oui |
| **MQTT** et **Mesures** | [le compteur de la maison](home-meter.md) | oui |
| **Délestage** | [protéger le disjoncteur général](load-shedding.md) | oui |
| **Solaire** | [charger avec le surplus solaire](solar-charging.md) | oui |

Les pages sous **À venir** ne font rien pour l’instant. **Développeur** n’est pas nécessaire pour utiliser la borne. Le mot de passe demandé est le [mot de passe installateur](installation.md#le-mot-de-passe-installateur).

## Mettre Nova sur votre téléphone

Un favori suffit pour utiliser Nova. Pour en faire une application avec sa propre icône, il faut une adresse sécurisée en `https://` : voyez [Adresse sécurisée et application](https-access.md).

## En cas de problème

| Ce que vous voyez | Cause probable | Que faire |
|---|---|---|
| La page ne s’ouvre pas | Téléphone sur un autre réseau, ou numéro de la borne changé | Connectez-vous à votre Wi-Fi. Cherchez le numéro dans votre box. Vérifiez que la borne est alimentée |
| **Connexion à la borne perdue. Reconnexion…** | Wi-Fi faible ou borne éteinte | Vérifiez la portée du Wi-Fi et l’alimentation |
| **La borne a refusé la connexion en direct.** | Trop de pages ou d’appareils ouverts | Fermez les autres pages |
| **Charge arrêtée** | Le mode est **Arrêt** | Appuyez sur **Repasser en mode Normal** |
| **Mise en pause par le contrôleur.** | Autre chose a arrêté la charge, par exemple une minuterie réglée dans la borne, ou Nova a redémarré | Appuyez sur **Reprendre** |
| **Réglez d’abord l’horloge de la borne.** | La borne ne connaît pas l’heure | Vérifiez que votre Wi-Fi a accès à Internet |
| **Le contrôleur de charge ne répond pas** | Les deux parties de la borne ne communiquent plus | Coupez son disjoncteur au tableau pendant une minute, puis remettez-le. Cela annule une pause. Si cela persiste, appelez votre installateur |
| **Défaut de la borne** | La borne a détecté un problème électrique | Voyez ci-dessous |

**Défaut de la borne.** Notez le code. Coupez le disjoncteur de la borne, puis débranchez la voiture. Ne touchez pas un câble abîmé. Si rien ne semble brûlé, remettez le courant une seule fois. Si le défaut revient, laissez coupé et appelez un électricien.

Pour le reste (autre réseau Wi-Fi, mot de passe perdu, mise à jour), voyez le [guide d’installation](installation.md#en-cas-de-problème).
