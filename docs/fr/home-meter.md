[English](../en/home-meter.md) · [Tous les guides](README.md)

# Connecter le compteur à Nova

Ce guide s’adresse à la personne qui configure la domotique. Pour comprendre la recharge sans modifier les réglages, consultez [Délestage](load-shedding.md) ou [Charge solaire](solar-charging.md).

> Contrôlez les mesures avant d’activer le délestage ou la charge solaire.

Votre domotique peut envoyer les mesures de deux façons : par **MQTT**, ou en **HTTP** (sans broker). Dans **Réglages**, utilisez le mot de passe installateur pour [connecter MQTT](#se-connecter-au-broker) ou [créer un jeton pour HTTP](#envoyer-les-valeurs-en-http), puis [choisir les mesures](#choisir-les-mesures). Vérifiez que chaque valeur arrive régulièrement avant de passer à **Délestage** ou **Solaire**.

## Quel exemple suivre ?

- [Compteur qui publie déjà des nombres en MQTT](#compteurs-qui-envoient-eux-mêmes)
- [Linky avec Home Assistant](#automatisation-home-assistant) et [adaptation pour les panneaux solaires](#linky-avec-panneaux-solaires)
- [Batterie ou panneaux avec Home Assistant](#envoyer-les-valeurs-de-batterie-et-de-panneaux-depuis-home-assistant)
- [Installation sans injection sur le réseau](#zéro-injection)
- [Envoyer en HTTP, sans MQTT](#envoyer-les-valeurs-en-http)
- [Un compteur qui signale un dépassement](#envoyer-le-signal-de-dépassement)

**MQTT** permet aux appareils d’échanger des messages. Le **broker** les transmet. Chaque mesure a un nom, son **topic**, par exemple `nova/meter/grid_power`. Un message **retenu** est conservé par le broker et renvoyé à la connexion.

## Se connecter au broker

1. Ouvrez **Réglages** > **MQTT** et cochez **Activer MQTT**.
2. Saisissez l’**Hôte du broker (adresse IP ou nom DNS, pas .local)**, par exemple `192.168.1.10`, et le **Port du broker** (`1883` dans la plupart des cas). Avec le module complémentaire Mosquitto, l’hôte est l’adresse de Home Assistant.
3. Remplissez **Utilisateur** et **Mot de passe** si le broker les demande.
4. Laissez les autres champs tels quels et appuyez sur **Enregistrer**. Plus tard, si vous changez l’adresse ou le port du broker, saisissez à nouveau le mot de passe (ou effacez-le) : Nova ne l’envoie pas de lui-même à une nouvelle adresse.

**Connexion** doit afficher `Connecté`. Si **Dernière erreur** indique `La réponse du broker est illisible.`, choisissez **MQTT 3.1.1** dans **Protocole**.

## Chiffrer la connexion

Sans chiffrement, une personne sur votre réseau peut lire le mot de passe du broker et vos mesures. Activez le chiffrement si d’autres personnes utilisent votre réseau, ou si le broker n’est pas chez vous. Dans un réseau domestique sûr, vous pouvez vous en passer. Le broker doit proposer **TLS 1.3**. Le module complémentaire Mosquitto de Home Assistant le fait, dès qu’il a un certificat.

Nova vérifie le certificat du broker avant de se connecter. Ce que vous lui donnez dépend de l’origine de ce certificat :

| Certificat du broker | Fichier à choisir dans Nova |
|---|---|
| Let’s Encrypt | aucun |
| Autre autorité publique (ZeroSSL, Sectigo, DigiCert…) | le certificat **racine** de cette autorité |
| Fait par vous | le certificat de votre propre autorité, `ca.crt` ci-dessous |

Dès que vous donnez un certificat, Nova n’accepte plus que lui : les certificats Let’s Encrypt sont alors refusés, jusqu’à ce que vous le supprimiez.

**Si votre broker a déjà un certificat Let’s Encrypt** (par exemple celui de l’adresse de votre Home Assistant) : dans Nova, saisissez ce nom comme hôte du broker, cochez **Connexion chiffrée (TLS)**, saisissez à nouveau le mot de passe MQTT si vous en avez un (le port change), et appuyez sur **Enregistrer**. Il n’y a aucun fichier à choisir. Ce nom doit aussi mener à votre broker depuis votre réseau domestique.

**Si son certificat vient d’une autre autorité publique** : téléchargez le certificat racine sur le site de cette autorité. Il est parfois fourni avec votre certificat, sous un nom comme `root` ou `CA`. Dans Nova, faites comme pour Let’s Encrypt, et choisissez aussi ce fichier avant d’appuyer sur **Enregistrer**. Il doit contenir un seul certificat : `fullchain.pem`, par exemple, en contient plusieurs et est refusé. Quand vous renouvelez le certificat du broker, rien ne change dans Nova tant que la racine reste la même.

**Sinon, fabriquez votre certificat.** Il faut un ordinateur avec OpenSSL 3, par exemple sous Linux. Sous Windows, utilisez Git Bash, installé avec Git for Windows, et tapez d’abord `export MSYS_NO_PATHCONV=1`. Sous macOS, installez `openssl@3` avec Homebrew et écrivez `$(brew --prefix openssl@3)/bin/openssl` à la place de `openssl`. Dans cet exemple, le broker est à l’adresse `192.168.1.10` : mettez la vôtre. Pour un nom, écrivez `DNS:` et le nom à la place de `IP:` et de l’adresse.

1. Dans un dossier vide, lancez ces deux commandes. La première crée votre propre **autorité**, la seconde le certificat du broker, signé par elle. Les deux durent dix ans.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Copiez `mqtt-cert.pem` et `mqtt-key.pem` dans le dossier `ssl` de Home Assistant.
3. Dans la configuration du module Mosquitto, mettez **certfile** à `mqtt-cert.pem` et **keyfile** à `mqtt-key.pem`, puis redémarrez le module. Ne remplacez pas d’autres fichiers du dossier `ssl` : Home Assistant peut s’en servir.
4. Dans Nova, ouvrez **Réglages** > **MQTT**. L’hôte du broker doit être exactement l’adresse ou le nom de l’étape 1. Cochez **Connexion chiffrée (TLS)** : le port passe à `8883`. Pour cette raison, saisissez à nouveau le mot de passe MQTT si vous en avez un. Choisissez le fichier `ca.crt`, puis appuyez sur **Enregistrer**.

Gardez `ca.key` en lieu sûr et ne le copiez nulle part : qui l’a peut imiter votre broker. Les fichiers dont le nom contient `key` restent secrets, et Nova ne les demande jamais.

**Donnez à Nova l’autorité (`ca.crt`), pas le certificat du broker.** Vous pourrez ensuite renouveler le certificat du broker sans toucher à Nova. Si vous n’avez qu’un certificat de broker qui s’est signé lui-même, Nova accepte aussi ce fichier, jusqu’à son renouvellement.

À savoir :

- Nova accepte les clés **ECDSA P-256 ou P-384** et les clés **RSA** de 2048 à 4096 bits. Un seul certificat par fichier, en PEM ou en DER.
- Le broker doit envoyer une chaîne courte : son certificat et une ou deux autorités, environ 4 000 octets en tout. Nova refuse une chaîne plus longue.
- Pour vérifier les dates, Nova a besoin de l’heure. Sans Internet, voyez le serveur de temps sur la page **Réseau**.
- Changer ou supprimer le certificat demande le mot de passe installateur, même si la page MQTT est ouverte. Pour désactiver le chiffrement, saisissez à nouveau le mot de passe MQTT.
- Si vous laissez la page MQTT ouverte à tous (**Accès**), toute personne sur votre réseau peut changer les réglages du broker.
- Si Nova redémarre sans cesse après l’activation du chiffrement, arrêtez le broker, puis désactivez le chiffrement dans Nova.

## Ce qu’il faut envoyer

**Un seul nombre par topic** (sauf le [signal de dépassement](#envoyer-le-signal-de-dépassement)) : `1240` ou `230.5`. Sans unité, sans texte, sans JSON, avec un point et non une virgule. Tout le reste est signalé comme une erreur.

| Ligne de **Mesures** | Valeur |
|---|---|
| **Puissance réseau** | puissance de toute la maison, voiture comprise, en W ou VA. Positive quand vous prenez du courant au réseau, négative quand vous en renvoyez |
| **Courant réseau L1** (en monophasé : **Courant de la phase où est branchée la borne**) | ampères sur cette phase, voiture comprise |
| **Courant réseau L2**, **Courant réseau L3** | en triphasé seulement |
| **Puissance de la batterie** (charge solaire avec une batterie) | voir [Puissance de la batterie](#puissance-de-la-batterie) |
| **Puissance solaire pour la voiture** (charge solaire) | voir [Puissance solaire pour la voiture](#puissance-solaire-pour-la-voiture) |
| **Tension** (facultative) | volts, voir [Tension](#tension) |
| **Limite de puissance reçue** (facultative) | voir [Limite de puissance reçue](#limite-de-puissance-reçue) |
| **Signal de dépassement** (facultatif) | `ON` ou `OFF`, pas un nombre : voir [Envoyer le signal de dépassement](#envoyer-le-signal-de-dépassement) |

Une limite de puissance a besoin de **Puissance réseau**. Une limite de courant a besoin du courant de chaque phase utilisée par la borne. Laissez les autres lignes vides.

**Des watts, pas des kilowatts.** Pour 1,24 kW, envoyez `1240`. Si vous envoyez `1.24`, le délestage ne ralentit jamais la charge.

**W ou VA.** Certains compteurs, comme le Linky, donnent des VA. Envoyez la valeur telle quelle : Nova compte 1 VA pour 1 W. Pour le délestage, cela va dans le sens de la prudence. Pour la charge solaire, pas toujours : ce que vous envoyez au réseau peut sembler plus grand qu’il ne l’est. Sans batterie, ou avec **La voiture d’abord**, cela convient. Avec **La batterie d’abord**, Nova a besoin d’une valeur en W, ou de [la correction](#linky-avec-panneaux-solaires). Si vous avez un compteur en W, préférez-le.

**Envoyez à intervalle fixe**, même quand la valeur ne change pas, par exemple toutes les 30 secondes. Sinon Nova croit que le compteur est arrêté.

**N’utilisez jamais une minuterie qui renvoie la dernière valeur.** Un compteur en panne semblerait fonctionner, et Nova continuerait à charger sur d’anciens chiffres. Une minuterie n’est sûre que si elle vérifie d’abord que le capteur donne toujours des nouvelles, comme [ici](#envoyer-les-valeurs-de-batterie-et-de-panneaux-depuis-home-assistant).

## Choisir les mesures

1. Ouvrez **Réglages** > **Mesures**.
2. Dans chaque ligne utile, choisissez la **Source** : **MQTT**, puis saisissez le topic dans **Topic MQTT**, exactement comme il est envoyé ; ou [**HTTP**](#envoyer-les-valeurs-en-http). Laissez les autres sur **Désactivée**. Certaines lignes sont sous **Autres mesures**. Vous pouvez mélanger les deux.
3. Appuyez sur **Enregistrer**. Nova oublie les valeurs et en attend de nouvelles. Si le délestage est activé, la charge se met en pause ou passe à 6 A en attendant.

Chaque ligne affiche ensuite la dernière valeur et son âge, par exemple `La maison consomme 1 240 W du réseau`. Vérifiez : allumez une bouilloire, la puissance doit monter d’environ 2 000 W. Si le sens est inversé, changez le signe là où la valeur est envoyée.

**Messages ignorés** regroupe les anciennes valeurs retenues, les topics inconnus et les messages trop volumineux. Quelques messages retenus à la connexion sont habituels.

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
- **Panneaux solaires** : la puissance apparente d’un Linky ne montre que ce que vous prenez. Voyez [Linky avec panneaux solaires](#linky-avec-panneaux-solaires).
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

## Linky avec panneaux solaires

Pour la charge solaire, la **Puissance réseau** demande une seule valeur avec un signe : ce que vous prenez **moins** ce que vous envoyez. N’envoyez jamais les deux sur deux topics.

Avec un ZLinky dans zigbee2mqtt, ce que vous prenez est `apparent_power` et ce que vous envoyez est `injected_v_a`. Dans l’[automatisation ci-dessus](#automatisation-home-assistant), supprimez les trois lignes de `apparent_power` (`key`, `topic`, `factor`), pour qu’une seule automatisation envoie la **Puissance réseau**. Puis ajoutez celle-ci :

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Vérifiez sur la page de l’appareil que les deux valeurs existent. Elles n’existent qu’avec le Linky en mode standard. Les deux doivent arriver environ toutes les 30 secondes : voyez `measurement_poll_interval` [dans les réglages du compteur](#compteurs-qui-envoient-eux-mêmes).
- **Linky triphasé** : pour ce que vous prenez, utilisez `total_apparent_power`. `apparent_power` ne donne que la phase 1.
- **La batterie d’abord, sans compteur en W** : retirez 300 de ce que vous envoyez. Remplacez les lignes de `payload` par :

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Si le système de batterie a sa propre mesure du réseau, en W avec un signe, envoyez plutôt celle-là comme **Puissance réseau**.

## Puissance de la batterie

Une seule valeur en W : **positive** quand la batterie alimente la maison, **négative** quand elle se charge. C’est aussi le sens qu’utilise Home Assistant pour son tableau de bord énergie. Si votre capteur fait l’inverse, changez le signe. Pour des kW, multipliez par 1000.

Si votre batterie ou votre onduleur envoie lui-même un simple nombre en MQTT, saisissez son topic dans Nova. Sinon, utilisez l’automatisation plus bas.

## Puissance solaire pour la voiture

Utilisée quand **Ce que Nova suit** est **Puissance solaire pour la voiture**. Nova prend la valeur telle quelle : il ne retire ni la maison ni la batterie.

- **La production de vos panneaux** suffit si vous envoyez du courant au réseau sans que votre compteur le montre. Nova ne déduit pas la consommation de la maison. Vous risquez donc de consommer davantage d’électricité du réseau.
- **Si l’envoi au réseau est limité ou nul**, n’envoyez pas la production : voyez [Zéro injection](#zéro-injection).

## Envoyer les valeurs de batterie et de panneaux depuis Home Assistant

Remplacez `sensor.battery_power` et `sensor.solar_power` par vos capteurs, et supprimez la partie inutile.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

L’automatisation envoie toutes les 30 secondes, mais **seulement tant que le capteur lui-même donne des nouvelles**. Ne retirez pas ce contrôle : sans lui, un capteur en panne semble fonctionner, et la voiture charge sur le réseau.

Essayez : débranchez la source, attendez 3 minutes, et vérifiez dans **Mesures** que la valeur n’arrive plus. Certaines intégrations continuent à donner une ancienne valeur comme si elle était neuve : n’utilisez pas un tel capteur. Un capteur qui ne donne des nouvelles que lorsque sa valeur change n’est plus envoyé quand elle est stable, et la charge se met en pause.

Un onduleur qui s’éteint la nuit n’envoie alors rien. Nova indique qu’il n’a pas de valeur récente : c’est normal.

## Zéro injection

Avec zéro injection, le soleil inutilisé n’apparaît sur aucun compteur. Home Assistant doit calculer la puissance que la voiture peut utiliser, et l’envoyer comme **Puissance solaire pour la voiture** :

**ce que les panneaux pourraient donner maintenant − la maison sans la voiture − ce que la batterie doit recevoir d’abord − une marge**

- **Ce que les panneaux pourraient donner** : la puissance potentielle que donne votre onduleur, une prévision solaire pour ce moment, ou un capteur de lumière sur le toit converti en watts. Ce que vos panneaux produisent maintenant n’est **pas** cette valeur.
- **La maison sans la voiture** : votre compteur compte la voiture. Retirez-la, sinon la charge s’arrête d’elle-même sans cesse.
- **La batterie** : retirez ce qu’elle doit recevoir d’abord. Ne retirez rien pour que la voiture passe en premier. Ici, Nova ignore son réglage **Batterie de la maison**.
- **Puissance réseau acceptée** : ne l’ajoutez pas. Nova le fait.
- **Deux bornes** : partagez la puissance entre elles.

Nova publie la puissance de la voiture. Ajoutez-la à Home Assistant dans `configuration.yaml`, puis redémarrez Home Assistant. Remplacez `nova/<device id>` par le **Topic de base des valeurs publiées** de la page **MQTT** :

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Gardez `force_update: true` : sans lui, Home Assistant n’enregistre pas une valeur qui ne change pas, et l’automatisation suivante cesse d’envoyer. C’est pareil pour vos propres capteurs MQTT.

Puis cette automatisation. Remplacez `sensor.solar_possible_power` et `sensor.house_power` par vos capteurs, et `sensor.nova_charge_power` si le capteur de la voiture porte un autre nom. Les trois doivent être en W.

`sensor.house_power` n’est **pas** la valeur du compteur réseau. C’est tout ce que les appareils de la maison consomment, d’où que cela vienne (panneaux, batterie ou réseau), voiture comprise, **sans** ce qui charge la batterie.

Si un nom est faux, rien n’est envoyé, sans message d’erreur. Vérifiez que **Puissance solaire pour la voiture** affiche une valeur dans **Mesures**. Sinon, cherchez chaque nom dans la liste des états de Home Assistant.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Pour une batterie à charger en premier, la ligne `battery` peut s’écrire ainsi (2 000 W tant qu’elle n’est pas pleine à 95 %) :

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Une prévision** change moins souvent que toutes les 90 secondes. Donnez à sa ligne sa propre limite, un peu plus longue que le temps entre deux de ses mises à jour (pour une mise à jour toutes les heures, `timedelta(minutes=70)`), et prenez une marge plus grande. Cela reste une estimation.

## Envoyer le signal de dépassement

Facultatif. Utile si votre compteur signale que la puissance de votre abonnement est dépassée. Il n’agit que si le délestage est activé. Ce que Nova en fait : [Le signal de dépassement](load-shedding.md#le-signal-de-dépassement).

1. Dans **Réglages** > **Mesures**, ouvrez **Autres mesures**. Sous **Signal de dépassement**, choisissez la **Source**. Pour MQTT, saisissez le **Topic MQTT**, par exemple `nova/meter/grid_overrun`. Puis **Enregistrer**.
2. Par MQTT, envoyez `ON` ou `OFF` (`true`/`false` et `1`/`0` conviennent aussi). En HTTP, envoyez `true`, `false`, ou `null` si la valeur est perdue.
3. Vérifiez que la ligne affiche **Oui** ou **Non**, avec un âge récent.

Les règles :

- Prenez-le **dans le même message** que les valeurs du compteur, et envoyez-le **avec chacun**, actif ou non.
- **Jamais par une temporisation** qui répète le dernier état : un compteur en panne paraîtrait vivant.
- **Sans message retenu.** Nova ignore un signal retenu.
- **Un seul émetteur.** Avec deux, le dernier message l’emporte.

Avec Home Assistant, ajoutez ceci à la fin des `actions` de l’[automatisation du compteur](#automatisation-home-assistant). L’exemple convient à un Linky en mode standard lu par un ZLinky (`status_register_breakout`, `depassement_ref_pow`). Pour un autre compteur, remplacez `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')`, aux deux endroits, par `trigger.payload_json.get('nom')`, où `nom` est le nom de la valeur « dépassement » dans les messages de votre compteur. Cette valeur doit être dans chaque message :

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**En HTTP**, envoyez le signal **dans sa propre requête** : s’il est illisible, la puissance arrive quand même. Avec le [jeton](#le-jeton) et le `secrets.yaml` de [Depuis Home Assistant](#depuis-home-assistant), ajoutez cette commande sous `rest_command:` dans `configuration.yaml`, puis redémarrez Home Assistant :

```yaml
  nova_grid_overrun:
    url: "http://<adresse de la borne>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Puis cette automatisation, qui part à chaque message du compteur :

```yaml
alias: Signal de dépassement Nova en HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Tension

Facultative. Elle rend les chiffres d’énergie plus justes, et le délestage s’en sert pour convertir votre limite de puissance en ampères. Sans elle, Nova utilise la **Tension par phase** de **Réglages** > **Installation électrique**.

Envoyez la tension d’**une phase à la borne** : environ 230 V en Europe, 240 V aux États-Unis. Pas les 400 V entre deux phases, ni les 120 V d’une prise américaine.

Une valeur fausse met votre disjoncteur général en danger. Avec une limite de 9000 et 3000 W consommés par la maison, en monophasé, 230 V laissent 26 A à la voiture. Si le topic envoie `120`, Nova autorise jusqu’à 50 A.

Nova garde la dernière tension reçue, même si le compteur s’arrête.

## Limite de puissance reçue

Facultative. Votre domotique peut baisser la limite du délestage, par exemple aux heures pleines. Saisissez dans **Limite de puissance reçue** le **topic** qu’elle utilise, pas un nombre.

- Nova utilise la plus basse entre cette valeur et votre limite. Elle ne peut jamais la relever. `0` met la charge en pause.
- **Par MQTT, envoyez-la en message retenu.** Nova l’oublie à chaque redémarrage et à chaque enregistrement de **MQTT** ou de **Mesures**, et récupère aussitôt un message retenu.
- **En HTTP, envoyez-la une fois à chaque changement** (`grid_power_limit_w`). Après un redémarrage ou un enregistrement, seule votre limite s’applique jusqu’au prochain envoi. Vous pouvez la renvoyer de temps en temps pour la retrouver plus vite.
- Elle n’expire jamais : pour revenir à la normale, envoyez votre limite habituelle.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Sous **Ce que Nova voit**, dans **Délestage**, la **Limite de puissance appliquée** affiche alors `4 000 W`.

## Envoyer les valeurs en HTTP

Utilisez ceci si vous n’avez pas de broker MQTT, ou si votre émetteur préfère HTTP. Les valeurs, les unités et les signes sont les mêmes qu’en MQTT.

1. [Créez un jeton](#le-jeton).
2. Dans **Réglages** > **Mesures**, choisissez la **Source** **HTTP** pour chaque valeur envoyée, puis **Enregistrer**. Chaque ligne affiche alors l’adresse et le nom de la valeur (le *champ*).
3. Envoyez les valeurs, comme ci-dessous.
4. Vérifiez la ligne : elle affiche la valeur et son âge. Allumez une bouilloire : la puissance réseau doit monter d’environ 2 000 W.

```sh
curl -X POST http://<adresse de la borne>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <jeton>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<adresse de la borne>` est l’adresse que vous tapez pour ouvrir la page Nova, de préférence son adresse IP. La borne répond `{"accepted":true}`.

| Champ | Valeur |
|---|---|
| `grid_power_w` | puissance de la maison en W ou VA : positive quand elle vient du réseau, négative quand elle y va |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | ampères de chaque phase |
| `grid_voltage_v` | volts, voir [Tension](#tension) |
| `grid_power_limit_w` | voir [Limite de puissance reçue](#limite-de-puissance-reçue) |
| `battery_power_w` | positif : la batterie alimente la maison ; négatif : elle se charge |
| `solar_power_w` | [puissance solaire pour la voiture](#puissance-solaire-pour-la-voiture) |
| `grid_overrun` | `true` ou `false` : le [signal de dépassement](#envoyer-le-signal-de-dépassement) |

- **Les décimales sont acceptées** : `2300.5`. Un nombre seul, avec un point, sans guillemets ni unité.
- **Des W, jamais des kW.** Pour 2,3 kW envoyez `2300`. Si vous envoyez `2.3`, Nova croit que la maison consomme 2 W : le délestage ne protège plus votre disjoncteur général.
- **Plusieurs valeurs** peuvent partir dans un même message : `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Si l’une est refusée, aucune n’est prise.
- **Une valeur perdue** : envoyez `null`, par exemple `{"grid_power_w": null}`. Nova réagit alors tout de suite, comme si le compteur s’était arrêté. La dernière tension et la limite de puissance reçue restent utilisées.
- **À quel rythme** : comme en MQTT, à intervalle fixe, par exemple toutes les 30 secondes, et seulement des valeurs récentes. Si les valeurs s’arrêtent, Nova applique le choix prévu pour un compteur arrêté, après le délai réglé dans **Délestage**.
- **Pendant une mise à jour du firmware** de la borne, un message peut être refusé. Envoyez le suivant avec une valeur fraîche. Ne gardez jamais une ancienne valeur pour l’envoyer plus tard.

### Le jeton

Le jeton est un long code secret qui permet à un émetteur de donner des valeurs à la borne.

1. Ouvrez **Réglages** > **Accès**. Sous **Jeton HTTP**, appuyez sur **Créer un jeton**.
2. Saisissez le mot de passe installateur et confirmez.
3. Appuyez tout de suite sur **Copier** : le jeton n’est affiché qu’une fois.

- Il y a **un seul jeton** pour tous les émetteurs, sans date de fin. Il reste après un redémarrage ou un changement de mot de passe. Une réinitialisation d’usine le supprime.
- Il ne sert **qu’à envoyer des valeurs**. Il ne peut ni changer un réglage ni commander la charge.
- **Remplacez le jeton** s’il est perdu ou si quelqu’un a pu le voir. L’ancien cesse aussitôt de marcher : donnez le nouveau à chaque émetteur.
- **Révoquez le jeton** quand vous n’utilisez plus HTTP. Les valeurs déjà reçues vieillissent comme si l’émetteur s’était arrêté. La dernière tension et la dernière limite de puissance reçues restent utilisées jusqu’à un redémarrage ou un enregistrement des réglages.

HTTP n’est **pas chiffré** : une personne sur votre réseau local peut lire le jeton, le réutiliser ou envoyer de fausses valeurs. Ne l’utilisez que sur un réseau de confiance, et ne l’ouvrez jamais à Internet.

### Depuis Home Assistant

Ceci envoie un capteur toutes les 30 secondes, tel quel. Placez le jeton dans `secrets.yaml`, après le mot `Bearer` :

```yaml
nova_authorization: "Bearer <jeton>"
```

Dans `configuration.yaml`, puis redémarrez Home Assistant :

```yaml
rest_command:
  nova_grid_power:
    url: "http://<adresse de la borne>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Puis cette automatisation :

```yaml
alias: Puissance réseau vers Nova en HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- La commande envoie `sensor.grid_power` tel quel : il doit être **en W**, avec le signe du tableau. Sinon, remplacez **toute la dernière ligne** de `payload` par la ligne qui convient :
  - en kW : `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - en W, signe inversé : `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - en kW **et** signe inversé : `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Un capteur `unavailable` ou `unknown` est envoyé comme `null`.
- Un capteur qui ne donne plus de nouvelles **n’est pas envoyé** : une ancienne valeur ne paraît jamais fraîche. Ne retirez pas cette vérification.
- `mode: single` ne lance jamais un second envoi tant que le premier est en route, et `timeout: 5` abandonne après 5 secondes.
- **Pour une autre valeur**, créez une seconde commande et une seconde automatisation sur le même modèle, pour que chaque capteur ait sa propre vérification. Pas pour la limite de puissance : elle s’envoie une fois par changement, pas toutes les 30 secondes.

Home Assistant ne signale pas d’erreur quand la borne refuse un message : cherchez `Status code` dans **Paramètres** > **Système** > **Journaux**, et voyez le [Dépannage](troubleshooting.md#valeurs-envoyées-en-http).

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
