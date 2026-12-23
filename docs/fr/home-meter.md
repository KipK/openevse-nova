[English](../en/home-meter.md) · [Tous les guides](README.md)

# Envoyer les mesures du compteur à Nova

Nova ne mesure pas votre maison : c’est votre compteur électrique qui le fait. Nova reçoit ses valeurs par votre réseau avec **MQTT**, un moyen courant pour les appareils d’une maison de s’échanger des valeurs. Cette page s’adresse à la personne qui installe votre domotique. Elle sert au [délestage](load-shedding.md). Elle rend aussi les chiffres d’énergie plus justes.

> Les exemples ci-dessous ne sont **pas encore testés sur du vrai matériel**. Prenez-les comme un point de départ et vérifiez les valeurs.

Quatre mots :

- **domotique** : le système qui relie les appareils d’une maison, comme Home Assistant ;
- **broker** : le programme de votre réseau qui transmet les messages, souvent inclus dans la domotique ;
- **topic** : le nom sous lequel une valeur est envoyée, par exemple `nova/meter/grid_power` ;
- **retenu** : un message que le broker garde et renvoie à chaque appareil qui se connecte.

Réglez dans cet ordre : **MQTT**, puis **Mesures**, puis **Délestage**. Ces trois pages sont dans **Réglages** et demandent le mot de passe installateur.

## Se connecter au broker

1. Ouvrez **Réglages** > **MQTT** et cochez **Activer MQTT**.
2. Saisissez l’**Hôte du broker (adresse IP ou nom DNS, pas .local)**, par exemple `192.168.1.10`, et le **Port du broker** (`1883` dans la plupart des cas). Avec le module complémentaire Mosquitto, l’hôte est l’adresse de Home Assistant.
3. Remplissez **Utilisateur** et **Mot de passe** si le broker les demande.
4. Laissez les autres champs tels quels et appuyez sur **Enregistrer**.

**Connexion** doit afficher `Connecté`. Si **Dernière erreur** indique `La réponse du broker est illisible.`, choisissez **MQTT 3.1.1** dans **Protocole**. La connexion n’est pas chiffrée : gardez-la dans votre réseau domestique.

## Ce qu’il faut envoyer

**Un seul nombre par topic** : `1240` ou `230.5`. Sans unité, sans texte, sans JSON, avec un point et non une virgule. Tout le reste est signalé comme une erreur.

