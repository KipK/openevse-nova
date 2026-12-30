[English](../en/solar-charging.md) · [Tous les guides](README.md)

# Charger avec le soleil

Branchez la voiture et choisissez **Solaire** sur l’écran **Charge**. Nova adapte la charge au surplus de vos panneaux, une fois les besoins de la maison couverts. Si le mode manque, consultez le [réglage initial](#réglage-rapide).

## Pourquoi la voiture attend-elle ?

La charge démarre après une à deux minutes de surplus stable. Avec les réglages habituels, il faut environ **1 400 W en monophasé** ou **4 100 W en triphasé** pour atteindre le minimum de 6 A. Donner la priorité à la batterie de la maison augmente ce seuil.

Même si vous appuyez sur **Reprendre**, la voiture attendra suffisamment de soleil.

## Vais-je utiliser de l’électricité du réseau ?

Oui, c’est possible. Quand un nuage passe, Nova maintient la charge à 6 A pendant cinq minutes par défaut. Le réseau peut fournir le complément. Si le soleil ne revient pas, la charge se met en pause et repart automatiquement quand le surplus suffit.

Votre installation peut aussi [autoriser un complément du réseau](#puissance-réseau-acceptée), même la nuit.

## Besoin de partir plus tôt ?

- Pour charger maintenant, appuyez sur [**Boost**](scheduled-charging.md#jai-besoin-de-la-voiture-maintenant).
- Pour compléter la charge chaque nuit, [programmez vos heures creuses](scheduled-charging.md#le-soleil-le-jour-un-complément-la-nuit).
- Pour empêcher toute reprise après une coupure, choisissez **Arrêt**.

## Les messages de l’écran Charge

| Ce que vous voyez | Signification |
|---|---|
| `Suit le soleil : jusqu’à …` | La voiture charge avec le surplus |
| `Pas assez de soleil : 6 A pendant encore …, puis pause.` | Un nuage |
| `Pas de charge. Démarre seul avec assez de soleil. Boost charge tout de suite.` | En attente. Pour charger maintenant, appuyez sur **Boost**, ou choisissez **Normal** |
| `À 6 A, pause dans …` ou `Charge en pause :`, suivi d’une raison | Aucune valeur utilisable n’arrive. Vérifiez le compteur ou la domotique, et **Réglages** > **Mesures** |
| `La charge solaire est désactivée : choisissez Normal ou Arrêt.` | Le réglage **Solaire** est désactivé |

---

## Configuration solaire pour l’installateur

### Réglage rapide

Les pages de réglages demandent le mot de passe installateur, sauf si vous [les avez laissées ouvertes](installation.md#choisir-les-pages-qui-demandent-le-mot-de-passe).

1. [Connectez le compteur à Nova](home-meter.md), par MQTT ou [en HTTP](home-meter.md#envoyer-les-valeurs-en-http). Pour suivre le surplus, la mesure doit indiquer à la fois ce que vous consommez et ce que vous envoyez au réseau.
2. **Vérifiez les limites de la borne.** Dans **Réglages** > **Installation électrique**, vérifiez **Courant maximal du circuit** et **Nombre de phases**, puis **Enregistrer**.
3. Ouvrez **Réglages** > **Solaire** et cochez **Activer la charge solaire**.
4. Choisissez **Ce que Nova suit** : voyez [Quel choix pour votre maison](#quel-choix-pour-votre-maison).
5. Avec une batterie, réglez **Batterie de la maison** : voyez [Batterie de la maison](#batterie-de-la-maison). Laissez les autres réglages tels quels et appuyez sur **Enregistrer**.
6. **Vérifiez le sens.** La page affiche une ligne comme `En ce moment : 1 200 W partent vers le réseau.` Comparez avec votre compteur.
7. **Vérifiez que le compteur voit la voiture.** Branchez la voiture et chargez en mode **Normal**. Par soleil régulier, attendez une nouvelle valeur sur la page **Solaire** : il doit partir moins vers le réseau, ou en venir plus.
   - Si la valeur évolue en sens inverse, le signe est faux. Changez-le là où la valeur est envoyée. Avec l’[automatisation Linky solaire](home-meter.md#linky-avec-panneaux-solaires), échangez `apparent_power` et `injected_v_a` dans le `payload`.
   - Si la valeur reste stable, vérifiez si la batterie alimente la voiture. Sinon, le compteur ne mesure peut-être pas la charge. Attendez d’avoir résolu ce problème avant d’utiliser **Solaire**.
8. Sur l’écran **Charge**, choisissez le mode **Solaire**.

Avec **Puissance solaire pour la voiture**, il n’y a pas de chiffre du réseau. Vérifiez plutôt que la valeur de la page **Solaire** correspond à sa source. Si votre domotique la calcule, elle ne doit pas baisser simplement parce que la voiture charge.

### Quel choix pour votre maison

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

### Batterie de la maison

Ce réglage n’existe qu’avec **Puissance envoyée au réseau**.

- **Aucune** : vous n’avez pas de batterie.
- **La batterie d’abord** : la batterie se charge avant la voiture. Nova laisse pour cela environ 200 W partir au réseau. La voiture démarre quand environ 1 580 W partent vers le réseau (4 340 W en triphasé). La valeur **Puissance de la batterie** est facultative ; avec elle, Nova réagit plus vite quand la batterie alimente la maison.
- **La voiture d’abord** : la puissance qui charge la batterie compte pour la voiture. Nova a besoin de la valeur **Puissance de la batterie**. La batterie peut aussi fournir la [puissance réseau acceptée](#puissance-réseau-acceptée).

Pour envoyer la valeur de la batterie, voyez [Puissance de la batterie](home-meter.md#puissance-de-la-batterie).

**Un chauffe-eau qui utilise votre surplus** (un routeur solaire) : avec **La batterie d’abord**, il reste prioritaire sur la voiture tant que l’eau n’est pas chaude.

**La batterie reste basse les jours de soleil ?** Pour laisser la batterie se remplir, choisissez **Arrêt**.

**Compteur en VA**, comme le Linky : avec **La batterie d’abord**, Nova a besoin d’une valeur du réseau en W, sinon la voiture peut prendre la charge de la batterie. Comme **Puissance réseau**, envoyez la mesure du réseau faite par le système de batterie, s’il en a une (en W). Sinon, voyez [la correction pour un Linky](home-meter.md#linky-avec-panneaux-solaires). Sans batterie, ou avec **La voiture d’abord**, les VA conviennent tels quels.

### Puissance réseau acceptée

La **Puissance réseau acceptée (W ou VA)** fixe le complément que le réseau peut fournir pour atteindre 6 A. La valeur par défaut est 0.

Au-delà de 6 A, seul le surplus solaire permet d’augmenter la charge. Voici un exemple en monophasé avec 700 W de complément autorisé.

| Surplus | La voiture reçoit |
|---|---|
| 500 W | rien : 500 + 700 W ne suffisent pas pour 6 A |
| 900 W | 6 A avec un complément du réseau |
| 2 300 W | 10 A, du soleil seulement |

**À partir de 1 380 W acceptés** (4 140 W en triphasé), la voiture charge à 6 A sans aucun soleil, **la nuit aussi**.

Pour charger à 16 A avec le soleil et le réseau ensemble, utilisez le mode **Normal** avec une [limite de charge](user-guide.md#régler-une-limite-de-charge) de 16 A. Le solaire disponible est toujours utilisé, et le reste est acheté. Une batterie peut aussi alimenter la voiture et se vider.

Ce réglage ne sert pas avec **La batterie d’abord**.

### Nuages, arrêts et jours sans soleil

Si le compteur cesse de transmettre ses mesures, Nova maintient 6 A pendant le délai ci-dessous, puis suspend la charge. Le délestage peut imposer une pause immédiate.

**Continuer quand le soleil baisse (secondes)** règle la durée de la charge à 6 A : 300 (5 minutes) par défaut, 0 pour aucune. Avec 300, la borne s’enclenche au plus 10 fois par heure. **Avec 0, elle peut s’enclencher et se couper jusqu’à 40 fois par heure.** Avec **La voiture d’abord**, gardez 300 : sous 240, un petit surplus peut arrêter et relancer la charge sans cesse. Certaines voitures abandonnent la charge après plusieurs pauses : augmentez la valeur.

### Pause, reprise et arrêt

Si vous passez en **Solaire** pendant une charge, le courant peut baisser immédiatement. Une minuterie réglée directement sur la borne peut aussi interrompre la charge sans que Nova le détecte. [Pause et reprise](user-guide.md#pause-et-reprise)

Après avoir désactivé la charge solaire, vérifiez sur l’écran **Charge** que la voiture charge toujours, ou appuyez sur **Reprendre** : une charge qui démarrait tout juste peut rester en pause.

### Bon à savoir

- **En triphasé** : il faut environ 4 100 W de surplus pour démarrer, même pour une voiture qui charge sur une seule phase.
- **Certaines voitures ont besoin de plus de 6 A** pour charger. La Renault Zoe, par exemple, demande 8 à 10 A.
- **Le délestage** peut être activé en même temps : la plus basse des deux limites s’applique.
- **Deux bornes sur un même compteur** : utilisez le mode **Solaire** sur une seule à la fois, ou laissez votre domotique partager le surplus, avec **Puissance solaire pour la voiture**.
- **Valeur du compteur trop ancienne après (secondes)** est partagé avec le délestage. Plus la durée est longue, plus le délestage réagit tard quand le compteur s’arrête.
- **Votre compteur** doit envoyer ses valeurs actuelles à intervalle fixe. Une moyenne sur une minute convient. Une moyenne sur deux minutes ou plus ne convient pas.
- **W ou VA** : Nova compte 1 VA pour 1 W. Si vous avez un compteur en W, préférez-le.

**Revenir à un firmware plus ancien ?** La charge solaire demande d’abord quelques étapes : voyez [Revenir à un firmware plus ancien](installation.md#revenir-à-un-firmware-plus-ancien).
