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
- **Programmé** : la voiture charge aux heures que vous choisissez. Proposé une fois [la programmation](scheduled-charging.md) activée.
- **Arrêt** : la borne ne charge pas tant que vous ne choisissez pas **Normal**. L’arrêt reste actif même après une coupure de courant.

En **Solaire** et en **Programmé**, **Boost** charge tout de suite, pour une durée ou jusqu’au débranchement : voyez [J’ai besoin de la voiture maintenant](scheduled-charging.md#jai-besoin-de-la-voiture-maintenant).

## Pause et reprise

Appuyez sur **Mettre en pause** pour arrêter un moment, et sur **Reprendre** pour continuer. Un appui court sur le bouton de la borne fait de même dans les modes **Normal**, **Solaire** et **Programmé**.

Une coupure de courant ou un redémarrage annule une pause : la borne peut alors repartir, ou afficher **Mise en pause par le contrôleur.** et attendre **Reprendre**. En mode **Solaire**, la voiture peut aussi repartir au prochain soleil, et en mode **Programmé** à la prochaine plage. Pour qu’elle reste arrêtée, choisissez **Arrêt**.

Après une pause, la borne attend au moins 30 secondes avant de repartir. L’écran affiche **Reprise dans** et le temps restant. Appuyez sur **Maintenir la pause** si vous ne voulez pas qu’elle reparte.

## Régler une limite de charge

1. Appuyez sur **Limite de charge**. Sur un ordinateur, elle est déjà à droite.
2. Choisissez **Permanente**, ou **Temporaire** pour une limite qui s’arrête toute seule.
3. Choisissez le courant avec le curseur ; **−** et **+** le changent de 1 A. Le minimum est de 6 A, le maximum est celui de l’installation.
4. Pour **Temporaire**, choisissez la **Durée** de la même façon, de 5 minutes à 24 heures. **−** et **+** la changent de 5 minutes.
5. Appuyez sur **Appliquer la limite**.

**Enlever la limite**, sous **Temporaire**, revient à votre limite permanente. Une limite temporaire demande que la borne connaisse l’heure, qu’elle prend sur Internet.

## Arrêter cette charge après une durée ou une énergie

Pour cette fois seulement, vous pouvez demander à la borne de s’arrêter après, par exemple, 2 heures ou 10 kWh.

1. Appuyez sur **Limite de charge** (sur un ordinateur, elle est déjà à droite), puis sur **Cette charge**.
2. Choisissez **Durée** ou **Énergie**.
3. Choisissez la valeur avec le curseur : de 5 minutes à 24 heures, ou de 1 à 200 kWh. **−** et **+** la changent de 5 minutes ou de 1 kWh.
4. Appuyez sur **Appliquer la limite**.

Tant qu’une limite est réglée, l’écran Charge montre ce qui est fait, par exemple **4,2 sur 10 kWh**, et ce qui reste. Ces chiffres prennent la place de **Énergie fournie** ou de **Durée de charge** ; **Détails** montre toujours les deux.

**Ce qui compte**

- Seulement le temps de charge, ou l’énergie donnée à la voiture. Les pauses ne comptent pas.
- Le compte commence quand vous appuyez sur **Appliquer la limite**. Sans voiture branchée, il commence au branchement.
- L’énergie est une estimation de Nova. La voiture en affiche un peu moins, car une partie se perd en route.
- La voiture peut s’arrêter d’elle-même avant, par exemple quand sa batterie est pleine.

**Quand la limite est atteinte**, la charge s’arrête et l’écran le dit. Pour charger davantage :

- appuyez sur **Reprendre sans limite**, ou appuyez brièvement sur le bouton de la borne. Dans les 30 secondes qui suivent l’arrêt, ni l’un ni l’autre n’agit encore : patientez un instant ;
- ou réglez une nouvelle limite : la charge repart alors toute seule, sauf si vous l’aviez mise en pause.

**Ce qui met fin à la limite**

- Débrancher la voiture. La voiture suivante commence sans limite.
- **Limite de charge** > **Cette charge** > **Enlever la limite**, à tout moment. Enlever une limite atteinte laisse la charge repartir.
- Une fois atteinte : **Reprendre sans limite**, **Reprendre** (affiché si vous aviez mis en pause, ou si la charge a été arrêtée à la borne), un appui court sur le bouton, ou quitter le mode **Arrêt**.

Une pause, un changement de mode ou un défaut ne met pas fin à une limite pas encore atteinte. Toute personne connectée à votre Wi-Fi peut la régler ou l’enlever. C’est un confort, pas une protection.

**Après une coupure de courant ou un redémarrage**

- La limite est toujours là. Une limite atteinte est enregistrée tout de suite, et la charge reste arrêtée.
- Une limite pas encore atteinte peut recompter jusqu’à 5 minutes de charge : la voiture reçoit alors un peu plus.
- Une limite réglée ou enlevée dans les 30 dernières secondes avant la coupure peut être perdue, ou revenir.
- Si vous avez changé de voiture pendant la coupure, la borne ne peut pas toujours le savoir.

**Quand la voiture suivante ne charge pas.** Normalement, débrancher suffit. Après une coupure de courant ou un redémarrage, la borne peut ne pas avoir vu la voiture partir, par exemple si une minuterie est réglée dans la borne elle-même. Appuyez sur **Reprendre sans limite** ou sur **Reprendre**.

**Avant de revenir à un firmware plus ancien**, dans cet ordre : choisissez le mode **Arrêt**, puis **Enlever la limite**, puis attendez 30 secondes et vérifiez qu’aucune alerte **Réglages non enregistrés** n’est affichée. Choisir **Arrêt** d’abord évite que la charge démarre quand vous enlevez la limite. Si une limite est encore réglée au moment de l’installer, l’ancienne version démarre en mode **Arrêt**, avec une limite de 6 A : choisissez **Normal** pour charger à nouveau, et réglez de nouveau votre limite de charge.

## Pourquoi la charge est-elle limitée ou en pause ?

La limite la plus basse l’emporte toujours. Le message de l’écran Charge la nomme.

| Message | Signification |
|---|---|
| **Arrêtée après …, comme prévu.** | [La limite de cette charge](#arrêter-cette-charge-après-une-durée-ou-une-énergie) est atteinte |
| **Votre réglage fixe le maximum.** | Vous avez choisi cette limite. Relevez-la si vous voulez |
| **Limite de l’installation** | Le maximum réglé par l’installateur |
| **Le câble limite la charge** | Votre câble de recharge ne supporte pas plus |
| **Limite du contrôleur** | Le maximum de la borne elle-même |
| **Limite liée à la communication avec le contrôleur** | Une limite de sécurité quand les deux parties de la borne se perdent de vue |
| Un message sur le **soleil** | Mode **Solaire** : voyez [Charge solaire](solar-charging.md#les-messages-de-lécran-charge) |
| Un message sur la **programmation**, une plage ou un **objectif** | Mode **Programmé** : voyez [Charge programmée](scheduled-charging.md) |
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
| **Programmation** | [charger aux heures que vous choisissez](scheduled-charging.md) | non |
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
