[English](../en/installation.md) · [Tous les guides](README.md)

# Configurer et entretenir la borne

[Avant d’installer Nova](#avant-dinstaller-nova) · [Première configuration](#première-configuration) · [Mise à jour](#mettre-à-jour-le-firmware) · [Mot de passe perdu](#mot-de-passe-installateur-perdu) · [Bouton de la carte Wi-Fi](#le-bouton-de-la-carte-wi-fi)

> L’installation électrique est faite par un électricien qualifié. Le **courant maximal** réglé dans Nova doit correspondre au circuit : trop haut, il peut faire chauffer les câbles.

## Avant d’installer Nova

Votre borne a encore le firmware d’origine ? Suivez [Passer à Nova](switch-to-nova.md).

Une carte neuve, ou une borne qui ne répond plus ? Suivez [Installer Nova par USB](install-usb.md) : une page du site de Nova l’installe depuis votre navigateur, sans fichier à télécharger.

Votre borne contient deux programmes : Nova, et celui du **contrôleur**, la carte qui gère la sécurité électrique. Nova a besoin d’un contrôleur en **version 8.2.3 ou plus récente**. Si le vôtre est plus ancien, faites-le d’abord mettre à jour : Nova ne peut pas le faire. Une fois Nova en marche, la version est indiquée à **Version du contrôleur** dans **Réglages** > **État de la borne**, avec un avertissement si elle est trop ancienne.

Avec une version plus ancienne, la charge peut rester bloquée. Ou, après une coupure de courant, elle peut partir avant que Nova n’applique vos réglages : badge, programmation, limite de courant.

Si une ancienne borne lance la charge toute seule avec une minuterie réglée sur son propre écran, désactivez cette minuterie. Utilisez plutôt la [programmation](scheduled-charging.md) de Nova.

## Première configuration

Il vous faut la borne sous tension, un téléphone ou un ordinateur, et le nom et le mot de passe du Wi-Fi de la maison.

Sur une borne neuve, la configuration est **en anglais**. Les étapes ci-dessous donnent les mots affichés, avec leur sens entre parenthèses. Une fois la borne sur le Wi-Fi de la maison, la première page ouverte à son adresse propose [le français](user-guide.md#choisir-sa-langue).

1. Dans la liste des réseaux Wi-Fi de votre téléphone, choisissez le réseau nommé `nova-` suivi de six caractères, par exemple `nova-a1b2c3`. Son mot de passe est `openevse`. C’est le Wi-Fi propre à la borne, appelé **point d’accès**.
2. Une page s’ouvre souvent toute seule. Appuyez sur **Open in browser** (ouvrir dans le navigateur) ou **Continue here** (continuer ici). Si rien ne s’ouvre, tapez `http://192.168.4.1` dans votre navigateur.
3. Appuyez sur **Start setup** (commencer la configuration).
4. **Installer password** (mot de passe installateur) : choisissez-en un de 6 à 32 caractères, sans accents. Saisissez-le dans **New password** (nouveau mot de passe) et **Confirm new password** (confirmer le nouveau mot de passe), puis appuyez sur **Create installer password** (créer le mot de passe installateur). Notez-le : [un mot de passe perdu se récupère difficilement](#mot-de-passe-installateur-perdu).
5. **Access-point password** (mot de passe du point d’accès) : pour remplacer `openevse`, saisissez un mot de passe d’au moins 8 caractères dans **New access-point password** (nouveau mot de passe du point d’accès) et appuyez sur **Confirm password change** (confirmer le changement). Ou appuyez sur **Skip this step** (passer cette étape).
6. **Installer maximum** (maximum installateur) : réglez **Maximum current of the circuit** (courant maximal du circuit), par exemple 16 A. Sous **Phase count** (nombre de phases), choisissez **Single-phase** (monophasé) ou **Three-phase** (triphasé). En cas de doute, demandez à l’électricien. Cochez **I confirm commissioning.** (je confirme la mise en service), puis appuyez sur **Save** (enregistrer).

   Si une voiture est branchée, la charge peut démarrer environ 60 secondes plus tard.

7. **Connect to Wi-Fi** (connecter au Wi-Fi) : appuyez sur **Scan** (rechercher des réseaux), choisissez le réseau de la maison, saisissez son mot de passe dans **Wi-Fi password** (mot de passe Wi-Fi) et appuyez sur **Connect** (connecter). Pour utiliser la borne sans le Wi-Fi de la maison, appuyez sur **Skip this step** (passer cette étape) : vous y accédez alors seulement par son propre Wi-Fi.
8. Notez les deux adresses affichées. Puis appuyez sur **Finish: switch off the setup network and open Nova on my network** (terminer : couper le réseau d’installation et ouvrir Nova sur mon réseau).
9. Si la page ne revient pas toute seule, reconnectez votre téléphone au Wi-Fi de la maison et ouvrez l’une des deux adresses.

![L’étape où l’on règle le courant maximal et le nombre de phases](../images/en/setup.png)

## Le mot de passe installateur

Il protège les réglages. Saisissez-le et appuyez sur **Déverrouiller**. Recharger la page vous laisse déverrouillé ; un nouvel onglet le redemande. Les pages se verrouillent toutes seules après 10 minutes sans usage, et dans tous les cas au bout d’une heure. Touchez le cadenas en haut de la page (**Verrouiller**) quand vous avez fini, surtout sur un appareil partagé. Après 5 mots de passe faux, il faut attendre, de plus en plus longtemps.

## Choisir les pages qui demandent le mot de passe

Au départ, toutes les pages de réglages demandent le mot de passe, sauf **Programmation**. Pour le changer, ouvrez **Réglages** > **Accès**, décochez la page sous **Pages protégées**, saisissez le mot de passe installateur et appuyez sur **Enregistrer**. **Accès**, **Installation électrique** et **Sécurité** le demandent toujours.

Par exemple, laissez **Solaire** ouverte pour que toute la famille puisse activer la fonction solaire et changer ses réglages sans le mot de passe. Choisir le mode **Solaire** sur l’écran **Charge** ne le demande jamais.

**Une page ouverte est utilisable par tout le monde** : tous les appareils de votre Wi-Fi ou du Wi-Fi de la borne, et n’importe qui sur Internet si vous avez rendu Nova accessible de là. Avant d’ouvrir une page :

- **Délestage**, **Solaire**, **Mesures**, **MQTT** : de mauvaises valeurs peuvent empêcher le délestage de protéger votre disjoncteur général.
- **Compteur d’énergie** : n’importe qui peut remettre le total à zéro, pour de bon, ou changer le [calibrage du courant](charger-settings.md#calibrage-du-courant), et de mauvaises valeurs peuvent empêcher le délestage et le contrôle de surintensité de protéger.
- **Réseau** : quelqu’un peut connecter la borne à un autre réseau. Une machine qui y a l’adresse de votre broker MQTT reçoit alors son mot de passe.
- **Firmware** : n’importe qui peut [redémarrer le contrôleur](charger-settings.md#redémarrer-le-contrôleur), et n’importe quel firmware peut être installé. Il peut tout modifier, limites électriques et contrôles de sécurité compris, lire vos mots de passe Wi-Fi et MQTT, et rester même si vous protégez à nouveau la page.
- **Le Wi-Fi de la borne compte aussi.** Il démarre tout seul quand le Wi-Fi de la maison est coupé, et tout le monde peut trouver son mot de passe d’usine, `openevse`. Changez-le d’abord, dans **Réseau**.

Une réinitialisation depuis la page demande toujours le mot de passe.

Un compteur ou une domotique qui envoie des valeurs en HTTP n’utilise pas ce mot de passe mais un [jeton](home-meter.md#le-jeton), à créer dans **Réglages** > **Accès**.

## Mettre à jour le firmware

Le firmware, c’est Nova lui-même. Le plus simple est de laisser [la borne le télécharger](user-guide.md#mettre-nova-à-jour) (**Mise à jour en ligne**). Pour l’envoyer vous-même (**Mise à jour manuelle**), il vous faut le **fichier de mise à jour** de la carte Wi-Fi de votre borne. Les versions publiées sont sur la [page Releases](https://github.com/KipK/openevse-nova/releases) du projet : prenez `nova-esp32-vX.Y.Z.bin`, où `vX.Y.Z` est la version. C’est le même pour toutes les cartes. Les fichiers dont le nom contient `usb` ne sont pas pour cette page. **N’installez que des fichiers Nova provenant d’une source de confiance.** Nova contrôle le fichier mais ne vérifie pas la signature de l’éditeur. Un autre firmware peut ignorer le courant maximal réglé.

1. Si la voiture charge, appuyez sur **Mettre en pause**.
2. Ouvrez **Réglages** > **Firmware**. Déverrouillez la page si elle est protégée.
3. Sous **Mise à jour manuelle**, choisissez le fichier dans **Image du firmware**.
4. Appuyez sur **Vérifier l’installation**. Dans la fenêtre qui s’ouvre, saisissez à nouveau le mot de passe installateur si la page est protégée, puis appuyez sur **Installer le firmware**.
5. Attendez que Nova redémarre. Ne coupez pas le courant.

Vos réglages sont conservés. Si la nouvelle version ne démarre pas correctement, la borne revient à la précédente et affiche **Mise à jour échouée. Version précédente en service.**

Pour remettre le firmware d’origine de la borne, voyez [Revenir au firmware d’origine](switch-to-nova.md#revenir-au-firmware-dorigine).

## Enregistrer et restaurer les réglages

Dans **Réglages** > **Firmware**, **Fichier des réglages**, vous pouvez garder vos réglages dans un fichier sur votre téléphone ou votre ordinateur, par exemple avant de remplacer la carte Wi-Fi.

**Dans le fichier** : la programmation, le délestage, le solaire, les mesures, le véhicule, le voyant, le texte de l’écran, les options de réveil et votre limite de courant. **Pas dans le fichier** : les mots de passe, le jeton, le réseau, le broker MQTT, les badges, les pages ouvertes sans mot de passe, les réglages du contrôleur, le total d’énergie et l’historique. Gardez tout de même ce fichier pour vous : il décrit votre installation.

**Pour enregistrer**, appuyez sur **Télécharger les réglages**.

**Pour restaurer** :

1. Sur une carte neuve, faites d’abord [la première configuration](#première-configuration), avec le même courant maximal, les mêmes phases et la même tension. Si vous avez changé la tension, redémarrez Nova. Si vous utilisez MQTT, réglez aussi le broker.
2. Choisissez **Arrêt** sur l’écran **Charge**.
3. Dans **Réglages** > **Firmware**, choisissez le fichier. Rien n’est encore changé : la page liste ce qui va changer, par exemple `power_limit_w: 9000 → 6000`. Si rien ne diffère, elle le dit et il n’y a pas de bouton **Restaurer**.
4. Lisez la liste, surtout le délestage et les mesures, puis appuyez sur **Restaurer**. Restez sur la page jusqu’à ce qu’elle dise que les réglages sont restaurés.
5. Si votre compteur envoie ses valeurs par HTTP, créez un jeton dans **Réglages** > **Accès** et donnez-le à l’appareil qui les envoie. Regardez **Réglages** > **Mesures** : les valeurs doivent arriver et être justes. Si vous utilisez une [limite de puissance reçue](home-meter.md#limite-de-puissance-reçue), envoyez-la de nouveau : d’ici là, seule votre propre limite s’applique. **Limite de puissance appliquée**, dans **Délestage**, l’affiche.
6. Choisissez de nouveau le mode sur l’écran **Charge**.

**Si la restauration s’arrête en route**, la page dit à quel réglage. Ce qui a été envoyé avant est gardé, et le reste est comme avant. Vérifiez que la borne est toujours en **Arrêt**, corrigez ce que dit le message, puis choisissez de nouveau le fichier : seul ce qui manque est envoyé.

## Repartir de zéro

Si vous connaissez le mot de passe, **Réinitialiser la borne**, sur la page **Firmware** sous **Redémarrage et réinitialisation**, efface tous les réglages, mots de passe, badges, totaux d’énergie et l’[historique](user-guide.md#historique). On vous demande le mot de passe et de saisir `factory-reset`. Les langues ajoutées restent. Refaites ensuite [la première configuration](#première-configuration). Si l’écran **Charge** indique ensuite une pause, appuyez sur **Reprendre**.

## Mot de passe installateur perdu

La page ne permet ni de le relire ni de le changer, et les pages ouvertes n’y changent rien : **Accès** demande toujours le mot de passe. Il faut effacer la borne avec [le bouton de sa carte Wi-Fi](#le-bouton-de-la-carte-wi-fi), puis refaire [la première configuration](#première-configuration). Tous les réglages sont perdus.

Ce bouton sert aussi si Nova indique que les identifiants installateur sont illisibles. Mais si Nova affiche aussi **Stockage en lecture seule**, n’ouvrez pas la borne pour lui : il ne peut rien effacer. Dans ce cas, ou si le bouton ne marche pas, il faut brancher la carte Wi-Fi à un ordinateur en USB, l’effacer, puis [réinstaller Nova](install-usb.md).

## Le bouton de la carte Wi-Fi

La carte Wi-Fi a son propre petit bouton, souvent marqué `BOOT` ou `GPIO0`. Ce n’est pas le bouton en façade de la borne.

> **Danger : tension du secteur.** Ce bouton est à l’intérieur de la borne, qu’il faut ouvrir : laissez faire un électricien qualifié. Il ne marche que si la borne est sous tension : des pièces dangereuses sont alors à portée de main.

Le voyant couleur de la carte clignote pour vous guider. Si [Nova écrit sur l’écran de la borne](user-guide.md#lécran-de-la-borne), il vous dit aussi quoi faire.

### Allumer le Wi-Fi propre à la borne

Par exemple, vous avez changé de box et la borne n’est plus sur votre réseau.

1. Tenez le bouton environ 3 secondes : le voyant fait **un éclat** toutes les 2 secondes.
2. Relâchez-le. Le réseau `nova-` apparaît en quelques secondes et reste 5 minutes. Le Wi-Fi de la maison peut se couper un instant.
3. Rejoignez-le, ouvrez `http://192.168.4.1`, puis **Réglages** > **Réseau**.

Rien n’est effacé et les mots de passe restent les mêmes. Pendant ces 5 minutes, toute personne proche qui connaît le mot de passe de ce Wi-Fi peut utiliser les [pages ouvertes](#choisir-les-pages-qui-demandent-le-mot-de-passe).

### Tout effacer

Cela efface définitivement tous les réglages, mots de passe, badges, totaux d’énergie et l’historique. La borne ne demande pas son mot de passe. Cela marche aussi sur une carte sortie de la borne, alimentée sans son contrôleur.

1. Débranchez la voiture.
2. Tenez le bouton environ 12 secondes, jusqu’à ce que le voyant fasse **deux éclats** toutes les 2 secondes, puis relâchez-le. Rien n’est encore effacé.
3. Le voyant fait **trois éclats**. Dans les 10 secondes, tenez de nouveau le bouton 3 secondes, puis relâchez-le. Pour annuler, ne faites rien.
4. Ne touchez plus au bouton jusqu’au redémarrage de la borne.
5. Refaites **tout de suite** [la première configuration](#première-configuration) : d’ici là, le Wi-Fi de la borne a son mot de passe d’usine, `openevse`, et toute personne proche peut choisir le mot de passe installateur.
6. Si l’écran **Charge** indique ensuite une pause, appuyez sur **Reprendre** avant la première charge.

Si la borne n’a pas redémarré au bout de 2 minutes, coupez puis remettez son alimentation au disjoncteur. Si elle demande alors la première configuration, elle a été effacée. Sinon, elle a refusé : une voiture était branchée, un défaut était affiché, une mise à jour était en cours, le stockage était en lecture seule ou le contrôleur de la borne ne répondait pas. Elle peut alors être en mode **Arrêt** : choisissez de nouveau le mode, puis recommencez sans voiture. Si elle refuse encore, il ne reste que la méthode par USB ci-dessus.

## En cas de problème

| Ce que vous voyez | Cause probable | Que faire |
|---|---|---|
| Le réseau Wi-Fi `nova-` est revenu | La borne ne joint plus le Wi-Fi de la maison depuis plus d’une minute | Vérifiez la box. Pour changer de réseau, rejoignez `nova-`, ouvrez `http://192.168.4.1`, puis **Réglages** > **Réseau** |
| La borne n’est pas sur votre réseau et `nova-` n’apparaît pas | La borne est sur un autre réseau, ou reste introuvable | Allumez son propre Wi-Fi avec [le bouton de la carte Wi-Fi](#allumer-le-wi-fi-propre-à-la-borne) |
| Seulement une erreur `origin_rejected` | Vous utilisez un nom que Nova ne connaît pas | Ouvrez Nova avec son adresse IP, ajoutez le nom dans **Réglages** > **Réseau** > **Noms d’hôte supplémentaires**, puis redémarrez |
| **Réglages installateur illisibles** | Les réglages enregistrés sont abîmés | Réglez de nouveau le courant maximal du circuit |

Pour les problèmes du quotidien, voyez le [guide de dépannage](troubleshooting.md).

## Les réglages

![L’écran Réglages](../images/fr/settings.png)

| Sur l’écran Réglages | Ce qu’on y trouve | Demande le mot de passe |
|---|---|---|
| **État de la borne** | énergie totale, température, [santé de la borne](troubleshooting.md#la-santé-de-la-borne), réseau, versions, avertissements | non |
| **Préférences** (sur l’écran même) | **Langue** ([en ajouter ou en enlever une](user-guide.md#choisir-sa-langue)) et **Thème** : **Automatique**, **Clair** ou **Sombre** | non |
| **Charge** > **Programmation** | [charger aux heures que vous choisissez](scheduled-charging.md) | non, au départ |
| **Charge** > **Solaire** | [charger avec le surplus solaire](solar-charging.md) | oui, au départ |
| **Charge** > **Délestage** | [protéger le disjoncteur général](load-shedding.md) | oui, au départ |
| **Charge** > **Véhicule** | [la batterie et l’autonomie de la voiture](vehicle.md) | oui, au départ |
| **Connexions** > **Réseau** | Wi-Fi de la maison, mot de passe du point d’accès, nom de la borne (**Nom d’hôte**), **Serveur de temps** ; **Noms d’hôte supplémentaires** | oui, au départ ; toujours pour les noms supplémentaires |
| **Connexions** > **MQTT** et **Mesures** | [le compteur de la maison](home-meter.md) | oui, au départ |
| **Borne** > **Installation électrique** | [les trois courants maximaux, niveau de tension, détection du câble](charger-settings.md), **Nombre de phases**, **Tension par phase** (230 V en Europe, 240 V aux États-Unis) | toujours |
| **Borne** > **Sécurité** | [les contrôles de sécurité de la borne et les compteurs de défauts](charger-settings.md#sécurité) | toujours |
| **Borne** > **Compteur d’énergie** | énergie totale ; **Importer le total du contrôleur** reprend ce que la borne avait compté avant ; **Remettre le compteur à zéro** l’efface pour de bon ; [calibrage du courant](charger-settings.md#calibrage-du-courant) | oui, au départ |
| **Borne** > **Voyant et écran** | [la luminosité du voyant de la borne](user-guide.md#le-voyant-de-la-borne) et son repos, [le texte de l’écran](user-guide.md#lécran-de-la-borne) et [son type](charger-settings.md#type-décran) | oui, au départ |
| **Borne** > **Firmware** | versions, [mise à jour](#mettre-à-jour-le-firmware), [redémarrer le contrôleur](charger-settings.md#redémarrer-le-contrôleur), **Redémarrer Nova**, **Réinitialiser la borne**, [fichier des réglages](#enregistrer-et-restaurer-les-réglages) (demande toujours le mot de passe) | oui, au départ |
| **Borne** > **Accès** | mot de passe installateur, [les pages qui le demandent](#choisir-les-pages-qui-demandent-le-mot-de-passe) | toujours |

La tension, les noms et le serveur de temps prennent effet après un redémarrage : **Redémarrer Nova** est sur la même page.

**Développeur** n’est pas nécessaire pour utiliser la borne. Le mot de passe demandé est le [mot de passe installateur](#le-mot-de-passe-installateur).
