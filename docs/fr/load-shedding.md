[English](../en/load-shedding.md) · [Tous les guides](README.md)

# Pourquoi la charge ralentit-elle à la maison ?

Vous allumez le four et la voiture charge moins vite ? C’est le **délestage**. Quand cette fonction est activée, Nova adapte la charge à la consommation de la maison pour éviter de dépasser la puissance de votre abonnement.

Si la puissance disponible devient trop faible, la charge se met en pause. **Vous n’avez rien à faire.** La voiture repart automatiquement quand la consommation baisse. La reprise peut prendre une trentaine de secondes.

Le délestage réagit avec un délai. **Il ne remplace pas le disjoncteur général.**

[Comprendre un message sur le compteur](#quand-quelque-chose-ne-va-pas) · [Configurer le délestage](#réglage-rapide)

## Un exemple

Monophasé, abonnement de 6 kVA (limite 6000, 230 V, borne de 32 A).

| La maison, sans la voiture | La voiture reçoit |
|---|---|
| consomme 1 200 W | 20 A |
| plus un four (2 000 W) | 12 A |
| plus une bouilloire (2 000 W) | une pause : il reste moins de 6 A |
| la bouilloire s’arrête | 12 A |

---

## Configuration du délestage pour l’installateur

### Réglage rapide

Suivez les étapes dans l’ordre. Si vous enregistrez le délestage avant l’arrivée des valeurs du compteur, la charge se met en pause ou passe à 6 A en les attendant. Ces pages demandent le mot de passe installateur, sauf si vous [les avez laissées ouvertes](installation.md#choisir-les-pages-qui-demandent-le-mot-de-passe).

1. [Connectez le compteur](home-meter.md), par MQTT ou [en HTTP](home-meter.md#envoyer-les-valeurs-en-http). Allumez une bouilloire de 2 000 W et vérifiez que **Puissance réseau** augmente d’environ 2 000 W. Sans panneaux, la mention `La maison renvoie` ne doit jamais apparaître. En cas d’anomalie, faites vérifier la configuration avant de continuer.
2. **Vérifiez les limites de la borne.** Dans **Réglages** > **Installation électrique**, vérifiez **Courant maximal du circuit** et **Nombre de phases**, puis **Enregistrer**. Ce sont ceux de la borne, pas de la maison : ils doivent correspondre à ce que l’électricien a installé. Sans cela, Nova ne peut pas enregistrer le délestage. Si Nova indique qu’il ne peut pas lire les limites enregistrées, réglez à nouveau le courant maximal, vérifiez le nombre de phases, puis cochez **Je confirme le nombre de phases.** et **Je confirme la mise en service.**
3. Ouvrez **Réglages** > **Délestage** et cochez **Activer le délestage**.
4. Saisissez dans **Limite de puissance (W ou VA)** la puissance de votre abonnement :

   | Votre abonnement | À saisir |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova n’ajoute aucune marge. Si vous en voulez une, saisissez un nombre plus bas.

5. **En triphasé ?** Si votre compteur donne les ampères de chaque phase, remplissez aussi **Limite de courant par phase (A)** : une phase peut être surchargée alors que le total semble correct.
6. Appuyez sur **Enregistrer**. Laissez les autres réglages tels quels.

En monophasé avec un abonnement de 9 kVA, vous n’avez saisi qu’un nombre : 9000.

![La page Délestage avec une limite de puissance de 9000](../images/fr/load-shedding.png)

### Si le compteur s’arrête

Nova attend 90 secondes par défaut, puis fait ce que vous avez choisi dans **Quand les valeurs du compteur n’arrivent plus** :

- **Mettre la charge en pause** : le choix sûr, et le choix habituel.
- **Charger à 6 A** : environ 1400 W en monophasé, 4100 W en triphasé. Nova ne voit plus la maison. Ne le choisissez que si la maison et la voiture ensemble ne peuvent jamais dépasser votre limite à cette puissance. Si les dernières valeurs ne laissaient pas de place à la voiture, la charge reste en pause. Mais après un redémarrage, Nova les a oubliées : la voiture peut charger à 6 A même si la maison consomme trop.

Quand le compteur fonctionne à nouveau, la charge redevient normale toute seule.

### Les autres réglages

**Limite de courant par phase (A).** En monophasé avec un compteur qui donne la puissance, laissez vide. Remplissez-la quand :

- vous êtes en monophasé et votre compteur donne les ampères mais pas la puissance. Exemple : disjoncteur général de 45 A, saisissez `45` ;
- vous êtes en triphasé. Exemple : disjoncteur général 3 × 25 A, saisissez `25`.

Prenez le **disjoncteur général** de la maison, pas celui de la borne. Une inscription comme 15/45 est une plage : regardez sur quelle valeur il est réglé. Si votre abonnement est plus bas que le disjoncteur, saisissez les ampères de l’abonnement (9 kVA en monophasé : 45. 12 kVA en triphasé : 20).

Elle compte tout ce qui passe sur la phase, voiture comprise. Elle a besoin, dans **Mesures**, du courant de chaque phase utilisée par la borne. Avec les deux limites, la plus stricte l’emporte. Si votre compteur envoie les ampères en retard, utilisez seulement la limite de puissance ([comment vérifier](home-meter.md#valeurs-en-retard)).

**Valeur du compteur trop ancienne après (secondes).** Environ trois fois le temps entre deux valeurs de votre compteur : `90` pour une valeur toutes les 30 secondes. Une valeur plus longue fait que Nova remarque plus tard un compteur arrêté.

**Attente avant d’augmenter le courant (secondes).** Gardez `60`. Nova n’accélère qu’après que la puissance est restée libre ce temps-là. Une attente plus courte peut laisser la maison dépasser la limite. Elle ne retarde jamais le ralentissement.

**Une limite qui change dans la journée.** Votre domotique peut baisser la limite de puissance, par exemple aux heures pleines : voyez [Limite de puissance reçue](home-meter.md#limite-de-puissance-reçue). Par MQTT, envoyez-la en message retenu ; en HTTP, une fois à chaque changement. Après un redémarrage ou un enregistrement des réglages, votre limite configurée s’applique jusqu’à son retour.

**W ou VA.** Certains compteurs donnent des VA au lieu de W. Nova compte 1 VA pour 1 W. Ne convertissez rien.

### Le signal de dépassement

Facultatif. Certains compteurs envoient leur puissance en retard, mais savent dire tout de suite que la puissance de votre abonnement est dépassée. Avec ce signal oui/non, Nova ralentit plus tôt. Pour le mettre en place, voyez [Envoyer le signal de dépassement](home-meter.md#envoyer-le-signal-de-dépassement).

Le signal ne peut que baisser le courant. **Il ne remplace pas le compteur** : la limite de puissance et les valeurs du compteur restent nécessaires. **Il ne garantit pas non plus que votre installation ne disjonctera pas.**

Tant que le signal est actif :

- Une valeur du compteur au-dessus de la limite baisse le courant juste ce qu’il faut, comme d’habitude.
- S’il n’en arrive aucune avant la fin du **Délai avant 6 A** (15 secondes), la charge passe à 6 A.
- S’il en arrive une, le délai repart, une seule fois. Si le signal est toujours actif à la fin, la charge passe à 6 A.
- À 6 A, la charge continue tant que le compteur envoie des valeurs récentes sous la limite. Si le signal dure encore le même délai et qu’il n’y a pas de valeur récente, la charge se met en pause jusqu’à la fin du signal, même si le compteur revient aussitôt.
- Le courant n’augmente jamais.

Quand le signal s’arrête, les règles habituelles reprennent. Une charge mise en pause par le signal attend d’abord le temps d’**Attente avant d’augmenter le courant** (60 secondes). Elle repart ensuite à 6 A, y reste au moins aussi longtemps, puis accélère.

Un `ON` compte 15 minutes au plus, sauf s’il est renvoyé.

**Quel délai ?** Gardez 15 secondes. Exemple avec une voiture de 7,4 kW :

| Voiture à 6 A au plus tard, avec un délai de | 15 secondes | 10 secondes |
|---|---|---|
| aucune valeur du compteur au-dessus de la limite | après 23 secondes | après 18 secondes |
| une valeur arrive tard, à peine au-dessus | après 38 secondes | après 28 secondes |

Avec un abonnement de 6 kVA déjà entièrement utilisé, le compteur peut couper après environ 24 secondes (calculé). Dans ce cas, 10 secondes laisse plus de marge, au prix de quelques passages à 6 A inutiles.

**La même limite des deux côtés.** Donnez à Nova la même **Limite de puissance** que celle que surveille le signal, en général votre abonnement. Si celle de Nova est plus haute, le dépassement peut durer pendant que la voiture charge à 6 A.

### Si Nova redémarre

Si Nova avait mis la charge en pause, il s’en souvient, et la charge reprend toute seule quand il y a de la place. C’est vrai aussi après une coupure de courant.

Mais une coupure de courant annule une pause faite avec **Mettre en pause**. Pour que la borne reste arrêtée, choisissez le mode **Arrêt**.

Parfois, Nova n’est pas sûr d’avoir lui-même mis la charge en pause. Il affiche alors `En pause. Appuyez sur Reprendre pour charger.` et attend **Reprendre**. Cela peut arriver si vous aviez appuyé sur **Mettre en pause** avant le redémarrage, après deux redémarrages rapprochés, ou après une mise à jour ratée.

### La vitesse de réaction

- **Ralentir** : dès la valeur suivante du compteur. Pour un seul appareil allumé, en 15 à 45 secondes environ, selon la fréquence d’envoi du compteur. Plusieurs changements rapprochés peuvent demander jusqu’à 2 minutes environ.
- **Accélérer** : environ 60 à 90 secondes après que la puissance s’est libérée, parfois plus.
- **Repartir après une pause** : environ 30 secondes après qu’il y a de nouveau de la place.

Pour que cela fonctionne bien, le compteur doit envoyer une valeur à intervalle fixe, même quand rien ne change, et chaque valeur doit arriver à Nova en moins de 10 secondes. Il ne doit pas envoyer une moyenne sur plusieurs minutes.

### Quand quelque chose ne va pas

Ces messages s’affichent sur l’écran **Charge**. Pour les autres, comme `En pause. Appuyez sur Reprendre pour charger.`, voyez le [guide d’utilisation](user-guide.md#en-cas-de-problème). Si vous avez choisi **Charger à 6 A**, ils peuvent commencer par `Charge à 6 A :` ou `Limité à 6 A :`.

| Ce que vous voyez | Pourquoi | Que faire |
|---|---|---|
| `Charge en pause : le compteur n’a pas envoyé de valeur récente. Reprise automatique.` | Le compteur est éteint, ou envoie trop rarement | Sous **Ce que Nova voit**, regardez l’âge de chaque valeur. Plus rien n’arrive : vérifiez le compteur. Les valeurs arrivent lentement : augmentez **Valeur du compteur trop ancienne après (secondes)** |
| `Charge en pause : Nova attend une deuxième mesure du compteur. Reprise automatique.` | Nova vient de redémarrer, ou les réglages du compteur ont été enregistrés | Attendez jusqu’à une minute et demie |
| `Charge en pause : la maison consomme trop. Reprise automatique.` | Une voiture ne peut pas charger sous 6 A | Éteignez un appareil, ou attendez |
| `Charge en pause : signal de dépassement. Reprise automatique.`, ou `Charge à 6 A : signal de dépassement.` | Votre compteur ou votre domotique signale que la limite de votre installation est dépassée | Éteignez un appareil, ou attendez. Si cela dure, regardez la valeur de **Signal de dépassement** dans **Mesures** |
| La charge s’arrête et repart souvent | La place restante est proche de 6 A | Utilisez moins d’appareils pendant la charge |
| `Charge en pause : une valeur du compteur n’est pas configurée.` ou `aucune valeur du compteur n’est configurée` | Une limite est réglée, mais sa valeur manque | La page **Délestage** dit laquelle. Ajoutez son topic dans **Mesures**, ou videz cette limite |
| `Charge en pause : le compteur a envoyé une valeur illisible. Reprise automatique.` | Le compteur a envoyé un mot comme « unavailable », ou un nombre impossible | Vérifiez le compteur dans votre domotique |
| La maison dépasse la limite un moment | Valeurs en retard, ou tension fausse | Voyez [Valeurs en retard](home-meter.md#valeurs-en-retard) et [Tension](home-meter.md#tension) |
| **Réglages MQTT illisibles** | Les réglages du compteur sont abîmés | [Saisissez-les à nouveau](home-meter.md#si-les-réglages-sont-perdus) |
| `Charge en pause : les réglages du délestage ont été perdus.` | Les réglages enregistrés sont abîmés | Vérifiez et enregistrez **Courant maximal du circuit**, puis remplissez à nouveau **Délestage** et enregistrez |
