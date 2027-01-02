[English](../en/vehicle.md) · [Tous les guides](README.md)

# La batterie de ma voiture

[La charge ne reprend pas après une pause ?](#la-charge-ne-reprend-pas) Les deux options prévues pour ce cas fonctionnent sans MQTT.

Nova peut afficher le niveau de batterie ou l’autonomie de votre voiture, et arrêter une charge à 80 % ou à 300 km.

Nova ne communique pas avec la voiture. Quelque chose chez vous doit déjà connaître ces valeurs, par exemple l’intégration Home Assistant de votre voiture, ou TeslaMate, et les envoyer par MQTT ou [en HTTP](#envoyer-les-valeurs-en-http).

## Ce qu’il faut

- Nova [connecté à votre broker MQTT](home-meter.md#se-connecter-au-broker), ou un [jeton pour HTTP](home-meter.md#le-jeton).
- Par MQTT, un **topic** (un nom de message) pour chaque valeur dont vous disposez. Chaque message contient seulement un nombre.

| Valeur | À envoyer | Exemple |
|---|---|---|
| Niveau de batterie | pour cent, de 0 à 100 | `62` |
| Autonomie | km ou miles, de 0 à 2000 | `312.5` |
| Temps de charge restant | **secondes** | `5400` pour 1 h 30 |
| Limite de charge réglée dans la voiture | pour cent, de 0 à 100 | `90` |

Les quatre sont facultatives. N’envoyez ni texte, ni unité, ni JSON : `62 %` et `{"level": 62}` ne sont pas lus.

## Régler les topics

1. Dans Nova, ouvrez **Réglages** > **Véhicule** avec le mot de passe installateur.
2. Pour chaque valeur disponible, choisissez **Source** > **MQTT** et saisissez son topic, par exemple `car/soc` et `car/range`. En HTTP, choisissez **HTTP** et voyez [plus bas](#envoyer-les-valeurs-en-http).
3. Pour l’autonomie, choisissez **km** ou **mi**, l’unité de votre émetteur. Nova ne convertit pas.
4. Appuyez sur **Enregistrer**.

Quand MQTT est activé, Nova se reconnecte au broker à l’enregistrement. Avec le délestage et un compteur en MQTT, la charge peut se mettre en pause un instant.

## Envoyer les valeurs depuis Home Assistant

Créez une automatisation, ouvrez-la en YAML et collez ceci. Remplacez les deux noms de capteurs par ceux de votre voiture.

```yaml
alias: Envoyer ma voiture à Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.ma_voiture_batterie
      - sensor.ma_voiture_autonomie
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.ma_voiture_batterie' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Elle envoie une valeur quand celle-ci change, et ignore `unavailable` et `unknown`.
- `retain: true` demande au broker de garder la dernière valeur, pour que Nova l’affiche après un redémarrage.

### Le temps restant

Nova l’affiche seulement **pendant une charge**, dès que votre voiture envoie une nouvelle valeur. Le reste du temps, il est indisponible dans Home Assistant, même si le broker garde une ancienne valeur : elle ne serait plus juste.

Nova attend des **secondes**. Si votre voiture donne des **heures**, créez une **seconde** automatisation, pour le temps restant seulement, sans modifier la première :

```yaml
alias: Envoyer le temps restant à Nova
triggers:
  - trigger: state
    entity_id: sensor.ma_voiture_temps_restant
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Saisissez ensuite `car/time_left` dans Nova.

### Avec TeslaMate

TeslaMate envoie déjà `battery_level`, `est_battery_range_km` et `charge_limit_soc` sous forme de nombres : saisissez ses topics dans Nova. Son `time_to_full_charge` est en heures. Convertissez-le avec cette automatisation, puis saisissez `car/time_left` dans Nova :

```yaml
alias: Envoyer le temps restant de TeslaMate à Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Envoyer les valeurs en HTTP

[Créez d’abord un jeton](home-meter.md#le-jeton), puis choisissez **HTTP** pour chaque valeur dans **Réglages** > **Véhicule** et appuyez sur **Enregistrer**. Lisez l’avertissement sur HTTP avec le jeton.

```sh
curl -X POST http://<adresse de la borne>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <jeton>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

Les champs sont `soc_pct` (batterie, %), `range_km` ou `range_mi` (l’unité choisie sur la page), `charge_time_left_s` (en **secondes**) et `charge_limit_pct` (%). Les décimales sont acceptées. Envoyez `null` quand la voiture ne donne plus une valeur : Nova cesse aussitôt de l’afficher.

**N’envoyez une valeur que lorsqu’elle change.** Une ancienne valeur répétée paraît nouvelle et peut arrêter une charge trop tôt. Vérifiez la valeur et son âge sur la page.

### Depuis Home Assistant

Placez le jeton dans `secrets.yaml` comme [pour le compteur](home-meter.md#depuis-home-assistant), et ajoutez ceci dans `configuration.yaml` :

```yaml
rest_command:
  nova_car:
    url: "http://<adresse de la borne>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Si vous avez déjà une ligne `rest_command:`, n’ajoutez que ce qui est dessous. Redémarrez Home Assistant, puis créez cette automatisation avec vos deux capteurs :

```yaml
alias: Envoyer ma voiture à Nova en HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.ma_voiture_batterie
      - sensor.ma_voiture_autonomie
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.ma_voiture_batterie' else 'range_km' }}"
mode: queued
```

Elle envoie une valeur quand elle change, `null` quand elle devient `unavailable` ou `unknown`, et un message après l’autre. En miles, écrivez `range_mi`.

Après un redémarrage de la borne ou un enregistrement de ses réglages, une valeur revient à son prochain changement.

## Ce que vous voyez

Quand une voiture est branchée, l’écran **Charge** affiche son niveau de batterie, ou à défaut son autonomie. **Détails** montre toutes les valeurs et quand elles sont arrivées.

Une valeur grisée date de plus d’une heure, ou son âge est inconnu. Après 24 heures sans nouvelles, Nova ne l’affiche plus. Débrancher la voiture n’efface pas les valeurs.

**Une voiture par borne.** Nova ne peut pas savoir quelle voiture est branchée. Avec deux voitures, les topics doivent concerner celle qui charge.

## Arrêter à un niveau de batterie ou à une autonomie

1. Ouvrez **Limite de charge** > **Cette charge**.
2. Choisissez **Batterie** ou **Autonomie**. Ces choix n’apparaissent que si Nova a la valeur.
3. Réglez la valeur et appuyez sur **Appliquer la limite**.

L’écran affiche par exemple **62 / 80 %**. Débrancher la voiture enlève la limite. Si la limite réglée dans la voiture est plus basse, la voiture s’arrête avant.

Si la voiture ne donne plus de nouvelles, **la charge continue**. Cette limite est un confort : votre voiture protège toujours sa batterie.

## Quand une limite n’arrête pas, ou arrête tard

Nova arrête seulement sur une **nouvelle** valeur envoyée après le branchement.

- **La voiture envoie rarement ses valeurs**, ou dort. La charge s’arrête à l’envoi suivant, parfois bien au-delà de votre limite.
- **La voiture répète la valeur d’avant.** Branchée à 85 % avec une limite de 80 %, la charge ne s’arrête que lorsque la voiture annonce un autre nombre, par exemple 86 %. L’écran indique **Attend une nouvelle valeur de la voiture**.
- **Nova vient de se reconnecter au broker.** La valeur que le broker lui redonne alors (gardée grâce à `retain: true`) est affichée, mais n’arrête jamais une charge. Les nouveaux messages, eux, l’arrêtent.
- **L’unité de l’autonomie a changé.** Enlevez la limite et réglez-la à nouveau.

Après **Reprendre sans limite**, il ne reste aucune limite. Si une de vos automatisations règle la limite encore et encore, elle arrêtera de nouveau la charge.

Une automatisation doit répéter **une seule limite**. Si elle répète à la fois 80 % et 300 km, chacune remplace l’autre : une charge arrêtée reprend, puis s’arrête à nouveau.

## Quand le broker refuse

Si votre broker a des règles d’accès, autorisez Nova à **lire** chaque topic du véhicule. Pour un fichier d’accès Mosquitto :

```text
user nova
topic read car/soc
topic read car/range
```

Un topic refusé est signalé sur sa ligne dans **Réglages** > **Véhicule**.

En MQTT 3.1.1, un message de plus de 512 octets coupe la connexion, et le délestage ralentit alors ou suspend la charge. Si le message était retenu, effacez-le sur le broker, ou videz le topic dans Nova.

## La charge ne reprend pas

Le troisième interrupteur, **Démarrage manuel**, sert à autre chose : voyez [Démarrer chaque charge vous-même](user-guide.md#démarrer-chaque-charge-vous-même).

Si la charge reprend normalement, laissez les deux options désactivées. Sinon, vérifiez d’abord les horaires et la limite de charge réglés dans la voiture. Si elle ne repart que lorsque vous la déverrouillez ou que vous la rebranchez, elle s’est peut-être mise en veille.

Dans **Réglages** > **Véhicule**, essayez une option à la fois. Appuyez sur **Enregistrer** juste sous les interrupteurs. Le réglage s’applique immédiatement, sans MQTT.

- **Réveiller la voiture**. Si la voiture ne demande aucun courant pendant une minute après la reprise, Nova met la charge en pause, coupe brièvement le signal envoyé à la voiture et lui propose à nouveau du courant. La coupure dure 10 secondes au premier essai et 30 secondes au second. La borne peut afficher « Disabled » ou « Desactivee » pendant chaque coupure. En mode Solaire, chaque essai attend de nouveau un surplus suffisant.
- **Charge courte au branchement**. Si la voiture doit attendre le soleil ou un créneau, Nova lui propose jusqu’à 8 A pendant 30 secondes de charge avant d’attendre. **Cette charge peut consommer du courant du réseau**, même en dehors de vos horaires habituels. Essayez cette option au prochain branchement. Une pause manuelle et le délestage restent prioritaires.

Le résultat dépend de la voiture. Après deux essais sans succès, l’écran **Charge** indique que la voiture ne demande pas de courant. Elle est peut-être déjà chargée, en veille ou en attente de son propre créneau.

Merci de [partager vos résultats sur GitHub](https://github.com/KipK/openevse-nova/issues), même si aucune option n’a aidé. Précisez le modèle et l’année de la voiture, le mode de charge, la cause et la durée de la pause, les options activées et le résultat obtenu au premier et au second essai.
