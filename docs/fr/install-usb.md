[English](../en/install-usb.md) · [Tous les guides](README.md)

# Installer Nova par USB

Pour une carte neuve, ou une borne qui ne répond plus. Si votre borne affiche sa page web, l’USB est inutile : [mettez-la à jour depuis la page](user-guide.md#mettre-nova-à-jour), ou [remplacez le firmware d’origine](switch-to-nova.md#installer-nova).

> **Danger : tension du secteur.** La carte Wi-Fi est à l’intérieur de la borne. Un électricien qualifié doit couper le disjoncteur, puis sortir la carte **avant** de la brancher à un ordinateur.

Cette page concerne la carte **OpenEVSE WiFi V1** : sans écran couleur ni prise réseau. Nova ne fonctionne pas sur les autres.

## Deux façons d’installer

| | Nouvelle installation | Mise à jour |
|---|---|---|
| Pour | Une carte neuve, un autre firmware, une carte qui ne démarre pas | Une carte qui a déjà Nova |
| Vos réglages | **Tous effacés**, Wi-Fi compris | Gardés |
| Fichier à prendre | Finit par `usb-4mb.bin` ou `usb-16mb.bin` | Celui sans `usb` dans son nom |

Dans le doute, essayez d’abord la mise à jour : elle n’efface aucun réglage. Si Nova ne démarre toujours pas, faites une nouvelle installation.

## Brancher la carte

Il faut un ordinateur et un adaptateur USB-série. **Réglez l’adaptateur sur 3,3 V.** La broche d’alimentation de la carte accepte aussi le 5 V, si votre adaptateur ne fournit que cela.

1. Reliez l’adaptateur à la carte : TX vers RX, RX vers TX, masse (GND) vers masse, et l’alimentation.
2. Mettez la carte en mode installation : **maintenez le bouton `GPIO0`**, appuyez sur `RESET` et relâchez-le, puis relâchez `GPIO0`.

Si l’ordinateur n’obtient pas de réponse, refaites l’étape 2. Elle peut être nécessaire avant chaque commande.

## Avec votre navigateur

Le plus simple, sans rien installer : ouvrez la **[page d’installation de Nova](https://kipk.github.io/openevse-nova/install/)** dans Chrome, Edge ou Opera, sur un ordinateur. Elle reconnaît la mémoire de la carte, prend les bons fichiers et propose les deux façons d’installer.

1. Cochez la case de sécurité, puis appuyez sur **Choisir le port et se connecter** et prenez le port de votre adaptateur.
2. Choisissez **Mettre à jour en gardant mes réglages** ou **Nouvelle installation**.
3. Attendez **Terminé** sans rien débrancher : environ quatre minutes au plus.

Pour vous reconnecter, remettez d’abord la carte en mode installation.

## Avec des commandes

### 1. Installer esptool

[esptool](https://github.com/espressif/esptool) est l’outil du fabricant de la puce. Prenez la version 5 ou plus récente :

- **Windows, Mac, Linux** : téléchargez-le sur la [page des versions d’esptool](https://github.com/espressif/esptool/releases), décompressez-le et ouvrez un terminal dans son dossier ;
- **ou avec Python** : `pip install esptool`.

Si vous l’avez téléchargé, tapez `.\esptool` au lieu de `esptool` sous Windows, et `./esptool` sous Mac et Linux.

### 2. Regarder la carte

```bash
esptool flash-id
```

Lisez la ligne **Detected flash size** : `4MB` ou `16MB`. Si esptool choisit le mauvais port, indiquez le vôtre : `esptool --port COM5 flash-id` sous Windows, `esptool --port /dev/ttyUSB0 flash-id` sous Linux.

### 3. Installer

Prenez le fichier sur la [page des versions de Nova](https://github.com/KipK/openevse-nova/releases) et remplacez son nom ci-dessous par le vôtre.

**Nouvelle installation : tout ce qui est sur la carte est effacé.**

Pour une carte de 4 Mo :

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Pour une carte de 16 Mo :

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Mise à jour : vos réglages sont gardés.** Les deux mêmes commandes pour toutes les cartes, dans cet ordre :

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

La première écrit Nova. La seconde demande à la carte de démarrer cette version, et non celle d’avant.

Vérifiez les adresses avant d’appuyer sur Entrée : un fichier au mauvais endroit empêche la carte de démarrer. Une nouvelle installation reste alors toujours possible.

## Remonter la carte

1. Débranchez l’adaptateur.
2. Disjoncteur toujours coupé, l’électricien remet la carte, referme la borne, puis remet le courant.
3. Après une nouvelle installation, faites la [première configuration](installation.md#première-configuration). Après une mise à jour, ouvrez Nova comme d’habitude.

## En cas de problème

| Ce que vous voyez | Que faire |
|---|---|
| `Failed to connect`, ou aucune réponse | Remettez la carte en mode installation. Vérifiez que TX et RX sont croisés |
| Le port est occupé ou introuvable | Fermez les autres programmes qui l’utilisent. Essayez un autre câble USB : certains ne servent qu’à l’alimentation |
| Le câble s’est débranché pendant l’écriture | Relancez la même installation. Rien n’est cassé pour de bon |
| Le fichier 16 Mo est refusé | La carte a 4 Mo : prenez le fichier `usb-4mb.bin` |
| Une carte de 16 Mo ne garde que trois langues ajoutées | Elle a reçu le fichier 4 Mo. Seule une nouvelle installation avec le fichier `usb-16mb.bin` change cela |
