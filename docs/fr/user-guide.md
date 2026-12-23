[English](../en/user-guide.md) · [Tous les guides](README.md)

# Guide d’utilisation

## Avant de commencer

- Nova est au début de son développement et **pas encore validé avec une vraie voiture**. Ne comptez pas sur lui pour vos recharges de tous les jours.
- L’installation électrique doit être faite par un électricien qualifié.
- Le **courant maximal** réglé dans Nova doit correspondre au circuit qui alimente la borne. Une valeur trop haute peut faire chauffer les câbles.
- Toute personne connectée à votre Wi-Fi peut ouvrir Nova et lancer ou arrêter la charge. Les réglages demandent un mot de passe.

## Première configuration

Il vous faut la borne sous tension, un téléphone ou un ordinateur, et le nom et le mot de passe de votre Wi-Fi.

1. Dans la liste des réseaux Wi-Fi de votre téléphone, choisissez le réseau nommé `nova-` suivi de six caractères, par exemple `nova-a1b2c3`. Son mot de passe est `openevse`. C’est le Wi-Fi propre à la borne, appelé **point d’accès**.
2. Une page s’ouvre souvent toute seule. Appuyez sur **Ouvrir dans le navigateur** ou **Continuer ici**. Si rien ne s’ouvre, tapez `http://192.168.4.1` dans votre navigateur.
3. Appuyez sur **Commencer la configuration**.
4. **Créer le mot de passe installateur** : de 6 à 32 caractères, sans accents. Il protège les réglages. Notez-le : [un mot de passe perdu se récupère difficilement](#mot-de-passe-installateur-perdu).
5. **Mot de passe du point d’accès** : remplacez `openevse` par votre propre mot de passe d’au moins 8 caractères, ou appuyez sur **Passer cette étape**.
6. **Maximum installateur** : saisissez le **Courant maximal (A)** que le circuit permet, par exemple `16`. Choisissez **Monophasé** ou **Triphasé** sous **Nombre de phases**. En cas de doute, demandez à votre électricien. Cochez **Je confirme la mise en service.** puis appuyez sur **Enregistrer**.

   Si une voiture est branchée, la charge peut démarrer environ 60 secondes plus tard.

7. **Connecter Nova au Wi-Fi** : appuyez sur **Rechercher des réseaux**, choisissez votre réseau, saisissez son mot de passe et appuyez sur **Connecter**.
8. Notez les deux adresses affichées. Puis appuyez sur **Terminer : couper le réseau d’installation et ouvrir Nova sur mon réseau**.
9. Si la page ne revient pas toute seule, reconnectez votre téléphone à votre Wi-Fi et ouvrez l’une des deux adresses.

![L’étape où l’on saisit le courant maximal et le nombre de phases](../images/fr/setup.png)

## Retrouver la borne

Depuis un téléphone ou un ordinateur connecté à votre Wi-Fi, ouvrez au choix :

- le nom, par exemple `http://nova-a1b2c3.local` ;
- le numéro, par exemple `http://192.168.1.50`. La liste des appareils de votre box l’indique.

Certains appareils ne comprennent pas les noms en `.local` : utilisez alors le numéro. Gardez la page en favori.

La page de Nova est en français ou en anglais, selon la langue de votre téléphone. Vous pouvez la changer dans **Réglages**, sous **Langue**.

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

**Détails** montre toutes les limites et ce qui bloque la charge. Une valeur grisée est ancienne.

### Les modes de charge

- **Normal** : la voiture charge dès qu’elle le peut. C’est le mode habituel.
- **Arrêt** : la borne ne charge pas tant que vous ne choisissez pas **Normal**. Nova s’en souvient, même après une coupure de courant.

### Pause et reprise

Appuyez sur **Mettre en pause** pour arrêter un moment, et sur **Reprendre** pour continuer. Un appui court sur le bouton de la borne fait de même en mode **Normal**.

Une coupure de courant ou un redémarrage annule une pause : la borne peut alors repartir, ou afficher **Mise en pause par le contrôleur.** et attendre **Reprendre**. Pour être sûr qu’elle reste arrêtée, choisissez **Arrêt**.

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
| Un message sur la **maison** ou le **compteur** | Le [délestage](load-shedding.md) protège votre disjoncteur général |
| **Défaut de la borne** | La borne s’est arrêtée par sécurité. Voyez [le tableau plus bas](#en-cas-de-problème) |

Une étiquette d’**alerte** en haut signale quelque chose à vérifier. Appuyez dessus pour en savoir plus.

## L’énergie

L’écran Charge affiche l’énergie et la durée de la session en cours. Ces chiffres restent après le débranchement, jusqu’à la voiture suivante.

Le total depuis le début est dans **Réglages** > **État de la borne**, sous **Énergie totale**.

Nova calcule lui-même ces chiffres. Prenez-les comme un repère, pas comme une facture.

## Les réglages

![L’écran Réglages](../images/fr/settings.png)

| Page | Ce qu’on y trouve | Mot de passe |
|---|---|---|
| **État de la borne** | énergie totale, température, réseau, versions, avertissements | non |
| **Préférences** | **Langue** et **Thème** (clair ou sombre) | non |
| **Wi-Fi** | le réseau utilisé ; en changer | pour changer |
| **Installateur** | courant maximal et les réglages ci-dessous | oui |
| **MQTT** et **Mesures** | [le compteur de la maison](home-meter.md) | oui |
| **Délestage** | [protéger le disjoncteur général](load-shedding.md) | oui |

Les pages sous **À venir** ne font rien pour l’instant. **Développeur** n’est pas nécessaire pour utiliser la borne.

### Le mot de passe installateur

Saisissez-le et appuyez sur **Déverrouiller**. Les pages se reverrouillent après 10 minutes sans usage, et dans tous les cas au bout d’une heure. Appuyez sur **Verrouiller** quand vous avez fini. Après 5 mots de passe faux, il faut attendre, de plus en plus longtemps.

Une fois déverrouillée, la page **Installateur** contient :

- **Maximum installateur** : courant maximal et nombre de phases.
- **Réglages système** : la **Tension par phase** (230 V en Europe, 240 V aux États-Unis), le nom de la borne (**Nom d’hôte**), les **Noms d’hôte supplémentaires** et le **Serveur de temps**. Ils prennent effet après un redémarrage.
- **Compteur d’énergie** : **Importer le total du contrôleur** reprend le total que la borne avait compté avant. **Remettre le compteur à zéro** l’efface pour de bon.
- **Point d’accès et redémarrage** : changer le mot de passe du point d’accès, **Redémarrer Nova** ou **Réinitialiser la borne**.
- **Mise à jour du firmware** et **Modifier le mot de passe**.

## Mettre à jour le firmware

Le firmware, c’est Nova lui-même. Il vous faut le nouveau fichier, terminé par `.bin`, prévu pour votre borne.

1. Si la voiture charge, appuyez sur **Mettre en pause**.
2. Ouvrez **Réglages** > **Installateur**, déverrouillez, puis appuyez sur **Mise à jour du firmware**.
3. Choisissez le fichier sous **Image du firmware**, et saisissez le mot de passe installateur.
4. Appuyez sur **Vérifier l’installation**, puis sur **Installer le firmware**.
5. Attendez que Nova redémarre. Ne coupez pas le courant.

Vos réglages sont conservés. Si la nouvelle version ne démarre pas correctement, la borne revient à la précédente et affiche **Mise à jour échouée. Version précédente en service.**

Si le fichier n’est pas un firmware Nova, Nova vous demande de confirmer. Débranchez d’abord la voiture. Les réglages de Nova sont alors perdus.

## Mettre Nova sur votre téléphone

Un favori suffit pour utiliser Nova. Pour en faire une application avec sa propre icône, il faut une adresse sécurisée en `https://` : voyez [Adresse sécurisée et application](https-access.md).

## En cas de problème

| Ce que vous voyez | Cause probable | Que faire |
|---|---|---|
| La page ne s’ouvre pas | Téléphone sur un autre réseau, ou numéro de la borne changé | Connectez-vous à votre Wi-Fi. Cherchez le numéro dans votre box. Vérifiez que la borne est alimentée |
| Le réseau Wi-Fi `nova-` est revenu | La borne ne joint plus votre Wi-Fi depuis plus d’une minute | Vérifiez votre box. Pour changer de réseau, rejoignez `nova-`, ouvrez `http://192.168.4.1`, puis **Réglages** > **Wi-Fi** |
| Seulement une erreur `origin_rejected` | Vous utilisez un nom que Nova ne connaît pas | Ouvrez Nova avec son numéro, ajoutez le nom dans **Noms d’hôte supplémentaires**, puis redémarrez |
| **Connexion à la borne perdue. Reconnexion…** | Wi-Fi faible ou borne éteinte | Vérifiez la portée du Wi-Fi et l’alimentation |
| **La borne a refusé la connexion en direct.** | Trop de pages ou d’appareils ouverts | Fermez les autres pages |
| **Le contrôleur de charge ne répond pas** | Les deux parties de la borne ne communiquent plus | Coupez le courant de la borne une minute. Si cela persiste, appelez votre installateur |
| **Défaut de la borne** | La borne a détecté un problème électrique | Débranchez la voiture, notez le code défaut, coupez le courant une minute. S’il revient, cessez d’utiliser la borne et appelez un électricien |
| **Charge arrêtée** | Le mode est **Arrêt** | Appuyez sur **Repasser en mode Normal** |
| **Mise en pause par le contrôleur.** | Autre chose a arrêté la charge, par exemple une minuterie réglée dans la borne, ou Nova a redémarré | Appuyez sur **Reprendre** |
| **Réglez d’abord l’horloge de la borne.** | La borne ne connaît pas l’heure | Vérifiez que votre Wi-Fi a accès à Internet |
| **Réglages installateur illisibles** | Les réglages enregistrés sont abîmés | Réglez de nouveau le maximum installateur, ou appelez votre installateur |

### Mot de passe installateur perdu

La page ne permet ni de le relire ni de le réinitialiser. Il faut brancher la partie Wi-Fi de la borne à un ordinateur en USB, l’effacer, puis réinstaller Nova. Tous les réglages sont perdus. Adressez-vous à votre installateur. C’est aussi le cas si Nova indique que les identifiants installateur sont illisibles.

### Repartir de zéro

Si vous connaissez le mot de passe, **Réinitialiser la borne** efface tous les réglages, mots de passe et totaux d’énergie. On vous demande le mot de passe et de saisir `factory-reset`. Refaites ensuite [la première configuration](#première-configuration).
