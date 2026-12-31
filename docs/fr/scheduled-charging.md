[English](../en/scheduled-charging.md) · [Tous les guides](README.md)

# Charger en heures creuses

Vous pouvez programmer jusqu’à six plages horaires sans mot de passe.

## Les heures creuses la nuit

1. Dans **Réglages** > **Programmation**, cochez **Programmer la charge**.
2. Cochez les jours de départ. Pour la nuit du vendredi au samedi, choisissez vendredi, **Début** à 22:00 et **Fin** à 06:00.
3. Vérifiez le **Fuseau horaire**, appuyez sur **Enregistrer** et contrôlez l’heure affichée.
4. Sur l’écran **Charge**, choisissez **Programmé**.

![La page Programmation : chaque nuit de 22:00 à 06:00, avec un départ aléatoire et un objectif de 20 kWh](../images/fr/schedule.png)

Branchez la voiture quand vous voulez. L’écran indique le prochain départ. La charge commence dans la minute qui suit l’heure affichée et s’arrête en fin de plage. Si l’heure de fin est identique ou antérieure au début, la plage finit le lendemain.

## Pas tous à la même minute

**Départ aléatoire (min)** retarde le début de chaque plage de quelques minutes, tirées au hasard, pour que toutes les bornes ne démarrent pas ensemble au début des heures creuses. Saisissez le retard le plus long, jusqu’à 60, puis **Enregistrer** ; 0 le désactive.

Exemple : avec 30 et une plage à partir de 22:00, la charge peut commencer à 22:17 une nuit et à 22:04 la suivante. L’écran **Charge** affiche l’heure réelle. Le **Boost** démarre toujours tout de suite.

La plage finit toujours à la même heure. Une plage courte laisse alors moins de temps, et un objectif peut ne pas être atteint.

## Le soleil le jour, un complément la nuit

Si le [mode solaire](solar-charging.md) est activé, cochez **Charger au soleil hors des plages**. Gardez le mode **Programmé** sur l’écran **Charge**.

## Les mots à connaître

**S’arrêter à un objectif** limite l’énergie fournie pendant les plages. Avec un objectif de 20 kWh et 8 kWh déjà reçus depuis le branchement, la voiture peut encore recevoir 12 kWh pendant les plages.

L’objectif reste réglé pour les prochains branchements. Le solaire et le Boost comptent dans le total. La charge solaire peut continuer au-delà de l’objectif, tout comme **Normal** et **Boost**.

Pour limiter uniquement la recharge en cours, utilisez [**Cette charge**](user-guide.md#arrêter-cette-charge-après-une-durée-ou-une-énergie).

## J’ai besoin de la voiture maintenant

En mode **Solaire** ou **Programmé**, appuyez sur **Boost**, choisissez une durée (2 heures par défaut) ou **Jusqu’au débranchement**, puis **Démarrer**.

Le Boost respecte le courant maximal et le délestage. Il peut lever une pause et efface une limite déjà atteinte. **Arrêter le Boost** rétablit le mode précédent sans rétablir la pause. Une coupure annule le Boost.

## L’heure et le fuseau horaire

Après une coupure, la programmation attend que la borne reçoive l’heure par Internet ou depuis le serveur local configuré dans **Réseau**. Le solaire et le Boost restent disponibles. Si l’heure affichée est fausse, corrigez le fuseau et enregistrez.

[Après une coupure](troubleshooting.md#programmation-après-une-coupure)
