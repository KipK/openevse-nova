[English](../en/user-guide.md) · [Tous les guides](README.md)

# Recharger ma voiture

## Retrouver la borne

1. Connectez votre téléphone ou votre ordinateur au Wi-Fi de la maison.
2. Dans votre navigateur, ouvrez l’adresse indiquée à la [première configuration](installation.md), par exemple `http://nova-a1b2c3.local`.
3. Ajoutez la page à vos favoris ou [installez Nova sur votre téléphone](https-access.md).

Si le nom en `.local` ne fonctionne pas, cherchez l’adresse IP de la borne dans la liste des appareils de votre box. Ouvrez cette adresse, par exemple `http://192.168.1.50`.

## Recharger la voiture

Branchez la voiture et choisissez **Normal** sur l’écran **Charge**. La charge démarre automatiquement si les conditions le permettent. Si vous aviez mis la charge en pause, appuyez sur **Reprendre**.

**Charge en cours** confirme le démarrage. Pour savoir pourquoi la voiture attend ou charge moins vite, ouvrez **Détails** ou consultez le [dépannage](troubleshooting.md).

## Les modes de charge

| Je veux… | Mode |
|---|---|
| Charger dès que possible | **Normal** |
| Profiter du surplus de mes panneaux | [**Solaire**](solar-charging.md) |
| Charger à certaines heures | [**Programmé**](scheduled-charging.md) |
| Empêcher la reprise, même après une coupure | **Arrêt** |

Les modes **Solaire** et **Programmé** apparaissent après leur activation. Pour partir plus tôt que prévu, utilisez [**Boost**](scheduled-charging.md#jai-besoin-de-la-voiture-maintenant) dans l’un de ces modes. Pour quitter **Arrêt**, choisissez **Normal**.

## Pause et reprise

Appuyez sur **Mettre en pause**, puis sur **Reprendre** quand vous êtes prêt. Un appui court sur le bouton de la borne fait de même, sauf en mode **Arrêt**.

La borne attend au moins 30 secondes après une pause. Pendant le compte à rebours **Reprise dans**, vous pouvez choisir **Maintenir la pause**.

**Un redémarrage ou une coupure annule la pause.** La voiture peut repartir automatiquement ou attendre **Reprendre**. Pour un arrêt durable, choisissez **Arrêt**.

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

Toute personne sur votre Wi-Fi peut démarrer ou arrêter la charge et modifier cette limite. Elle ne sert pas de protection électrique.

## L’écran Charge

![L’écran Charge : puissance sur un bloc vert rempli selon la batterie de la voiture, maximum autorisé, batterie, énergie, durée, mode et bouton Mettre en pause](../images/fr/charging.png)

Le haut de l’écran indique si la voiture est branchée, en charge ou en pause.

Pendant la charge, ce bloc se remplit comme une jauge : selon la batterie de votre voiture, ou sinon selon ce qu’une limite de charge a déjà utilisé. Le trait en pointillés marque le niveau de batterie où la charge s’arrête. Sans l’un ni l’autre, le bloc garde une couleur unie.

| À l’écran | Signification |
|---|---|
| **Puissance** | la vitesse de la charge, en kW |
| **Maximum autorisé** | le courant le plus fort que la voiture peut prendre en ce moment |
| **Limite choisie** | le courant maximal que vous avez réglé |
| **Courant mesuré** | ce que la voiture prend maintenant |
| **Batterie** ou **Autonomie** | la valeur de votre voiture, à la place du courant mesuré, si [Nova la reçoit](vehicle.md) |
| **Énergie fournie** | l’énergie donnée depuis le branchement |
| **Durée de charge** | le temps passé à charger depuis le branchement |

**Détails** montre toutes les limites et ce qui bloque la charge. Une valeur grisée est ancienne.

## L’énergie

L’écran Charge affiche l’énergie et la durée de charge depuis le branchement. Ces chiffres restent après le débranchement, jusqu’à la voiture suivante.

Le total depuis le début est dans **Réglages** > **État de la borne**, sous **Énergie totale**.

L’énergie affichée est une estimation. La voiture peut indiquer un peu moins à cause des pertes pendant la recharge.

Pour changer la langue ou le thème, ouvrez [Réglages](installation.md#les-réglages).

## En cas de problème

[Retrouvez le message affiché et la marche à suivre](troubleshooting.md).