| Ligne de **Mesures** | Valeur |
|---|---|
| **Puissance réseau** | puissance de toute la maison, voiture comprise, en W ou VA. Positive quand vous prenez du courant au réseau, négative quand vous en renvoyez |
| **Courant réseau L1** (en monophasé : **Courant de la phase où est branchée la borne**) | ampères sur cette phase, voiture comprise |
| **Courant réseau L2**, **Courant réseau L3** | en triphasé seulement |
| **Tension** (facultative) | volts, voir [Tension](#tension) |
| **Limite de puissance reçue** (facultative) | voir [Limite de puissance reçue](#limite-de-puissance-reçue) |

Une limite de puissance a besoin de **Puissance réseau**. Une limite de courant a besoin du courant de chaque phase utilisée par la borne. Laissez les autres lignes vides.

**Des watts, pas des kilowatts.** Pour 1,24 kW, envoyez `1240`. Si vous envoyez `1.24`, le délestage ne ralentit jamais la charge.

**W ou VA.** Certains compteurs, comme le Linky, donnent des VA. Envoyez la valeur telle quelle : Nova compte 1 VA pour 1 W.

**Envoyez à intervalle fixe**, même quand la valeur ne change pas, par exemple toutes les 30 secondes. Sinon Nova croit que le compteur est arrêté.

**N’utilisez jamais une minuterie qui renvoie la dernière valeur.** Un compteur en panne semblerait fonctionner, et Nova continuerait à charger sur d’anciens chiffres.

## Choisir les mesures

1. Ouvrez **Réglages** > **Mesures**.
2. Dans chaque ligne utile, saisissez le topic dans **Topic MQTT**, exactement comme il est envoyé. Certaines lignes sont sous **Autres mesures**.
3. Appuyez sur **Enregistrer**. Nova oublie les valeurs et en attend de nouvelles. Si le délestage est activé, la charge se met en pause ou passe à 6 A en attendant.

Chaque ligne affiche ensuite la dernière valeur et son âge, par exemple `La maison consomme 1 240 W du réseau`. Vérifiez : allumez une bouilloire, la puissance doit monter d’environ 2 000 W. Si le sens est inversé, changez le signe là où la valeur est envoyée.

## Automatisation Home Assistant

Home Assistant n’envoie rien tout seul : il lui faut une automatisation. Celle-ci convient à un Linky lu par un ZLinky via zigbee2mqtt. Elle s’exécute à chaque message du compteur, et seulement à ce moment.

Remplacez `zigbee2mqtt/zlinky` par le topic de votre appareil, et vérifiez le nom des valeurs sur sa page dans zigbee2mqtt :

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Signe et unité** : ne changez `factor` que pour la puissance réseau, jamais pour la tension ou le courant. Mettez `-1000` pour des kW en sens inversé.
- **Linky triphasé en mode standard** : `apparent_power` ne donne que la phase 1. Remplacez-le par `total_apparent_power`, sinon le délestage ne verra qu’environ un tiers de ce que la maison consomme.
- **Panneaux solaires** : la puissance apparente d’un Linky ne montre que ce que vous prenez. Envoyez plutôt l’importation moins l’exportation.
- **Gardez `retain: false`**, et laissez l’option `retain` de l’appareil désactivée dans zigbee2mqtt.
- **Anciennes valeurs** : avec l’option `cache_state` de zigbee2mqtt (activée par défaut), chaque message répète toutes les valeurs. Si l’une cesse d’évoluer alors que les autres continuent, Nova ne peut pas le voir.
- **Vos propres capteurs** : mettez [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) et utilisez un déclencheur `state`, pour qu’une valeur identique soit renvoyée.

## Compteurs qui envoient eux-mêmes

Un compteur qui envoie de simples nombres en MQTT n’a pas besoin de domotique : saisissez son topic dans Nova. Exemple pour un Shelly Gen1 : `shellies/<id>/emeter/0/power`.

zigbee2mqtt peut aussi envoyer chaque valeur sur son propre topic. Dans son fichier `configuration.yaml` :

```yaml
advanced:
  output: attribute_and_json
```

Utilisez alors des topics comme `zigbee2mqtt/zlinky/apparent_power` (en triphasé, mode standard : `total_apparent_power`) ou `zigbee2mqtt/zlinky/rms_current`. Un ZLinky ne lit certaines valeurs que toutes les 600 secondes tant que vous ne changez pas son `measurement_poll_interval` : vérifiez que chaque valeur utilisée arrive environ toutes les 30 secondes. N’utilisez pas `attribute` seul : Home Assistant cesserait de se mettre à jour. Ce réglage concerne tous vos appareils Zigbee et double à peu près leurs messages. Gardez des topics courts (52 caractères au plus) : renommez l’appareil si besoin.

## Tension

Facultative. Elle rend les chiffres d’énergie plus justes, et le délestage s’en sert pour convertir votre limite de puissance en ampères. Sans elle, Nova utilise la **Tension par phase** des **Réglages système** de l’installateur.

Envoyez la tension d’**une phase à la borne** : environ 230 V en Europe, 240 V aux États-Unis. Pas les 400 V entre deux phases, ni les 120 V d’une prise américaine.

Une valeur fausse met votre disjoncteur général en danger. Avec une limite de 9000 et 3000 W consommés par la maison, en monophasé, 230 V laissent 26 A à la voiture. Si le topic envoie `120`, Nova autorise jusqu’à 50 A.

Nova garde la dernière tension reçue, même si le compteur s’arrête.

## Limite de puissance reçue

Facultative. Votre domotique peut baisser la limite du délestage, par exemple aux heures pleines. Saisissez dans **Limite de puissance reçue** le **topic** qu’elle utilise, pas un nombre.

- Nova utilise la plus basse entre cette valeur et votre limite. Elle ne peut jamais la relever. `0` met la charge en pause.
- **Envoyez-la en message retenu.** Nova l’oublie à chaque redémarrage et à chaque enregistrement de **MQTT** ou de **Mesures**, et récupère aussitôt un message retenu.
- Elle n’expire jamais : pour revenir à la normale, envoyez votre limite habituelle.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Sous **Ce que Nova voit**, dans **Délestage**, la **Limite de puissance appliquée** affiche alors `4 000 W`.

## Valeurs en retard

Certains compteurs envoient les ampères après les watts, ce qui ralentit ou met en pause la charge sans raison. Pour vérifier, pendant que la voiture ne charge pas :

1. Observez la puissance et le courant dans **Mesures**.
2. Allumez une bouilloire, puis éteignez-la une minute plus tard.
3. Les ampères multipliés par environ 230 doivent bouger en même temps que les watts (en triphasé, additionnez les trois).

Si les ampères traînent, laissez **Limite de courant par phase (A)** vide et n’utilisez que la limite de puissance. En triphasé, aucune phase n’est alors protégée séparément.

## Si les réglages sont perdus

Si Nova affiche **Réglages MQTT illisibles**, MQTT est coupé et les réglages sont perdus. Saisissez à nouveau **MQTT** et enregistrez, puis chaque topic dans **Mesures**. N’oubliez pas **Limite de puissance reçue** : sans elle, seule votre limite s’applique, et rien ne le signale.

## Pour aller plus loin

**Valeurs retenues.** Laissez **Utiliser les valeurs retenues** décoché. Un message retenu peut dater de plusieurs heures. Décoché, Nova l’ignore et le compte dans **Messages ignorés**. Coché, Nova l’affiche avec la mention `retenue, âge de la mesure inconnu` ; pour le délestage, il ne peut que baisser le courant. La **Limite de puissance reçue** est acceptée dans les deux cas.

**Topics.** Ni `+` ni `#`, pas de `/` au début ni à la fin, pas de `$` au début, chacun utilisé une seule fois. Ils ne doivent pas être sous le **Topic de base des valeurs publiées** de Nova (`nova/<identifiant de l’appareil>` sauf changement). Nova publie `online` ou `offline` sur `<base>/availability`.

**Essai sans compteur.** Avec `nova/meter/grid_current_l1` dans la ligne L1, ceci affiche `12,5 A` :

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Si le broker demande un mot de passe, ajoutez `-u <utilisateur> -P <mot de passe>` aux commandes d’essai.
