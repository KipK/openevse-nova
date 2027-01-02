[English](../en/user-guide.md) · [Tous les guides](README.md)

# Recharger ma voiture

## Retrouver la borne

1. Connectez votre téléphone ou votre ordinateur au Wi-Fi de la maison.
2. Dans votre navigateur, ouvrez l’adresse indiquée à la [première configuration](installation.md), par exemple `http://nova-a1b2c3.local`.
3. Ajoutez la page à vos favoris ou [installez Nova sur votre téléphone](https-access.md).

Si le nom en `.local` ne fonctionne pas, cherchez l’adresse IP de la borne dans la liste des appareils de votre box. Ouvrez cette adresse, par exemple `http://192.168.1.50`.

## Recharger la voiture

Branchez la voiture et choisissez **Normal** sur l’écran **Charge**. La charge démarre automatiquement si les conditions le permettent, sauf si vous avez choisi de [démarrer chaque charge vous-même](#démarrer-chaque-charge-vous-même). Si vous aviez mis la charge en pause, appuyez sur **Reprendre**.

**Charge en cours** confirme le démarrage. Si l’écran demande un badge, voyez [Charger avec un badge](badges.md). Pour savoir pourquoi la voiture attend ou charge moins vite, ouvrez **Détails** ou consultez le [dépannage](troubleshooting.md).

## Les modes de charge

| Je veux… | Mode |
|---|---|
| Charger dès que possible | **Normal** |
| Profiter du surplus de mes panneaux | [**Solaire**](solar-charging.md) |
| Charger à certaines heures | [**Programmé**](scheduled-charging.md) |
| Empêcher la reprise, même après une coupure | **Arrêt** |

Les modes **Solaire** et **Programmé** apparaissent après leur activation. Pour partir plus tôt que prévu, utilisez [**Boost**](scheduled-charging.md#jai-besoin-de-la-voiture-maintenant) dans l’un de ces modes. Pour quitter **Arrêt**, choisissez **Normal**.

## Pause et reprise

Appuyez sur **Mettre en pause**, puis sur **Reprendre** quand vous êtes prêt. Un appui court sur le bouton de la borne fait de même, sauf en mode **Arrêt**. Passer en mode **Solaire** ou **Programmé** lève aussi la pause.

La borne attend au moins 30 secondes après une pause. Pendant le compte à rebours **Reprise dans**, vous pouvez choisir **Maintenir la pause**.

**Un redémarrage ou une coupure annule la pause.** La voiture peut repartir automatiquement ou attendre **Reprendre**. Pour un arrêt durable, choisissez **Arrêt**.

## Démarrer chaque charge vous-même

Vous préférez que la voiture attende votre accord ? Ouvrez **Réglages** > **Véhicule** (mot de passe installateur), cochez **Démarrage manuel**, puis **Enregistrer** juste en dessous. L’option est désactivée au départ.

Exemple : vous branchez à 18 h. L’écran dit **Appuyez sur Démarrer pour charger.** Vous appuyez sur **Démarrer** et la voiture charge jusqu’au débranchement. La fois suivante, elle attend de nouveau.

- Vous pouvez aussi activer **Charge enabled** dans [Home Assistant](home-assistant.md#accepter-les-commandes), ou appuyer brièvement sur le bouton de la borne, sur les bornes où il met la charge en pause. Si la charge s’arrête aussitôt, utilisez la page.
- L’option agit en mode **Normal** seulement. Les modes **Solaire**, **Programmé** et **Boost** n’attendent pas **Démarrer**. Une voiture qui attendait seulement le soleil ou un créneau attend **Démarrer** si vous choisissez ensuite **Normal**.
- Un seul **Démarrer** suffit jusqu’au débranchement. **Après une coupure de courant, une charge déjà démarrée reprend toute seule.** Une voiture pas encore démarrée attend toujours.
- Si le [délestage](load-shedding.md) retient la charge, vous pouvez quand même appuyer sur **Démarrer** : la charge commencera quand il y aura de la marge.
- Si la borne ne voit pas la voiture, par exemple juste après une coupure, **Démarrer** reste valable une minute. Si l’écran le redemande, appuyez de nouveau.
- Activer l’option n’arrête pas une charge en cours.
- Quand [un badge est exigé](badges.md), le badge fait office de démarrage.
- **Cela n’empêche personne d’autre de charger** : toute personne sur votre Wi-Fi peut appuyer sur **Démarrer**.

## Régler une limite de charge

Pour ralentir la charge, ouvrez **Limite de charge** (à droite sur ordinateur).

1. Choisissez **Permanente** ou **Temporaire**.
2. Réglez le courant entre 6 A et le maximum de l’installation.
3. Pour une limite temporaire, choisissez une durée de 5 minutes à 24 heures.
4. Appuyez sur **Appliquer la limite**.

Pour utiliser une limite temporaire, il faut que [l’horloge de la borne soit réglée](scheduled-charging.md#lheure-et-le-fuseau-horaire). À la fin du délai ou si vous appuyez sur **Enlever la limite**, la limite permanente s’applique à nouveau.

## Arrêter cette charge après une durée ou une énergie

Voici comment ajouter 10 kWh ou charger pendant deux heures pour cette fois seulement.

1. Ouvrez **Limite de charge** > **Cette charge**.
2. Choisissez **Énergie** (1 à 200 kWh) ou **Durée** (5 minutes à 24 heures).
3. Réglez la valeur et appuyez sur **Appliquer la limite**.

Le décompte commence à cet instant ou au prochain branchement si la voiture est débranchée. Les pauses ne comptent pas. La voiture peut s’arrêter plus tôt.

Une fois la limite atteinte, attendez 30 secondes avant de choisir **Reprendre sans limite**. Débrancher la voiture efface normalement cette limite. [Que se passe-t-il après une coupure ?](troubleshooting.md#limite-atteinte-ou-coupure-de-courant)

Si Nova reçoit les valeurs de votre voiture, vous pouvez aussi choisir **Batterie** ou **Autonomie**, par exemple pour arrêter à 80 % : voyez [La batterie de ma voiture](vehicle.md).

Toute personne sur votre Wi-Fi peut démarrer ou arrêter la charge, sauf si [un badge est exigé](badges.md) pour démarrer, et modifier cette limite. Elle ne sert pas de protection électrique.

## L’écran Charge

![L’écran Charge : puissance sur un bloc vert rempli selon la batterie de la voiture, maximum autorisé, batterie, énergie, durée, mode et bouton Mettre en pause](../images/fr/charging.png)

Le haut de l’écran indique si la voiture est branchée, en charge ou en pause. Pendant une charge, une pause ou un arrêt, une étiquette **Branché** ou **Débranché** indique où en est la voiture.

Pendant la charge, ce bloc se remplit comme une jauge : selon la batterie de votre voiture, ou sinon selon ce qu’une limite de charge a déjà utilisé. Le trait en pointillés marque le niveau de batterie où la charge s’arrête. Sans l’un ni l’autre, le bloc garde une couleur unie.

| À l’écran | Signification |
|---|---|
| **kW** et **A** | la puissance de la charge, et le courant que la voiture prend |
| **Maximum autorisé** | le courant le plus fort que la voiture peut prendre en ce moment |
| **Limite choisie** | le courant maximal que vous avez réglé |
| **Batterie** ou **Autonomie** | la valeur de votre voiture, si [Nova la reçoit](vehicle.md) |
| **Énergie fournie** | l’énergie donnée depuis le branchement |
| **Durée de charge** | le temps passé à charger depuis le branchement |

**Détails** montre toutes les limites et ce qui bloque la charge. Une valeur grisée est ancienne. Le contrôleur ne donne le calibre d’un câble amovible que s’il est plus faible que son propre maximum ; sinon Nova affiche par exemple **32 A ou plus**.

## Le voyant de la borne

Certaines bornes ont un voyant couleur sur leur carte Wi-Fi ; d’autres n’en ont pas. La couleur montre ce que fait la borne.

| Couleur | Signification |
|---|---|
| **Vert** | aucune voiture branchée |
| **Jaune** | voiture branchée, pas en charge |
| **Bleu-vert** | en charge |
| **Violet** | en pause, sur **Arrêt**, ou en attente de votre accord : badge, **Démarrer**, horaire. Voiture branchée ou non |
| **Rouge** | défaut : voyez le [dépannage](troubleshooting.md#en-cas-de-problème) |
| **Blanc** | état pas encore connu, par exemple juste après le démarrage, ou contact perdu à l’intérieur de la borne |

- **Fixe** : la borne est sur le Wi-Fi de la maison.
- **Clignotement lent** : le Wi-Fi propre à la borne est allumé, par exemple pendant la configuration.
- **Clignotement rapide** : la borne se connecte au Wi-Fi de la maison.
- **Un, deux ou trois éclats** toutes les 2 secondes : quelqu’un utilise [le bouton de la carte Wi-Fi](installation.md#le-bouton-de-la-carte-wi-fi).
- Un défaut est toujours rouge fixe.

À la mise sous tension, le voyant s’allume en rouge, vert puis bleu : c’est un test.

Quand rien ne change, le voyant se repose : au bout d’une minute il baisse, sauf si vous avez choisi autrement. Un changement, un avertissement, un défaut, ou une voiture branchée ou débranchée le rallume ; il reste rouge pendant tout un défaut. Un appui court sur le bouton de la borne peut aussi le réveiller, mais **il met aussi la charge en pause ou la reprend** (sauf en **Arrêt**).

Pour changer la luminosité et le délai avant le repos, ouvrez **Réglages** > **Voyant et écran**. La page demande le [mot de passe installateur](installation.md#le-mot-de-passe-installateur), sauf si elle a été ouverte.

**Le voyant n’est pas un signal de sécurité.** Sa couleur ne dit jamais qu’un câble ou une prise peut être touché sans danger.

## L’écran de la borne

Si votre borne a un écran à deux lignes, Nova peut y écrire en anglais, français, espagnol, allemand, tchèque, néerlandais, italien, portugais ou hongrois, sans accents. Rien n’est à télécharger. L’écran ne peut pas afficher le chinois, le japonais ni le coréen. Il faut un contrôleur en version 8.2.3 ou plus récente : voyez **Version du contrôleur** dans **Réglages** > **État de la borne**.

Ouvrez **Réglages** > **Voyant et écran**, choisissez une langue sous **Texte de l’écran**, par exemple **Français**, puis **Enregistrer** juste en dessous. La langue de votre page est proposée en premier, quand l’écran peut l’afficher. Ce choix ne concerne que l’écran. **La borne elle-même** lui rend l’écran.

La première ligne dit ce que fait la borne, avec le courant. La seconde montre à tour de rôle l’énergie de cette charge, le prochain début ou la prochaine fin programmés, et l’adresse de la page Nova. Par exemple, pendant une charge (l’écran n’a pas d’accents) :

    En charge 15,8 A
    Charge 12,4 kWh

- L’écran prend la couleur du voyant, sans clignoter. Il s’éteint après le délai avant le repos, mais reste allumé pendant une charge. Pour qu’il reste toujours allumé, décochez **Éteindre l’écran au repos**.
- **Un défaut est toujours affiché par la borne elle-même**, quel que soit votre choix.
- Si Nova s’arrête ou perd le contact avec la borne, le dernier texte et la couleur peuvent rester à l’écran. Ne vous y fiez plus ; couper puis remettre la borne au disjoncteur les efface.

Avec le texte de la borne elle-même, une pause avec une voiture branchée s’affiche en blanc à l’écran, alors que le voyant est violet.

## L’énergie

L’écran Charge affiche l’énergie et la durée de charge depuis le branchement. Ces chiffres restent après le débranchement, jusqu’à la voiture suivante.

Le total depuis le début est dans **Réglages** > **État de la borne**, sous **Énergie totale**.

L’énergie affichée est une estimation. La voiture peut indiquer un peu moins à cause des pertes pendant la recharge.

Pour changer le thème, ouvrez [Réglages](installation.md#les-réglages).

## Historique

L’onglet **Historique** liste vos 50 dernières charges, la plus récente en premier : quand vous avez branché la voiture, l’énergie fournie et la durée de charge, sans les pauses. Une charge apparaît quand vous débranchez. Par exemple :

    04/05/2027 01:30    12,4 kWh    2:05:10

Le 4 mai 2027 à 1 h 30 du matin, vous avez branché ; la voiture a pris 12,4 kWh en 2 heures et 5 minutes de charge.

![L’onglet Historique : une ligne par charge, avec la date, l’énergie et la durée](../images/fr/history.png)

- **Les charges de moins de 0,1 kWh ne sont pas gardées**, pour qu’une prise défaillante qui se connecte et se déconnecte ne remplisse pas la liste.
- **Date inconnue** : Nova n’a pas connu l’heure avant la fin de la charge, par exemple parce que votre box est restée éteinte après une coupure de courant. La charge en cours pendant la mise à jour qui a apporté l’historique n’a pas de date non plus.
- **Après une coupure de courant**, au plus les 5 dernières minutes de comptage sont perdues. Une charge terminée juste avant la coupure peut manquer dans la liste, ou afficher un peu moins d’énergie.
- **Toute personne sur votre réseau domestique peut lire la liste**, sans mot de passe.
- **Seule la réinitialisation de la borne l’efface**. La remise à zéro du compteur d’énergie ne l’efface pas.

## Choisir sa langue

La page parle anglais. Vous pouvez ajouter le français, l’espagnol, l’allemand, le tchèque, le néerlandais, l’italien, le portugais, le hongrois, le chinois (simplifié), le japonais ou le coréen.

**En haut de la page.** Si votre téléphone est dans une de ces langues et que la borne ne l’a pas encore, deux boutons apparaissent en haut, par exemple **Français** et **English**. Appuyez sur **Français** : la borne télécharge le français, puis la page change. Appuyez sur **English** pour rester en anglais : les boutons ne reviennent plus sur ce navigateur.

**Dans les réglages.** Ouvrez **Réglages** et choisissez sous **Langue**. Pour enlever une langue, appuyez sur **Retirer** suivi de son nom, juste en dessous, par exemple **Retirer Deutsch**.

- Un seul téléchargement suffit pour toute la maison. Chaque téléphone ou ordinateur garde son choix.
- Si la carte Wi-Fi a 4 Mo de mémoire, la borne garde **trois** langues ajoutées. Pour une quatrième, retirez-en une d’abord. Avec 16 Mo, elle les garde **toutes**.
- Aucun mot de passe n’est demandé : toute personne sur votre Wi-Fi peut ajouter ou retirer une langue.
- La borne a besoin d’Internet, et de l’heure, qu’elle obtient par Internet. Sans Internet, elle reste en anglais pour le moment.
- **Avec MQTT activé**, ajoutez une langue entre deux charges, pas pendant. MQTT s’interrompt 30 secondes au plus et revient tout seul.
- Vos langues sont gardées après une mise à jour. La première page ouverte dans une langue la met à jour, quand aucune charge n’est en cours. D’ici là, les nouveaux textes sont en anglais.

**Votre page était en français et elle est maintenant en anglais ?** Une version de développement plus ancienne avait le français intégré. Appuyez une fois sur **Français**, en haut.

Les aides « ? » et ces guides existent dans toutes ces langues. Un problème ? Voyez [Une langue n’arrive pas](troubleshooting.md#une-langue-narrive-pas).

## Mettre Nova à jour

Votre borne peut aller chercher elle-même une version publiée de Nova : c’est la **Mise à jour en ligne**. La borne et votre téléphone ou ordinateur doivent tous deux avoir Internet. (La **Mise à jour manuelle**, juste en dessous sur la page, sert à [envoyer un fichier vous-même](installation.md#mettre-à-jour-le-firmware).)

1. Ouvrez **Réglages** > **Firmware** et déverrouillez la page si elle le demande.
2. Sous **Mise à jour en ligne**, dans **Versions**, gardez le canal affiché, ou [choisissez-en un autre](#quel-canal-).
3. Appuyez sur **Chercher une mise à jour**. La page affiche **Version** avec un lien **Nouveautés**, ou répond **Pas d’autre version dans ce canal.**
4. Appuyez sur **Installer** (le bouton indique la version). Une fenêtre vous demande de confirmer, avec à nouveau le mot de passe installateur sauf si la page est ouverte.

Le téléchargement prend quelques minutes. **La charge attend pendant la mise à jour** : faites-la quand la voiture peut patienter. Si la voiture charge, appuyez d’abord sur **Pause**.

Vous pouvez fermer la page : la borne continue toute seule. Rouvrez-la pour voir l’avancement. À la fin, la borne redémarre et indique la nouvelle version sous **Version en cours**. Vos réglages sont conservés, et si la nouvelle version ne démarre pas correctement, la précédente revient.

### Quel canal ?

| Canal | Ce que vous obtenez | Pour qui |
|---|---|---|
| **Stable** | Les versions finies, par exemple `v1.2.0` | Tout le monde. **Dans le doute, choisissez celui-ci** |
| **Bêta** | La prochaine version avant qu’elle soit finie, par exemple `v1.3.0-beta.2` | Vous voulez l’essayer en avance et signaler les problèmes |
| **Développement** | Les derniers changements, désignés par 7 caractères, par exemple `1a2b3c4`. Il peut changer chaque jour | Vous aidez à essayer une correction, par exemple |

Bêta et Développement sont des **versions d’essai**, peu ou jamais essayées sur une vraie borne : la page le dit. Une version de développement n’a pas forcément passé tous les tests automatiques. Un canal peut ne rien contenir encore : la page répond alors **Pas d’autre version dans ce canal.**

La page ne retient pas votre choix : elle s’ouvre sur le canal de la version en cours. Après l’installation d’une version stable, elle est de nouveau sur **Stable** : choisissez à nouveau **Bêta** pour la bêta suivante.

### Avant d’installer une version plus ancienne

La page dit **Cette version peut être plus ancienne** quand elle ne peut pas savoir que la version est plus récente. C’est toujours le cas avec une version de développement.

1. **Téléchargez d’abord les réglages** : **Réglages** > **Firmware**, **Fichier des réglages**, [Télécharger les réglages](installation.md#enregistrer-et-restaurer-les-réglages). Une version plus ancienne peut refuser ce fichier : il ne resservira à coup sûr qu’une fois revenu sur la version plus récente.
2. Après l’installation, **vérifiez vos limites et vos protections**. Une version plus ancienne ignore, sans le dire, les réglages qu’elle ne connaît pas.
3. **Si Nova reste sur Arrêt ou refuse votre mot de passe**, coupez puis remettez le courant de la borne à son disjoncteur : la version plus récente revient. Elle revient avec son propre mode, par exemple **Normal**, et peut lancer une charge. Pour rester à l’arrêt, appuyez encore sur **Arrêt** avant de couper le courant, ou débranchez la voiture. Si la version plus récente ne revient pas, installez-la à nouveau depuis cette page. N’utilisez jamais pour cela le [bouton de réinitialisation de la carte Wi-Fi](installation.md#le-bouton-de-la-carte-wi-fi) : il efface vos réglages.

**Pas d’Internet, ou une connexion lente ?** Utilisez la **Mise à jour manuelle** : vous pouvez toujours [envoyer le fichier de mise à jour](installation.md#mettre-à-jour-le-firmware) depuis votre téléphone ou votre ordinateur. Les versions publiées sont sur la [page Releases](https://github.com/KipK/openevse-nova/releases) du projet. Par exemple, téléchargez le fichier chez vous, puis envoyez-le par le Wi-Fi propre à la borne.

## En cas de problème

[Retrouvez le message affiché et la marche à suivre](troubleshooting.md).
