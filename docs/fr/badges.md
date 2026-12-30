[English](../en/badges.md) · [Tous les guides](README.md)

# Charger avec un badge

Si votre borne a un lecteur de badges, vous pouvez réserver la charge aux personnes qui ont un badge. Au départ, l’accès est libre : personne n’a besoin de badge.

Le badge seul suffit pour démarrer, arrêter et reprendre la charge, même sans Wi-Fi.

## Tous les jours

| Je veux… | Je fais… |
|---|---|
| Charger | Je présente mon badge, puis je branche la voiture dans la minute. Ou je branche d’abord, puis je présente mon badge |
| Arrêter | Je présente le même badge |
| Reprendre | Je le présente encore |

Tenez le badge devant le lecteur environ une seconde. Entre deux présentations, éloignez-le au moins trois secondes. Un badge laissé sur le lecteur ne compte qu’une fois.

Exemple : le soir, Anna branche sa voiture en mode **Programmé** et présente son badge. La charge commence toute seule à 22:00. Si elle change d’avis à 21:00, elle présente de nouveau son badge et rien ne démarre.

- Le mode choisi est respecté : en **Solaire** ou en **Programmé**, la voiture attend le soleil ou l’heure prévue. En **Arrêt**, le badge ne démarre rien.
- Après un arrêt, la borne attend 30 secondes avant de repartir. Vous n’avez pas à présenter le badge une nouvelle fois.
- Si la maison consomme trop, le [délestage](load-shedding.md) fait attendre la voiture. Elle démarre seule ensuite.
- Pendant la charge d’Anna, le badge de Marc n’a aucun effet.
- Si une [limite pour cette charge](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie) a arrêté la voiture, présenter le badge enlève la limite et relance la charge.

**Il faut présenter le badge à nouveau** quand la voiture a été débranchée, après une coupure de courant, une mise à jour ou un redémarrage de la borne. Après une coupure la nuit, la voiture attend donc votre badge. Le bouton [**Démarrer**](user-guide.md#démarrer-chaque-charge-vous-même), lui, n’est pas redemandé après une coupure.

## Ajouter un badge

1. Ouvrez **Réglages** > **Accès** et saisissez le [mot de passe installateur](installation.md#le-mot-de-passe-installateur).
2. Sous **Badges**, écrivez un nom, par exemple « Anna », puis appuyez sur **Ajouter un badge**.
3. L’écran de la borne affiche `Badge a ajouter`. Présentez le badge au lecteur dans la minute : `Badge ajoute` s’affiche, et **Badge ajouté.** sur la page.
4. Cochez **Exiger un badge pour charger**.

Vous pouvez enregistrer jusqu’à 16 badges. Pour en supprimer un, appuyez sur **Retirer**. Si ce badge a démarré la charge en cours, elle s’arrête. Tant qu’un badge est exigé, il doit en rester au moins un.

**Cocher la case arrête la charge en cours.** Présentez ensuite un badge pour la reprendre.

Un téléphone ne peut en général pas servir de badge : il donne un numéro différent à chaque fois.

## Démarrer sans badge

Badge oublié ? Avec **Autoriser le démarrage sans badge depuis la page web ou MQTT**, l’écran **Charge** propose **Démarrer sans badge** quand une voiture est branchée. L’option est désactivée au départ.

**Toute personne sur votre réseau peut alors démarrer la charge**, y compris depuis le Wi-Fi de la borne. Home Assistant le peut aussi, si vous avez coché [**Accepter les commandes**](home-assistant.md#accepter-les-commandes) : [la carte](home-assistant.md#la-carte-pour-votre-tableau-de-bord) affiche alors le même bouton.

Cette autorisation vaut pour la voiture branchée. La suivante a besoin d’un badge ou d’un nouveau **Démarrer sans badge**. N’importe quel badge enregistré peut arrêter cette charge.

Sans cette option, on peut toujours mettre en pause depuis la page, et reprendre une charge déjà autorisée par un badge.

## Ce que dit la borne

| Écran Charge | Écran de la borne | Que faire |
|---|---|---|
| **Présentez votre badge pour charger.** | `Badge SVP` | Présentez votre badge |
| **Badge inconnu.** | `Badge inconnu` | Ce badge n’est pas enregistré : ajoutez-le |
| **Le lecteur de badge ne répond pas.** | `Erreur RFID` | Voyez ci-dessous |

Pendant un ajout, l’écran de la borne peut aussi dire `Deja enregistre` (ce badge est déjà dans la liste) ou `Badge non ajoute` (recommencez l’ajout).

L’écran de la borne n’affiche ces textes que si [Nova y écrit](user-guide.md#lécran-de-la-borne).

## Si le lecteur ne répond plus

La charge en cours continue. Aucune nouvelle charge ne peut démarrer, même avec **Démarrer sans badge**.

En attendant la réparation, décochez **Exiger un badge pour charger** dans **Réglages** > **Accès**. Vos badges restent enregistrés.

Si la page indique que les réglages des badges sont abîmés, appuyez sur **Désactiver la protection**, puis ajoutez de nouveau vos badges.

## Bon à savoir

- **Un badge peut être copié.** Il évite qu’un passant se serve de votre borne, mais ce n’est pas une serrure de haute sécurité.
- Nova n’affiche et n’envoie jamais le numéro d’un badge. Les noms ne se voient que sur la page **Accès**.
- **Un firmware plus ancien peut ignorer les badges.** Si vous [en installez un](installation.md#revenir-à-un-firmware-plus-ancien), vérifiez ensuite qui peut charger.
