[English](../en/solar-charging.md) · [Tous les guides](README.md)

# Charge solaire

La charge solaire donne à votre voiture l’électricité solaire que la maison n’utilise pas : le surplus. Elle concerne les maisons équipées de panneaux solaires. Elle est désactivée tant que vous ne l’activez pas.

Une fois activée, vous avez un troisième mode de charge, **Solaire**. La voiture charge alors entre 6 A et votre limite de charge, avec le surplus seulement. 6 A, c’est le minimum qu’une voiture peut prendre : environ 1 400 W en monophasé, 4 100 W en triphasé.

> La charge solaire est nouvelle. Elle n’a été essayée qu’en simulation, **pas encore avec de vrais panneaux solaires**. Surveillez ce qu’elle fait lors des premiers jours de soleil.

## Réglage rapide

Les pages de réglages demandent le mot de passe installateur.

1. **Envoyez les mesures du compteur à Nova.** Suivez [Envoyer les mesures du compteur à Nova](home-meter.md). Cela passe par **MQTT**, un moyen pour les appareils de la maison de s’envoyer des valeurs par le réseau ; un **topic** est le nom sous lequel une valeur est envoyée. La personne qui s’occupe de votre domotique (Home Assistant, par exemple) peut vous aider. Avec des panneaux solaires, la valeur doit montrer les deux sens : ce qui est pris au réseau et ce qui lui est envoyé.
2. **Vérifiez les limites de la borne.** Dans **Réglages** > **Installateur** > **Maximum installateur**, vérifiez **Courant maximal (A)** et **Nombre de phases**, puis **Enregistrer**.
3. Ouvrez **Réglages** > **Solaire** et cochez **Activer la charge solaire**.
4. Choisissez **Ce que Nova suit** : voyez [Quel choix pour votre maison](#quel-choix-pour-votre-maison).
5. Avec une batterie, réglez **Batterie de la maison** : voyez [Batterie de la maison](#batterie-de-la-maison). Laissez les autres réglages tels quels et appuyez sur **Enregistrer**.
6. **Vérifiez le sens.** La page affiche une ligne comme `En ce moment : 1 200 W partent vers le réseau.` Comparez avec votre compteur.
7. **Vérifiez que le compteur voit la voiture.** Branchez la voiture et chargez en mode **Normal**. Par soleil régulier, attendez une nouvelle valeur sur la page **Solaire** : il doit partir moins vers le réseau, ou en venir plus.
   - Il va dans l’autre sens : le signe est faux. Changez-le là où la valeur est envoyée. Avec l’[automatisation Linky solaire](home-meter.md#linky-avec-panneaux-solaires), échangez `apparent_power` et `injected_v_a` dans le `payload`.
   - Il ne bouge pas : le compteur ne voit pas la voiture. N’utilisez pas le mode **Solaire** tant que ce n’est pas réglé.
   - Avec une batterie, c’est elle qui peut alimenter la voiture : le chiffre du réseau bouge alors à peine. Regardez aussi la ligne de la batterie.
8. Sur l’écran **Charge**, choisissez le mode **Solaire**.

Avec **Puissance solaire pour la voiture**, il n’y a pas de chiffre du réseau. Vérifiez plutôt que la valeur de la page **Solaire** correspond à sa source. Si votre domotique la calcule, elle ne doit pas baisser simplement parce que la voiture charge.

## Quel choix pour votre maison

Certaines maisons n’ont le droit d’envoyer que peu ou rien au réseau : l’installation solaire bride alors les panneaux. Demandez à votre installateur solaire si vous ne savez pas.

| Votre maison | **Ce que Nova suit** |
|---|---|
| Votre compteur montre le surplus qui part vers le réseau | **Puissance envoyée au réseau** (le choix habituel) |
| Vous envoyez du courant au réseau, mais le compteur que vous transmettez à Nova ne le montre pas | **Puissance solaire pour la voiture**, avec la production de vos panneaux. Nova ne retire pas ce que la maison consomme |
| Votre envoi au réseau est limité à moins de 1 380 W (4 140 W en triphasé) | **Puissance envoyée au réseau**, avec assez de [puissance réseau acceptée](#puissance-réseau-acceptée) pour combler l’écart. Exemple en monophasé : envoi limité à 1 000 W, acceptez 400 W. Pas avec **La batterie d’abord** |
| Rien ne part jamais vers le réseau (zéro injection), sans batterie | **Puissance solaire pour la voiture**, [calculée par votre domotique](home-meter.md#zéro-injection) |
| Zéro injection avec une batterie | Pareil. Retirez ce que la batterie doit recevoir d’abord |

Avec **La batterie d’abord**, la limite d’envoi trop basse est de 1 580 W (4 340 W en triphasé).

Si l’envoi est limité ou nul, n’envoyez pas à Nova la production de vos panneaux : ils sont bridés, ce chiffre ne montre donc pas ce qu’ils pourraient donner.

## Batterie de la maison

Ce réglage n’existe qu’avec **Puissance envoyée au réseau**.

- **Aucune** : vous n’avez pas de batterie.
- **La batterie d’abord** : la batterie se charge avant la voiture. Nova laisse pour cela environ 200 W partir au réseau. La voiture démarre quand environ 1 580 W partent vers le réseau (4 340 W en triphasé). La valeur **Puissance de la batterie** est facultative ; avec elle, Nova réagit plus vite quand la batterie alimente la maison.
- **La voiture d’abord** : la puissance qui charge la batterie compte pour la voiture. Nova a besoin de la valeur **Puissance de la batterie**. La batterie peut aussi fournir la [puissance réseau acceptée](#puissance-réseau-acceptée).

Pour envoyer la valeur de la batterie, voyez [Puissance de la batterie](home-meter.md#puissance-de-la-batterie).

**Un chauffe-eau qui utilise votre surplus** (un routeur solaire) : avec **La batterie d’abord**, il reste prioritaire sur la voiture tant que l’eau n’est pas chaude.

**La batterie reste basse les jours de soleil ?** La voiture lui prend sa charge. Choisissez **Normal** ou **Arrêt** jusqu’à ce qu’elle soit pleine.

**Compteur en VA**, comme le Linky : avec **La batterie d’abord**, Nova a besoin d’une valeur du réseau en W, sinon la voiture peut prendre la charge de la batterie. Comme **Puissance réseau**, envoyez la mesure du réseau faite par le système de batterie, s’il en a une (en W). Sinon, voyez [la correction pour un Linky](home-meter.md#linky-avec-panneaux-solaires). Sans batterie, ou avec **La voiture d’abord**, les VA conviennent tels quels.

## Puissance réseau acceptée

La **Puissance réseau acceptée (W ou VA)**, c’est ce que vous acceptez d’acheter pour que la voiture atteigne 6 A. Elle vaut 0 tant que vous ne la changez pas.

Elle ne sert à rien d’autre : au-dessus de 6 A, la voiture prend le soleil seul. Exemple avec 700 W acceptés, en monophasé :

| Surplus | La voiture reçoit |
|---|---|
| 500 W | rien : 500 + 700 W ne suffisent pas pour 6 A |
| 900 W | 6 A, le reste acheté |
| 2 300 W | 10 A, du soleil seulement |

**À partir de 1 380 W acceptés** (4 140 W en triphasé), la voiture charge à 6 A sans aucun soleil, **la nuit aussi**.

Pour charger à 16 A avec le soleil et le réseau ensemble, utilisez le mode **Normal** avec une [limite de charge](user-guide.md#régler-une-limite-de-charge) de 16 A. Le solaire disponible est toujours utilisé, et le reste est acheté. Une batterie peut aussi alimenter la voiture et se vider.

Ce réglage ne sert pas avec **La batterie d’abord**.

## Nuages, arrêts et jours sans soleil

- **Démarrage** : après environ 1 minute de soleil régulier. Cela peut prendre environ 2 minutes quand le compteur ou la batterie n’envoie que toutes les 60 secondes.
- **Un nuage** : quand il reste moins de 6 A de surplus, la charge continue à 6 A, en partie sur le réseau. Puis elle se met en pause. Elle repart toute seule quand le soleil revient.
- **Les valeurs du compteur s’arrêtent** : même chose, 6 A puis une pause. L’écran dit pourquoi. Avec le délestage activé, la pause peut être immédiate.
- **Une semaine sans soleil** : la voiture n’est pas chargée. Choisissez **Normal** pour charger tout de suite.

**Continuer quand le soleil baisse (secondes)** règle la durée de la charge à 6 A : 300 (5 minutes) par défaut, 0 pour aucune. Avec 300, la borne s’enclenche au plus 10 fois par heure. **Avec 0, elle peut s’enclencher et se couper jusqu’à 40 fois par heure.** Avec **La voiture d’abord**, gardez 300 : sous 240, un petit surplus peut arrêter et relancer la charge sans cesse. Certaines voitures abandonnent la charge après plusieurs pauses : augmentez la valeur.

## Pause, reprise et arrêt

- **Reprendre** sans soleil, le soir par exemple, est accepté : la voiture démarre quand il y a assez de soleil, peut-être le lendemain.
- **Besoin de la voiture demain matin ?** Le soir, choisissez **Normal** sur l’écran de charge, et revenez à **Solaire** le lendemain.
- Reprise par erreur ? Appuyez sur **Maintenir la pause**. Si vous aviez utilisé le bouton de la borne, vous pouvez aussi appuyer à nouveau dessus.
- **Pour un arrêt qui doit durer, choisissez Arrêt.** Une pause est perdue après une coupure de courant : la voiture charge alors au prochain soleil. Un arrêt réglé sur la borne elle-même, comme sa propre minuterie, peut ne pas être vu par Nova.
- Si vous choisissez **Solaire** pendant une charge, elle suit le soleil dès cet instant : le courant peut baisser, puis la charge se mettre en pause.

Après avoir désactivé la charge solaire, vérifiez sur l’écran **Charge** que la voiture charge toujours, ou appuyez sur **Reprendre** : une charge qui démarrait tout juste peut rester en pause.

## Bon à savoir

- **En triphasé** : il faut environ 4 100 W de surplus pour démarrer, même pour une voiture qui charge sur une seule phase.
- **Voitures qui chargent mal à 6 A**, comme la Renault Zoe, qui demande 8 à 10 A : c’est une limite connue, pas encore résolue.
- **Le délestage** peut être activé en même temps : la plus basse des deux limites s’applique.
- **Deux bornes sur un même compteur** : utilisez le mode **Solaire** sur une seule à la fois, ou laissez votre domotique partager le surplus, avec **Puissance solaire pour la voiture**.
- **Valeur du compteur trop ancienne après (secondes)** est partagé avec le délestage. Plus la durée est longue, plus le délestage réagit tard quand le compteur s’arrête.
- **Votre compteur** doit envoyer ses valeurs actuelles à intervalle fixe. Une moyenne sur une minute convient. Une moyenne sur deux minutes ou plus ne convient pas.
- **W ou VA** : Nova compte 1 VA pour 1 W. Si vous avez un compteur en W, préférez-le.

## Les messages de l’écran Charge

| Ce que vous voyez | Signification |
|---|---|
| `Suit le soleil : jusqu’à …` | La voiture charge avec le surplus |
| `Pas assez de soleil : 6 A pendant encore …, puis pause.` | Un nuage |
| `Pas de charge. Démarre seul avec assez de soleil. Boost charge tout de suite.` | En attente. Pour charger maintenant, appuyez sur **Boost**, ou choisissez **Normal** |
| `À 6 A, pause dans …` ou `Charge en pause :`, suivi d’une raison | Aucune valeur utilisable n’arrive. Vérifiez le compteur ou la domotique, et **Réglages** > **Mesures** |
| `La charge solaire est désactivée : choisissez Normal ou Arrêt.` | Le réglage **Solaire** est désactivé |

**Revenir à un firmware plus ancien ?** La charge solaire demande d’abord quelques étapes : voyez [Revenir à un firmware plus ancien](installation.md#revenir-à-un-firmware-plus-ancien).

Pour charger aussi la nuit à des heures choisies, voyez [Charge programmée](scheduled-charging.md#le-soleil-le-jour-un-complément-la-nuit).
