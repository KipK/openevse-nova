[English](../en/home-assistant.md) · [Tous les guides](README.md)

# Nova dans Home Assistant

Home Assistant peut afficher votre borne, et la piloter si vous l’autorisez. Rien n’est ajouté tant que vous ne l’activez pas.

Cette page sert à afficher la borne dans Home Assistant. Pour seulement lui envoyer les valeurs du compteur ou de la voiture sans MQTT, voyez [Envoyer les valeurs en HTTP](home-meter.md#envoyer-les-valeurs-en-http).

## Activer

Il faut Home Assistant avec son intégration **MQTT**, et Nova [connecté au même broker](home-meter.md#se-connecter-au-broker).

1. Dans Nova, ouvrez **Réglages** > **MQTT** avec le mot de passe installateur.
2. Cochez **Home Assistant** et appuyez sur **Enregistrer**.
3. En moins de 30 secondes, Home Assistant affiche un nouvel appareil dans **Paramètres** > **Appareils et services** > **MQTT**. Il porte le nom de votre borne.

Pour piloter la borne depuis Home Assistant, cochez aussi **Accepter les commandes**. **Toute personne qui peut publier sur le broker peut alors piloter la charge.** Gardez le broker dans votre réseau domestique, avec un mot de passe. Vous pouvez aussi [chiffrer la connexion](home-meter.md#chiffrer-la-connexion).

Si le délestage ou la charge solaire est activé, lisez [ceci](#avant-de-changer-une-option) avant d’enregistrer.

## La carte pour votre tableau de bord

[**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) affiche votre borne et la pilote depuis un tableau de bord : état, puissance, limite de courant, mode, Boost, limite de charge. Vous choisissez la borne, la carte trouve le reste.

<img src="../images/fr/home-assistant-card.png" alt="La carte : charge solaire à 2,5 kW, batterie à 64 % pour une limite de 80 %, curseur du courant, mode, pause et Boost" width="320">

Il faut Home Assistant 2026.11 ou plus récent, et un compte administrateur pour l’installer.

1. Dans Home Assistant, ouvrez **Paramètres** > **Marketplace** > **Ajouter grâce à un lien**.
2. Collez `https://github.com/KipK/openevse-nova-card`, ajoutez-le, puis installez **OpenEVSE Nova Card**.
3. Rechargez la page. Sur votre tableau de bord, ajoutez la carte **OpenEVSE Nova** et choisissez votre borne.

Sans **Accepter les commandes**, la carte affiche seulement. Pour la lire ou en cas de problème, voyez [le guide de la carte](https://github.com/KipK/openevse-nova-card/blob/main/docs/fr/guide.md).

## Ce qui apparaît

Les noms sont en anglais, quelle que soit la langue de Home Assistant. Quand la borne n’a plus de courant ou de réseau, tout s’affiche comme indisponible.

- **La charge** : Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Les limites et les modes** : Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Avec la charge solaire** : Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Avec le délestage** : Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Avec l’un des deux** : Grid power.
- **Avec des [topics du véhicule](vehicle.md)** : Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, et les deux réglages Session battery limit et Session range limit.
- **Quand [un badge est exigé](badges.md)** : Badge access, Start without badge allowed. Jamais le nom ni le numéro d’un badge.
- **Avec la programmation** : In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Les plages se modifient dans Nova, pas dans Home Assistant.

**Charge enabled** est désactivé quand la charge reste arrêtée tant que vous n’agissez pas : mode Off, une pause, un arrêt venu d’ailleurs, une limite de session atteinte, ou une voiture qui [attend que vous appuyiez sur Démarrer](user-guide.md#démarrer-chaque-charge-vous-même). Il reste activé quand Nova ne fait qu’attendre, par exemple la programmation ou le soleil.

**Current limit** est votre choix. **Permitted current** est ce que Nova autorise en ce moment, et **Limited by** dit pourquoi. **Current** est ce que la voiture prend vraiment.

**Total energy** peut être ajouté au tableau de bord Énergie.

## Un exemple : être prévenu quand la charge s’arrête

Créez une automatisation, ouvrez-la en YAML et collez ceci. Remplacez les deux identifiants d’entité par les vôtres : sur la page de l’appareil, cliquez sur **Charging**, puis sur la roue dentée, et copiez l’**ID d’entité**. Faites de même pour **Session energy**. Remplacez `notify.mobile_app_my_phone` par votre téléphone.

```yaml
alias: La voiture ne charge plus
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charge arrêtée : {{ states('sensor.nova_a1b2c3_session_energy') }} kWh ajoutés.
```

## Accepter les commandes

Avec **Accepter les commandes**, vous avez en plus :

- **Charge enabled** devient un interrupteur : coupé, la charge est en pause ; activé, elle reprend. Si Nova refuse de reprendre, l’interrupteur reste coupé et **Command refused** dit pourquoi. N’utilisez pas d’automatisation qui le remet sans cesse sur activé : elle annulerait une limite de session atteinte, et la charge repartirait. En cas de défaut de la borne, fiez-vous à **Status**, pas à cet interrupteur. Si la borne exige un badge, il ne démarre la charge que si le [démarrage sans badge](badges.md#démarrer-sans-badge) est autorisé.
- Des boutons : **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command** : un courant en mA, une espace, une durée en secondes (de 1 minute à 24 heures). `8000 7200` veut dire 8 A pendant 2 heures. `0` la supprime. La borne doit être à l’heure. Ce champ peut afficher la dernière commande envoyée, même si elle a été refusée : lisez le résultat dans **Temporary limit** et **Temporary limit left**.
- **Command refused** : un évènement qui dit pourquoi une commande n’a pas été appliquée.

Cinq valeurs deviennent des réglages modifiables : **Charging mode** (une liste), **Current limit** (de 6 A au maximum installateur), **Boost time**, **Session energy limit** et **Session time limit**. Pour les trois derniers, `0` veut dire aucun. Sinon, mettez au moins 15 minutes pour le Boost, 1 kWh pour l’énergie et 5 minutes pour la durée. Si le maximum installateur est sous 6 A, **Current limit** ne se modifie pas.

Avec des [topics du véhicule](vehicle.md), **Session battery limit** (%) et **Session range limit** (km ou mi) arrêtent la charge à cette valeur. `0` veut dire aucune. La limite est refusée tant que Nova n’a pas la valeur de la voiture. Cocher ou décocher **Accepter les commandes** remplace aussi ces deux-là.

Les limites de Nova et de votre installateur s’appliquent toujours. Aucun réglage installateur n’est modifiable.

**Quand vous cochez ou décochez Accepter les commandes**, ces cinq entités et **Charge enabled** sont remplacées par de nouvelles. Les noms que vous leur aviez donnés et les automatisations qui les utilisent sont perdus : vérifiez ensuite vos automatisations. Choisissez donc tôt.

### Une limite temporaire avec deux curseurs

Créez un script, ouvrez-le en YAML et collez ceci. Remplacez l’identifiant par celui de votre entité **Temporary limit command**, et `16` par votre maximum.

```yaml
alias: Limite temporaire Nova
fields:
  current:
    name: Courant
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Durée
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Au lancement, Home Assistant demande le courant et la durée.

## Les bons réflexes

- **Une commande peut se perdre**, sans message, par exemple pendant l’enregistrement des réglages **MQTT**. Vérifiez **Status** après une commande importante. Sur un mauvais réseau, elle peut aussi arriver avec jusqu’à 45 secondes de retard.
- **[Ajouter une langue](user-guide.md#choisir-sa-langue) interrompt MQTT** 30 secondes au plus. La borne s’affiche comme indisponible, et une commande envoyée à ce moment est perdue.
- **Ne renvoyez pas sans cesse la même limite de session.** Le compte repart de zéro à chaque fois : la limite peut ne jamais être atteinte.
- **Ne changez pas le mode ou la limite de courant en permanence** (toutes les quelques secondes ou minutes, toute la journée). Chaque changement peut être écrit dans la mémoire de la borne, qui s’use.
- **Si un arrêt est refusé** (**Command refused** indique `busy` ou `outcome_unknown`), vérifiez **Status**. Si la voiture charge toujours, renvoyez-le.
- Si vous publiez vous-même des commandes, n’utilisez jamais `retain`. Nova ignore les commandes retenues, mais en MQTT 3.1.1 une ancienne peut revenir comme si elle était nouvelle, par exemple quand deux brokers sont reliés entre eux.

## Avant de changer une option

Enregistrer les réglages **MQTT**, y compris ces deux cases, fait oublier à Nova les mesures du compteur, puis il se reconnecte. Avec le délestage, la charge se met en pause ou passe à 6 A, selon vos réglages, jusqu’à l’arrivée de nouvelles mesures. Cela peut prendre plus d’une minute. Une charge solaire est touchée de la même façon. Choisissez un moment où cela ne gêne pas.

## Si votre broker a des règles d’accès

Inutile avec le module complémentaire Mosquitto et ses réglages d’origine.

Remplacez `nova/garage` par le **Topic de base des valeurs publiées** de la page **MQTT**. Nova doit pouvoir :

- écrire dans `nova/garage/#` et `homeassistant/#` ;
- lire `nova/garage/set/+` (les commandes) et `homeassistant/status` ;
- lire vos [topics de mesure](home-meter.md#choisir-les-mesures) et [topics du véhicule](vehicle.md#quand-le-broker-refuse), si vous en utilisez.

Pour un fichier d’accès Mosquitto :

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Si les commandes ne font rien, vérifiez que la lecture de `set/+` est autorisée. Mosquitto ne le signale pas ; avec d’autres brokers, la page de Nova peut afficher `Le broker ne laisse pas passer les commandes`. Les mesures fonctionnent toujours. Si au contraire la connexion tombe sans arrêt, décochez les deux cases ou corrigez les règles.

En MQTT 3.1.1, un message de plus de 512 octets sur un topic de commande coupe la connexion. S’il était retenu, effacez-le sur le broker.

Les topics de commande, sous `nova/garage/set/`, sont `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, puis `charge_enabled` (envoyez `ON` pour reprendre, `OFF` pour mettre en pause), et `boost`, `stop_boost`, `clear_session_limit` (envoyez `PRESS`). `mode` accepte `normal`, `off`, `solar` ou `scheduled`. Les autres prennent un nombre entier dans l’unité de la fin du nom (mA, s, Wh, %), et `session_limit_range` dans l’unité choisie pour l’autonomie (km ou miles) ; `temporary_limit` prend des mA, une espace, des secondes.

## Tout supprimer

1. Laissez MQTT activé. Dans **Réglages** > **MQTT**, décochez **Home Assistant** (et **Accepter les commandes**) et appuyez sur **Enregistrer**.
2. Attendez 30 secondes : l’appareil disparaît de Home Assistant.

S’il reste (la borne a redémarré entre-temps), cochez **Home Assistant**, enregistrez, puis décochez et enregistrez à nouveau.

Si vous avez d’abord désactivé MQTT, changé de broker, remplacé ou réinitialisé la borne, supprimez l’appareil dans Home Assistant : **Paramètres** > **Appareils et services** > **MQTT**, ouvrez l’appareil, puis **Supprimer** dans son menu.
