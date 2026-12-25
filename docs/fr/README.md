[English](../en/README.md)

# OpenEVSE Nova : documentation d’utilisation

Nova est un nouveau logiciel pour la partie Wi-Fi d’une borne de recharge OpenEVSE. Il donne à la borne une page web, sur votre téléphone ou votre ordinateur, pour suivre et piloter la charge. La partie de la borne qui assure la sécurité électrique ne change pas.

> **Avant de vous y fier**
>
> - Nova est au début de son développement et **pas encore validé avec une vraie voiture**. Ne comptez pas sur lui pour vos recharges de tous les jours.
> - L’installation électrique doit être faite par un électricien qualifié.
> - Le **courant maximal** réglé dans Nova doit correspondre au circuit qui alimente la borne. Une valeur trop haute peut faire chauffer les câbles.
> - Toute personne connectée à votre Wi-Fi peut ouvrir Nova et lancer ou arrêter la charge. Les réglages demandent un mot de passe.

## Par où commencer ?

- **Vous utilisez la borne** : commencez par [Retrouver la borne](user-guide.md#retrouver-la-borne).
- **Vous installez la borne** : suivez le [guide d’installation](installation.md).
- **Quelque chose ne marche pas** : voyez [En cas de problème](user-guide.md#en-cas-de-problème).

Cette documentation commence une fois Nova installé sur la borne. Elle n’explique pas comment l’installer.

## Les guides

- [Guide d’utilisation](user-guide.md) : l’usage quotidien.
- [Guide d’installation](installation.md) : première configuration, mot de passe installateur, mises à jour et remise à zéro.
- [Délestage](load-shedding.md) : ralentir la charge quand la maison consomme beaucoup, pour éviter que le disjoncteur général ne saute.
- [Charge solaire](solar-charging.md) : charger la voiture avec l’électricité solaire que la maison n’utilise pas.
- [Charge programmée](scheduled-charging.md) : charger aux heures de votre choix, et tout de suite avec Boost.
- [Envoyer les mesures du compteur à Nova](home-meter.md) : à faire avant le délestage ou la charge solaire.
- [Adresse sécurisée et application sur le téléphone](https-access.md) : ouvrir Nova en `https://` et l’installer sur votre téléphone.
