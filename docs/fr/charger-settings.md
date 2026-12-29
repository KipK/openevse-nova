[English](../en/charger-settings.md) · [Tous les guides](README.md)

# Les réglages du contrôleur

Le **contrôleur** est la partie de la borne qui gère la charge et la sécurité ; Nova le pilote. Ce guide explique ses réglages. Il s’adresse à l’installateur, ou à la personne qui connaît le mot de passe installateur.

[Courants maximaux](#les-trois-courants-maximaux) · [Tension](#niveau-de-tension) · [Câble](#détection-du-câble) · [Sécurité](#sécurité) · [Calibrage](#calibrage-du-courant) · [Redémarrage](#redémarrer-le-contrôleur)

Chaque réglage est enregistré seul, et la page affiche ensuite la valeur relue sur la borne. Débranchez la voiture avant de changer un réglage du contrôleur : tant qu’elle est branchée, ils sont grisés. **Pas disponible sur cette borne** ou **Cette borne ne permet pas de changer ce réglage.** : votre borne ne le propose pas.

## Les trois courants maximaux

Ils sont dans **Réglages** > **Installation électrique** : le premier dans **Réglages de Nova**, les deux autres dans **Réglages du contrôleur (module EVSE)**. Exemple : un circuit de 20 A et une borne de 32 A.

| Réglage | Ce qu’il protège | Dans l’exemple |
|---|---|---|
| **Courant maximal du circuit** | les câbles et le disjoncteur : Nova ne demande jamais plus. C’est celui à changer si le circuit change | 20 |
| **Courant maximal du contrôleur** | le circuit à tout moment, même quand Nova ne pilote pas la borne, par exemple juste après un redémarrage | 20 ou moins |
| **Courant maximal du matériel** | la borne elle-même | 32 |

- Le curseur du circuit s’arrête au maximum du matériel : la borne ne peut pas donner plus. Celui du contrôleur s’arrête au plus petit des deux. Pour l’augmenter, augmentez d’abord celui du circuit, si le câblage et le disjoncteur le permettent.
- Laissez le maximum du contrôleur au plus égal à celui du circuit. En dessous, il limite aussi la charge. Au-dessus, la page vous prévient.
- Le maximum du matériel est le calibre inscrit sur la borne, **pas celui du circuit**. Il ne peut être réglé **qu’une seule fois**, et seulement s’il ne l’a jamais été : sinon la page l’affiche sans permettre de le changer. **Enregistrer** ne s’active qu’après avoir bougé le curseur, même pour revenir à la même valeur. Une valeur trop basse ne pourra pas être corrigée.

## Niveau de tension

**120 V** ou **208 à 240 V** (le cas en Europe). Pour le changer, choisissez d’abord le mode **Arrêt** sur l’écran **Charge**. Vérifiez ensuite le maximum du contrôleur avant de quitter **Arrêt**.

## Détection du câble

La borne lit alors le courant que le câble de recharge supporte.

- **Activez-la** pour une prise où l’on branche un câble amovible.
- **Laissez-la désactivée** si le câble est attaché à la borne : elle pourrait refuser de charger, avec le défaut **Calibre du câble introuvable**. Débranchez alors la voiture et désactivez-la.

Quand le câble supporte moins que les autres limites, l’écran Charge affiche **Le câble limite la charge à …**. La limite la plus basse l’emporte toujours ([les messages](troubleshooting.md#pourquoi-la-charge-est-elle-limitée-ou-en-pause-)).

## Sécurité

**Réglages** > **Sécurité** demande toujours le mot de passe. Laissez tous les contrôles actifs. **Un contrôle qui échoue encore et encore est une raison d’appeler un électricien, pas de le désactiver.**

| Contrôle | Ce qu’il fait | Sans lui |
|---|---|---|
| **Test du différentiel** | vérifie que la protection contre les fuites de courant de la borne fonctionne | cette protection n’est plus vérifiée |
| **Contrôle de diode** | vérifie qu’un vrai véhicule est au bout du câble | la borne ne le vérifie plus |
| **Contrôle de ventilation** | refuse de charger un véhicule qui demande un local ventilé | elle le charge aussi |
| **Contrôle de terre** | vérifie la liaison à la terre | la borne peut charger sans terre |
| **Contrôle de relais collé** | vérifie que l’interrupteur interne de la borne s’ouvre | la prise peut rester sous tension sans véhicule, et rien ne le signale |
| **Contrôle de température** | baisse ou arrête la charge si la borne est trop chaude | elle ne le fait plus |
| **Contrôle de surintensité** | arrête un véhicule qui tire plus que permis | il n’est plus arrêté |
| **Verrou au démarrage** | après un redémarrage, la borne attend Nova avant de charger | la borne peut lancer seule une charge, même en mode **Arrêt** ou en pause, à son propre maximum, jusqu’à ce que Nova reprenne la main |

Pour désactiver un contrôle, lisez la phrase affichée puis appuyez sur **Désactiver**. La borne affiche ensuite l’alerte **Une protection est désactivée**, sauf pour le test du différentiel. Pour désactiver le **Verrou au démarrage**, la page peut demander de choisir d’abord le mode **Arrêt**.

- **Test du différentiel** : ne le désactivez que si le circuit a son propre différentiel. Puis [redémarrez le contrôleur](#redémarrer-le-contrôleur) avant la prochaine charge.
- **Relais collé** : si le relais est collé, la prise peut être sous tension en ce moment. Coupez le circuit au disjoncteur et faites vérifier le relais.
- **Température et surintensité** : sur certains contrôleurs, ces deux contrôles sont un seul réglage. Désactiver ou réactiver l’un fait alors de même pour l’autre, et la page affiche les deux. Si le contrôle de surintensité ne se réactive pas, réactivez d’abord celui de température.
- Si la borne signale encore un défaut après la désactivation d’un contrôle, la page demande de redémarrer le contrôleur.

**Compteurs de défauts** : un nombre qui augmente signale un problème, appelez un électricien ([ce qu’ils comptent](troubleshooting.md#la-santé-de-la-borne)). **Remettre à zéro** efface aussi le total d’énergie propre au contrôleur ; celui de Nova est conservé.

## Calibrage du courant

Dans **Réglages** > **Compteur d’énergie**. L’énergie comptée, le délestage et le contrôle de surintensité dépendent de cette mesure : n’y touchez que si une pince ampèremétrique montre un écart.

- **Facteur d’échelle** : plus il est haut, plus le courant mesuré est grand.
- **Décalage (mA)** : une correction fixe en milliampères, retirée du courant mesuré. Gardez en général la valeur affichée.

La mesure à la pince se fait sur un seul conducteur, dans un tableau ou un boîtier : confiez-la à un électricien.

1. **Notez les deux valeurs affichées**, par exemple 220 et 0.
2. Lancez une charge. Comparez **Courant mesuré** (écran Charge, **Détails**) avec la pince : par exemple Nova 15 A, pince 16 A.
3. Débranchez la voiture. Ici Nova lit trop bas : augmentez un peu le facteur, par exemple 230. Si Nova lisait trop haut, baissez-le. Appuyez sur **Enregistrer**.
4. Rebranchez, comparez à nouveau et ajustez jusqu’à ce que les deux valeurs soient proches.

**Pour revenir en arrière**, saisissez les valeurs notées et enregistrez. Certains contrôleurs anciens enregistrent mal un décalage négatif : la valeur affichée après l’enregistrement n’est alors pas celle saisie. Saisissez 0 comme décalage et enregistrez.

## Type d’écran

Dans **Réglages** > **Voyant et écran**, **Type d’écran** : choisissez **Couleur** ou **Monochrome**, selon l’écran de votre borne.

## Redémarrer le contrôleur

Dans **Réglages** > **Firmware**, appuyez sur **Redémarrer le contrôleur**, puis **Confirmer le redémarrage**. Comptez jusqu’à 25 secondes.

Utile après un test du différentiel échoué, ou après la désactivation d’un contrôle. Il ne redémarre pas Nova, ne change aucun réglage et ne répare pas une panne : si la cause est toujours là, le défaut revient. Si le **Verrou au démarrage** n’est pas actif, une charge arrêtée avec le bouton de la borne peut reprendre.

| Message | Que faire |
|---|---|
| **Mettez d’abord la charge en pause.** | Appuyez sur **Mettre en pause** sur l’écran Charge |
| **Débranchez d’abord le véhicule.** | Débranchez-le. Avec un défaut de relais collé, coupez le circuit au disjoncteur avant de toucher la prise |
| **Patientez une minute, puis réessayez.** | Attendez |
| **Coupez le circuit au disjoncteur et faites vérifier le relais.** | Faites-le, sans autre essai |
| **Coupez puis remettez la borne au disjoncteur.** | Faites-le. Cela annule une pause |
| **La réponse a été perdue.** | Le redémarrage a peut-être eu lieu. Regardez l’écran Charge avant de recommencer |
| **Il signale un défaut : …** | Le contrôleur a redémarré mais un défaut reste : voir [le dépannage](troubleshooting.md#en-cas-de-problème) |
