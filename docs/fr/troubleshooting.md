[English](../en/troubleshooting.md) · [Tous les guides](README.md)

# Dépannage

Sur l’écran **Charge**, touchez une alerte ou ouvrez **Détails** pour voir ce qui empêche la charge.

- [La page ne s’ouvre pas ou la borne affiche un défaut](#en-cas-de-problème)
- [La charge ralentit ou reste en pause](#pourquoi-la-charge-est-elle-limitée-ou-en-pause-)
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
| **Mise en pause par le contrôleur.** | Autre chose a arrêté la charge, par exemple une minuterie réglée dans la borne, ou Nova a redémarré | Appuyez sur **Reprendre** |
| La charge ne démarre pas à l’heure prévue | La voiture a pu se mettre en veille pendant l’attente | Vérifiez [l’heure et les jours programmés](scheduled-charging.md). Si tout est correct, vérifiez si la voiture est en veille |
| **Réglez d’abord l’horloge de la borne.** | La borne ne connaît pas l’heure | Vérifiez que votre Wi-Fi a accès à Internet |
| **Le contrôleur de charge ne répond pas** | Nova ne communique plus avec le contrôleur | Coupez son disjoncteur au tableau pendant une minute, puis remettez-le. Cela annule une pause. Si cela persiste, appelez votre installateur |
| **Défaut de la borne** | La borne a détecté un problème électrique | Voyez ci-dessous |

**Défaut de la borne.** Notez le code. Coupez le disjoncteur de la borne, puis débranchez la voiture. Ne touchez pas un câble abîmé. Si rien ne semble brûlé, remettez le courant une seule fois. Si le défaut revient, laissez coupé et appelez un électricien.

Pour le reste (autre réseau Wi-Fi, mot de passe perdu, mise à jour), voyez le [guide de configuration](installation.md).

## Pourquoi la charge est-elle limitée ou en pause ?

La limite la plus basse l’emporte toujours. Le message de l’écran Charge la nomme.

| Message | Signification |
|---|---|
| **Arrêtée après …, comme prévu.** | [La limite de cette charge](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie) est atteinte |
| **Arrêtée à …, comme prévu.** | [Le niveau de batterie ou l’autonomie choisis](vehicle.md#arrêter-à-un-niveau-de-batterie-ou-à-une-autonomie) sont atteints |
| **Attend une nouvelle valeur de la voiture.** | [Nova arrêtera à la prochaine nouvelle valeur](vehicle.md#quand-une-limite-narrête-pas-ou-arrête-tard) |
| **Votre réglage fixe le maximum.** | Vous avez choisi cette limite. Relevez-la si vous voulez |
| **Limite de l’installation** | Le maximum réglé par l’installateur |
| **Le câble limite la charge** | Votre câble de recharge ne supporte pas plus |
| **Limite du contrôleur** | Le maximum de la borne elle-même |
| **Limite liée à la communication avec le contrôleur** | Une limite de sécurité quand Nova ne communique plus avec le contrôleur |
| Un message sur le **soleil** | Mode **Solaire** : voyez [Charge solaire](solar-charging.md#les-messages-de-lécran-charge) |
| Un message sur la **programmation**, une plage ou un **objectif** | Mode **Programmé** : voyez [Charge programmée](scheduled-charging.md) |
| Un message sur la **maison** ou le **compteur** | Le [délestage](load-shedding.md) protège votre disjoncteur général |
| **Défaut de la borne** | La borne s’est arrêtée par sécurité. Voyez [le tableau ci-dessus](#en-cas-de-problème) |

Une étiquette d’**alerte** en haut de l’écran Charge signale quelque chose à vérifier. Appuyez dessus pour en savoir plus.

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
