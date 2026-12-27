[English](../en/installation.md) · [Tous les guides](README.md)

# Configurer et entretenir la borne

Ce guide commence une fois Nova installé. [Première configuration](#première-configuration) · [Mise à jour](#mettre-à-jour-le-firmware) · [Mot de passe perdu](#mot-de-passe-installateur-perdu)

> L’installation électrique est faite par un électricien qualifié. Le **courant maximal** réglé dans Nova doit correspondre au circuit : trop haut, il peut faire chauffer les câbles.

## Première configuration

Il vous faut la borne sous tension, un téléphone ou un ordinateur, et le nom et le mot de passe du Wi-Fi de la maison.

1. Dans la liste des réseaux Wi-Fi de votre téléphone, choisissez le réseau nommé `nova-` suivi de six caractères, par exemple `nova-a1b2c3`. Son mot de passe est `openevse`. C’est le Wi-Fi propre à la borne, appelé **point d’accès**.
2. Une page s’ouvre souvent toute seule. Appuyez sur **Ouvrir dans le navigateur** ou **Continuer ici**. Si rien ne s’ouvre, tapez `http://192.168.4.1` dans votre navigateur.
3. Appuyez sur **Commencer la configuration**.
4. **Créer le mot de passe installateur** : de 6 à 32 caractères, sans accents. Notez-le : [un mot de passe perdu se récupère difficilement](#mot-de-passe-installateur-perdu).
5. **Mot de passe du point d’accès** : pour remplacer `openevse`, saisissez votre mot de passe d’au moins 8 caractères et appuyez sur **Confirmer le changement de mot de passe**. Ou appuyez sur **Passer cette étape**.
6. **Maximum installateur** : saisissez le **Courant maximal (A)** que le circuit permet, par exemple `16`. Choisissez **Monophasé** ou **Triphasé** sous **Nombre de phases**. En cas de doute, demandez à l’électricien. Cochez **Je confirme la mise en service.** puis appuyez sur **Enregistrer**.

   Si une voiture est branchée, la charge peut démarrer environ 60 secondes plus tard.

7. **Connecter Nova au Wi-Fi** : appuyez sur **Rechercher des réseaux**, choisissez le réseau de la maison, saisissez son mot de passe et appuyez sur **Connecter**. Pour utiliser la borne sans le Wi-Fi de la maison, appuyez sur **Passer cette étape** : vous y accédez alors seulement par son propre Wi-Fi.
8. Notez les deux adresses affichées. Puis appuyez sur **Terminer : couper le réseau d’installation et ouvrir Nova sur mon réseau**.
9. Si la page ne revient pas toute seule, reconnectez votre téléphone au Wi-Fi de la maison et ouvrez l’une des deux adresses.

![L’étape où l’on saisit le courant maximal et le nombre de phases](../images/fr/setup.png)

## Le mot de passe installateur

Il protège les réglages. Saisissez-le et appuyez sur **Déverrouiller**. Recharger la page vous laisse déverrouillé ; un nouvel onglet le redemande. Les pages se verrouillent toutes seules après 10 minutes sans usage, et dans tous les cas au bout d’une heure. Touchez le cadenas en haut de la page (**Verrouiller**) quand vous avez fini, surtout sur un appareil partagé. Après 5 mots de passe faux, il faut attendre, de plus en plus longtemps.

## La page Installateur

Ouvrez **Réglages** > **Installateur** :

- **Maximum installateur** : courant maximal et nombre de phases.
- **Réglages système** : la **Tension par phase** (230 V en Europe, 240 V aux États-Unis), le nom de la borne (**Nom d’hôte**), les **Noms d’hôte supplémentaires** et le **Serveur de temps**. Ils prennent effet après un redémarrage.
- **Compteur d’énergie** : **Importer le total du contrôleur** reprend le total que la borne avait compté avant. **Remettre le compteur à zéro** l’efface pour de bon.
- **Point d’accès et redémarrage** : changer le mot de passe du point d’accès, **Redémarrer Nova** ou **Réinitialiser la borne**.
- **Mise à jour du firmware** et **Modifier le mot de passe**.

## Mettre à jour le firmware

Le firmware, c’est Nova lui-même. Il vous faut le nouveau fichier, terminé par `.bin`, prévu pour votre borne. **N’installez que des fichiers Nova.** Un autre firmware peut ignorer le courant maximal réglé.

1. Si la voiture charge, appuyez sur **Mettre en pause**.
2. Ouvrez **Réglages** > **Installateur**, déverrouillez, puis appuyez sur **Mise à jour du firmware**.
3. Choisissez le fichier sous **Image du firmware**, et saisissez le mot de passe installateur.
4. Appuyez sur **Vérifier l’installation**, puis sur **Installer le firmware**.
5. Attendez que Nova redémarre. Ne coupez pas le courant.

Vos réglages sont conservés. Si la nouvelle version ne démarre pas correctement, la borne revient à la précédente et affiche **Mise à jour échouée. Version précédente en service.**

Si le fichier n’est pas un firmware Nova, Nova vous demande de confirmer. Débranchez d’abord la voiture. Les réglages de Nova sont alors perdus.

## Revenir à un firmware plus ancien

Si une [limite pour cette charge](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie) est réglée, choisissez d’abord le mode **Arrêt**, appuyez sur **Enlever la limite**, attendez 30 secondes et vérifiez qu’aucune alerte **Réglages non enregistrés** n’est affichée.

Si vous avez utilisé la [charge programmée](scheduled-charging.md), choisissez d’abord le mode **Arrêt**, ouvrez **Réglages** > **Programmation**, appuyez sur **Effacer la programmation**, attendez une minute et vérifiez qu’aucune alerte **Réglages non enregistrés** n’est affichée.

Ces étapes évitent une reprise au retrait de la limite. Si l’ancienne version ne reconnaît pas la limite ou la programmation encore enregistrée, elle peut démarrer en **Arrêt** à 6 A et signaler des réglages perdus. Après installation, vérifiez votre limite et choisissez à nouveau votre mode.

Si vous avez utilisé la [charge solaire](solar-charging.md), faites ceci **avant** d’installer une version plus ancienne, dans cet ordre :

1. Choisissez le mode **Normal**.
2. Dans **Réglages** > **Solaire**, remettez les autres réglages : **Puissance envoyée au réseau**, **Batterie de la maison** sur **Aucune**, **Puissance réseau acceptée** à 0, **Continuer quand le soleil baisse** à 300. Appuyez sur **Enregistrer**.
3. Décochez **Activer la charge solaire** et **Enregistrer**.
4. Dans **Réglages** > **Mesures**, videz les topics de **Puissance de la batterie** et de **Puissance solaire pour la voiture**, puis **Enregistrer**.

Si vous sautez les étapes 1 à 3, une version plus ancienne installée par le Wi-Fi ne fonctionne pas : pas de charge, et les limites et les mises à jour sont refusées, jusqu’à ce qu’un redémarrage ramène la version plus récente. Si le mode était resté **Solaire**, il devient **Arrêt**, avec une limite de 6 A. Une version plus ancienne installée par USB permet à l’installateur d’enregistrer à nouveau les limites.

Si vous sautez l’étape 4, la version plus ancienne perd tous vos réglages MQTT et vos topics, ceux du délestage aussi.

## Repartir de zéro

Si vous connaissez le mot de passe, **Réinitialiser la borne** efface tous les réglages, mots de passe et totaux d’énergie. On vous demande le mot de passe et de saisir `factory-reset`. Refaites ensuite [la première configuration](#première-configuration).

## Mot de passe installateur perdu

La page ne permet ni de le relire ni de le réinitialiser. Il faut brancher la partie Wi-Fi de la borne à un ordinateur en USB, l’effacer, puis réinstaller Nova. Tous les réglages sont perdus. C’est aussi le cas si Nova indique que les identifiants installateur sont illisibles.

## En cas de problème

| Ce que vous voyez | Cause probable | Que faire |
|---|---|---|
| Le réseau Wi-Fi `nova-` est revenu | La borne ne joint plus le Wi-Fi de la maison depuis plus d’une minute | Vérifiez la box. Pour changer de réseau, rejoignez `nova-`, ouvrez `http://192.168.4.1`, puis **Réglages** > **Wi-Fi** |
| Seulement une erreur `origin_rejected` | Vous utilisez un nom que Nova ne connaît pas | Ouvrez Nova avec son adresse IP, ajoutez le nom dans **Noms d’hôte supplémentaires**, puis redémarrez |
| **Réglages installateur illisibles** | Les réglages enregistrés sont abîmés | Réglez de nouveau le maximum installateur |

Pour les problèmes du quotidien, voyez le [guide de dépannage](troubleshooting.md).

## Les réglages

![L’écran Réglages](../images/fr/settings.png)

| Sur l’écran Réglages | Ce qu’on y trouve | Mot de passe |
|---|---|---|
| **État de la borne** | énergie totale, température, [santé de la borne](troubleshooting.md#la-santé-de-la-borne), réseau, versions, avertissements | non |
| **Préférences** (sur l’écran même) | **Langue** et **Thème** : **Automatique**, **Clair** ou **Sombre** | non |
| **Programmation** | [charger aux heures que vous choisissez](scheduled-charging.md) | non |
| **Wi-Fi** | le réseau utilisé ; en changer | pour changer |
| **Installateur** | [les réglages principaux de la borne et les mises à jour](installation.md#la-page-installateur) | oui |
| **MQTT** et **Mesures** | [le compteur de la maison](home-meter.md) | oui |
| **Délestage** | [protéger le disjoncteur général](load-shedding.md) | oui |
| **Solaire** | [charger avec le surplus solaire](solar-charging.md) | oui |

**Développeur** n’est pas nécessaire pour utiliser la borne. Le mot de passe demandé est le [mot de passe installateur](installation.md#le-mot-de-passe-installateur).
