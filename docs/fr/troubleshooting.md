[English](../en/troubleshooting.md) · [Tous les guides](README.md)

# Dépannage

Sur l’écran **Charge**, touchez une alerte ou ouvrez **Détails** pour voir ce qui empêche la charge.

- [La page ne s’ouvre pas ou la borne affiche un défaut](#en-cas-de-problème)
- [La charge ralentit ou reste en pause](#pourquoi-la-charge-est-elle-limitée-ou-en-pause-)
- [La borne est chaude](#la-borne-est-chaude) ou [une protection est désactivée](#la-santé-de-la-borne)
- [Des valeurs envoyées en HTTP sont refusées ou absentes](#valeurs-envoyées-en-http)
- [Une mise à jour ne marche pas](#une-mise-à-jour-ne-marche-pas)
- [Une langue n’arrive pas](#une-langue-narrive-pas)
- [La voiture attend le soleil](solar-charging.md#les-messages-de-lécran-charge) ou [une plage horaire](scheduled-charging.md#lheure-et-le-fuseau-horaire)
- [La borne attend le compteur](load-shedding.md#quand-quelque-chose-ne-va-pas)
- [La voiture suivante ne charge pas](#limite-atteinte-ou-coupure-de-courant)
- [La batterie de ma voiture n’apparaît pas ou la charge ne s’arrête pas](vehicle.md#quand-une-limite-narrête-pas-ou-arrête-tard)
- [J’ai oublié le mot de passe installateur](installation.md#mot-de-passe-installateur-perdu)

## En cas de problème

| Ce que vous voyez | Cause probable | Que faire |
|---|---|---|
| La page ne s’ouvre pas | Téléphone sur un autre réseau ou nouvelle adresse IP de la borne | Connectez-vous à votre Wi-Fi. Cherchez son adresse IP dans la liste des appareils de votre box. Vérifiez que la borne est alimentée |
| **Connexion à la borne perdue. Reconnexion…** | Wi-Fi faible ou borne éteinte | Vérifiez la portée du Wi-Fi et l’alimentation |
| **La borne a refusé la connexion en direct.** | Trop de pages ou d’appareils ouverts | Fermez les autres pages |
| **Charge arrêtée** | Le mode est **Arrêt** | Appuyez sur **Repasser en mode Normal** |
| **En pause. Appuyez sur Reprendre pour charger.** | Quelqu’un a mis la charge en pause, ou la borne était déjà arrêtée quand Nova a redémarré | Appuyez sur **Reprendre** |
| **Appuyez sur Démarrer pour charger.** | Vous avez choisi de [démarrer chaque charge vous-même](user-guide.md#démarrer-chaque-charge-vous-même) | Appuyez sur **Démarrer**. Pas de bouton ? Vérifiez que la voiture est branchée |
| La charge ne démarre pas à l’heure prévue | La voiture a pu se mettre en veille pendant l’attente | Vérifiez [l’heure et les jours programmés](scheduled-charging.md). Si tout est correct, vérifiez si la voiture est en veille |
| **Réglez d’abord l’horloge de la borne.** | La borne ne connaît pas l’heure | Vérifiez que votre Wi-Fi a accès à Internet |
| **Le contrôleur de charge ne répond pas** | Nova ne communique plus avec le contrôleur | Coupez son disjoncteur au tableau pendant une minute, puis remettez-le. Cela annule une pause. Si cela persiste, appelez votre installateur |
| **Défaut de la borne** | La borne a détecté un problème électrique | Voyez ci-dessous |

**Défaut de la borne.** Ouvrez **Détails** et notez le nom et le code du défaut. Coupez le disjoncteur de la borne, puis débranchez la voiture. Ne touchez pas un câble abîmé. Si rien ne semble brûlé, remettez le courant une seule fois. Si le défaut revient, laissez coupé et appelez un électricien.

Pour le reste (autre réseau Wi-Fi, mot de passe perdu, mise à jour), voyez le [guide de configuration](installation.md).

## Valeurs envoyées en HTTP

La borne répond à chaque message. `{"accepted":true}` veut dire qu’elle a les valeurs. Sinon :

| Réponse | Que faire |
|---|---|
| `401` | Le jeton est faux, remplacé ou révoqué. Vérifiez la ligne `Bearer`, ou [créez un nouveau jeton](home-meter.md#le-jeton) |
| `403` | Utilisez l’adresse IP de la borne dans l’adresse de l’émetteur |
| `409` `inputs_changed` | Des réglages ont été enregistrés pendant l’envoi. Renvoyez avec une valeur fraîche |
| `400` | Le message n’est pas une simple liste de champs et de nombres : pas d’unité, pas de guillemets autour d’un nombre, pas d’heure |
| `422` avec un nom de champ | Cette valeur n’est pas réglée sur **HTTP** dans la page, elle est hors limites (mA au lieu de A, par exemple), ou l’autonomie est dans l’autre unité |
| `503` | La borne est occupée, par exemple pendant une réinitialisation. Le message suivant suffira |

**La ligne dit « L’émetteur n’a envoyé aucune valeur » :** l’émetteur a envoyé `null`. Regardez son capteur. **« Rien reçu de l’émetteur pour le moment. »** : rien n’est arrivé depuis le dernier démarrage ou enregistrement. Essayez avec l’[exemple `curl`](home-meter.md#envoyer-les-valeurs-en-http).

## Pourquoi la charge est-elle limitée ou en pause ?

La limite la plus basse l’emporte toujours. Le message de l’écran Charge la nomme.

| Message | Signification |
|---|---|
| **Arrêtée après …, comme prévu.** | [La limite de cette charge](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie) est atteinte |
| **Arrêtée à …, comme prévu.** | [Le niveau de batterie ou l’autonomie choisis](vehicle.md#arrêter-à-un-niveau-de-batterie-ou-à-une-autonomie) sont atteints |
| **Attend une nouvelle valeur de la voiture.** | [Nova arrêtera à la prochaine nouvelle valeur](vehicle.md#quand-une-limite-narrête-pas-ou-arrête-tard) |
| **Votre réglage fixe le maximum.** | Vous avez choisi cette limite. Relevez-la si vous voulez |
| **Limite de l’installation** | Le maximum réglé par l’installateur |
| **Le câble limite la charge** | Votre câble de recharge ne supporte pas plus : [détection du câble](charger-settings.md#détection-du-câble) |
| **Borne chaude : courant abaissé à …** | [La borne se protège de la chaleur](#la-borne-est-chaude) |
| **Limite du contrôleur** | Le [maximum du contrôleur](charger-settings.md#les-trois-courants-maximaux) |
| **Limite liée à la communication avec le contrôleur** | Une limite de sécurité quand Nova ne communique plus avec le contrôleur |
| **Présentez votre badge pour charger.** | La borne [demande un badge](badges.md) |
| Un message sur le **soleil** | Mode **Solaire** : voyez [Charge solaire](solar-charging.md#les-messages-de-lécran-charge) |
| Un message sur la **programmation**, une plage ou un **objectif** | Mode **Programmé** : voyez [Charge programmée](scheduled-charging.md) |
| Un message sur la **maison** ou le **compteur** | Le [délestage](load-shedding.md) protège votre disjoncteur général |
| **Défaut de la borne** | La borne s’est arrêtée par sécurité. Voyez [le tableau ci-dessus](#en-cas-de-problème) |

Une étiquette d’**alerte** en haut de l’écran Charge signale quelque chose à vérifier. Appuyez dessus pour en savoir plus.

## Une mise à jour ne marche pas

Ouvrez **Réglages** > **Firmware**. La version en cours ne change que si la mise à jour a réussi.

| Ce que dit la page | Que faire |
|---|---|
| **Recherche impossible** | Vérifiez que votre téléphone ou ordinateur a Internet. Ou envoyez le fichier de mise à jour |
| **La borne n’arrive pas à joindre GitHub, ou sa connexion est trop lente** | Vérifiez que votre box a Internet et que le Wi-Fi arrive bien à la borne. Ou envoyez le fichier de mise à jour |
| **Cette version n’est pas encore prête** | Attendez dix minutes et relancez la recherche |
| **Une charge est en cours** | Appuyez sur **Pause** sur l’écran **Charge**, puis réessayez |
| **Aucune mise à jour en cours** | La demande n’est pas arrivée à la borne. Réessayez |
| **La mise à jour n’a pas abouti** ou **Le téléchargement a échoué** | Réessayez plus tard, ou envoyez le fichier de mise à jour |

[Comment mettre à jour](user-guide.md#mettre-nova-à-jour) · [Envoyer un fichier](installation.md#mettre-à-jour-le-firmware)

## Une langue n’arrive pas

[Comment fonctionnent les langues](user-guide.md#choisir-sa-langue)

| Ce que vous voyez | Que faire |
|---|---|
| Aucun bouton de langue en haut | Les boutons ne s’affichent que si la borne est sur le Wi-Fi de la maison et que son réseau `nova-` est coupé. Si vous avez déjà appuyé sur **English**, choisissez dans **Réglages** > **Langue** |
| **La borne n’atteint pas Internet.** | Vérifiez que votre box a Internet. Juste après le démarrage de la borne, attendez une minute. Sans Internet, elle reste en anglais |
| **Réessayez après la charge.** | MQTT est activé et la voiture charge. Attendez la fin, ou appuyez sur **Pause**, puis choisissez de nouveau la langue |
| **Retirez d’abord une langue.** | Une carte Wi-Fi de 4 Mo en garde trois. Retirez-en une dans **Réglages** |
| **Trop d’essais. Réessayez plus tard.** | Attendez jusqu’à une heure |
| **La borne est occupée. Réessayez.** ou **Le téléchargement a échoué.** | Attendez quelques minutes, et la fin de la mise à jour s’il y en a une. Puis réessayez |
| Des textes restent en anglais après une mise à jour | Ouvrez la page quand aucune charge n’est en cours, avec Internet sur la borne |

## La borne est chaude

Au-dessus d’environ 65 °C à l’intérieur, la borne baisse elle-même le courant, jusqu’à 6 A s’il le faut. La charge continue, plus lentement. Le courant normal revient quand la température est redescendue vers 60 °C. Si elle chauffe encore, la charge s’arrête avec un défaut.

- En plein soleil ou dans un coffret fermé, donnez-lui de l’ombre et de l’air.
- Choisir une [limite de courant](user-guide.md#régler-une-limite-de-charge) plus basse réduit aussi la chaleur.
- Si cela arrive par temps frais, ou si vous sentez une odeur de brûlé ou voyez une trace sur le câble ou la prise, coupez le disjoncteur et appelez un électricien. Un fil mal serré chauffe.

## La santé de la borne

**Réglages** > **État de la borne** affiche la **Santé de la borne** : combien de défauts la borne a comptés depuis sa fabrication, et quels contrôles de sécurité sont actifs.

| Compteur | Ce qu’il compte |
|---|---|
| **Fuites de courant détectées** | Du courant est passé ailleurs que par la voiture, et la borne a coupé |
| **Défauts de terre** | La borne n’a pas trouvé la prise de terre de la maison |
| **Défauts de relais collé** | L’interrupteur interne de la borne ne s’est pas ouvert quand il le fallait |

Ces compteurs ne redescendent jamais seuls et s’arrêtent vers 250. Un ancien nombre n’est pas un problème en soi : sur certaines bornes, une simple coupure de courant ajoute un défaut de terre. Regardez plutôt si un nombre **augmente**. Dans ce cas, appelez un électricien. Pour un relais collé, coupez d’abord le disjoncteur.

**Une protection est désactivée.** Une des protections de la borne a été désactivée dans ses réglages. Demandez à votre installateur pourquoi, et faites-la réactiver ([ce que fait chaque contrôle](charger-settings.md#sécurité)). Le test du différentiel peut être désactivé sans alerte : il est inutile quand le circuit a déjà son propre différentiel.

**Non communiqué** signifie que la borne n’a pas ce contrôle, ou que Nova ne peut pas le savoir.

## Limite atteinte ou coupure de courant

**Pour continuer à charger**, attendez 30 secondes, puis appuyez sur **Reprendre sans limite** ou brièvement sur le bouton de la borne. Vous pouvez aussi fixer une nouvelle limite. La charge repart alors sauf si vous l’aviez mise en pause.

Débrancher la voiture ou choisir **Limite de charge** > **Cette charge** > **Enlever la limite** efface la limite. Si elle était atteinte, la charge peut redémarrer. **Reprendre**, **Boost** ou quitter **Arrêt** efface aussi une limite atteinte.

Une pause, un changement de mode ou un défaut conserve une limite encore en cours.

**Après une coupure de courant ou un redémarrage**

- La limite est toujours là. Une limite atteinte est enregistrée tout de suite, et la charge reste arrêtée.
- Une limite pas encore atteinte peut recompter jusqu’à 5 minutes de charge : la voiture reçoit alors un peu plus.
- Une limite réglée ou enlevée dans les 30 dernières secondes avant la coupure peut être perdue, ou revenir.
- Si vous avez changé de voiture pendant la coupure, la borne ne peut pas toujours le savoir.

**Quand la voiture suivante ne charge pas.** Normalement, débrancher suffit. Après une coupure de courant ou un redémarrage, la borne peut ne pas avoir vu la voiture partir, par exemple si une minuterie est réglée dans la borne elle-même. Appuyez sur **Reprendre sans limite** ou sur **Reprendre**.

## Programmation après une coupure

La charge peut dépasser l’objectif de cinq minutes de charge au maximum. Si vous avez changé de voiture pendant la coupure et que la charge est restée en attente, Nova peut conserver le décompte précédent. Vérifiez l’objectif avant de l’augmenter ou de lancer un **Boost**.
