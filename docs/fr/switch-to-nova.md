[English](../en/switch-to-nova.md) · [Tous les guides](README.md)

# Passer à Nova

Votre borne OpenEVSE a déjà une page web ? Vous pouvez y installer Nova depuis votre navigateur. Rien à ouvrir, rien à démonter, et vous pouvez [revenir en arrière](#revenir-au-firmware-dorigine).

**Vos réglages actuels ne sont pas repris.** Notez-les avant de commencer.

[Ma borne convient-elle ?](#ma-borne-convient-elle-) · [Ce qui change](#ce-qui-change) · [Installer Nova](#installer-nova) · [Revenir en arrière](#revenir-au-firmware-dorigine) · [Par USB](#installer-nova-par-usb)

## Ma borne convient-elle ?

Ouvrez la page actuelle de la borne, puis **Settings** > **Firmware**. Regardez deux lignes :

| Ligne | Il faut |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` ou `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 ou plus récent** |

Selon la version, les noms peuvent être un peu différents.

- **Autre nom sur la première ligne ?** Nova ne convient pas. C’est le cas des bornes avec un grand écran tactile en couleur ou une prise réseau (Ethernet).
- **Numéro plus petit sur la seconde ?** Faites d’abord mettre à jour le contrôleur de la borne. [Voici pourquoi](installation.md#avant-dinstaller-nova).

## Ce qui change

Vous retrouvez l’essentiel, parfois sous un autre nom :

| Avant | Dans Nova |
|---|---|
| Mode Eco, Solar Divert | [Mode **Solaire**](solar-charging.md) |
| Current Shaper | [**Délestage**](load-shedding.md) |
| Charge Manager, règles horaires | [Mode **Programmé**](scheduled-charging.md) |
| Limite de charge | [Limite en durée, énergie, batterie ou autonomie](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie) |
| Badges RFID | [Badges](badges.md), à enregistrer de nouveau |
| Intégration OpenEVSE de Home Assistant | [Découverte par MQTT](home-assistant.md), avec une carte dédiée |

**Nova ne propose pas** l’OCPP, Emoncms, la connexion directe à un compte Tesla, le partage du courant entre plusieurs bornes, ni le HTTPS intégré. Si l’un d’eux vous est indispensable, gardez le firmware d’origine.

**Vos automatisations sont à refaire.** L’ancienne intégration Home Assistant, les anciens topics MQTT et l’ancienne API ne fonctionnent pas avec Nova.

## Installer Nova

### 1. Notez vos réglages

Des captures d’écran suffisent :

- le courant maximal, et si la borne est en monophasé ou en triphasé ;
- le nom et le mot de passe de votre Wi-Fi ;
- l’adresse et l’identifiant de votre broker MQTT, et les topics du compteur ;
- vos horaires de charge.

L’historique des charges ne sera pas repris. Téléchargez-le d’abord si vous y tenez.

### 2. Téléchargez Nova

Sur la [page des versions de Nova](https://github.com/KipK/openevse-nova/releases), prenez le fichier en `.bin` **sans** `usb` dans son nom. Le même convient à toutes les bornes compatibles.

### 3. Installez-le

1. **Débranchez la voiture.**
2. Sur la page actuelle de la borne, ouvrez **Settings** > **Firmware**.
3. Sous **Firmware update**, choisissez le fichier, puis appuyez sur **Install firmware**.
4. Attendez deux minutes **sans couper le courant**. L’ancienne page ne répond plus : c’est normal.

### 4. Configurez la borne

Un nouveau réseau Wi-Fi apparaît, `nova-` suivi de six caractères. Son mot de passe est `openevse`. Rejoignez-le et suivez la [première configuration](installation.md#première-configuration).

> **Réglez bien le courant maximal du circuit**, celui que vous avez noté. En cas de doute, demandez à votre électricien.

Remettez ensuite ce que vous utilisiez : [compteur](home-meter.md), [délestage](load-shedding.md#réglage-rapide), [solaire](solar-charging.md#réglage-rapide), [programmation](scheduled-charging.md), [badges](badges.md#ajouter-un-badge).

Pour garder votre total d’énergie, ouvrez **Réglages** > **Compteur d’énergie** et appuyez sur **Importer le total du contrôleur**.

### 5. Essayez

Branchez la voiture et lancez une charge. Vérifiez sur l’écran **Charge** que le **Maximum autorisé** est bien celui attendu.

### Le réseau `nova-` n’apparaît pas ?

| Ce que vous voyez | Ce qui s’est passé | Que faire |
|---|---|---|
| L’ancienne page répond toujours | Le fichier n’a pas été installé | Vérifiez le fichier et recommencez |
| Un réseau `OpenEVSE_` est revenu | Nova n’a pas démarré, la borne a remis l’ancien firmware | Rejoignez ce réseau, mot de passe `openevse`, et remettez vos réglages. Vous pouvez ensuite réessayer |
| Rien du tout après 5 minutes | La borne n’a peut-être pas redémarré | Coupez son disjoncteur une minute, puis remettez-le. Si rien ne revient, il reste [l’USB](#installer-nova-par-usb) |

## Revenir au firmware d’origine

Les réglages de Nova sont perdus : [enregistrez-les dans un fichier](installation.md#enregistrer-et-restaurer-les-réglages) si vous pensez revenir.

1. Téléchargez le firmware d’origine sur [sa page des versions](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Prenez celui que vous aviez : `openevse_wifi_v1.bin`, ou `openevse_wifi_v1_16mb.bin`.
2. **Débranchez la voiture.** Nova refuse l’installation tant qu’elle est branchée.
3. Dans Nova, ouvrez **Réglages** > **Firmware** et choisissez ce fichier.
4. Appuyez sur **Vérifier l’installation**. Nova vous prévient que ce firmware vient d’un autre projet : confirmez.
5. Attendez le réseau `OpenEVSE_`, mot de passe `openevse`, et refaites la configuration.

Le firmware d’origine a ses propres protections et ses propres limites : vérifiez le courant maximal avant de charger.

## Installer Nova par USB

Utile seulement pour une carte neuve, ou si la borne ne répond plus.

> **Danger : tension du secteur.** La carte Wi-Fi est à l’intérieur de la borne. Un électricien qualifié doit couper le disjoncteur, puis sortir la carte **avant** de la brancher à un ordinateur.

Il faut un adaptateur USB-série en **3,3 V** et l’outil [esptool](https://github.com/espressif/esptool).

**1. Regardez quelle carte vous avez.** Elle a 4 Mo ou 16 Mo de mémoire :

```bash
esptool flash_id
```

Lisez la ligne **Detected flash size**.

**2. Prenez le fichier correspondant** sur la [page des versions de Nova](https://github.com/KipK/openevse-nova/releases) :

| Detected flash size | Fichier dont le nom finit par |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Installez-le.** Remplacez le nom du fichier par le vôtre :

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Tout ce qui est sur la carte est effacé**, réglages compris. Remontez la carte, remettez le courant, puis faites la [première configuration](installation.md#première-configuration).

**Vous avez mis le fichier 4 Mo sur une carte de 16 Mo ?** Nova fonctionne, mais garde trois langues ajoutées au lieu de toutes. Seule une nouvelle installation par USB change cela : une mise à jour depuis la page ne change jamais le partage de la mémoire. Le fichier 16 Mo ne tient pas sur une carte de 4 Mo : esptool le refuse.
