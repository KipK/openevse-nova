[English](../en/scheduled-charging.md) · [Tous les guides](README.md)

# Charge programmée

La borne peut charger votre voiture aux heures que vous choisissez, par exemple quand l’électricité coûte moins cher. C’est désactivé tant que vous ne l’activez pas. Aucun mot de passe n’est demandé.

> La charge programmée est nouvelle. Elle n’a été essayée qu’en simulation, **pas encore avec une vraie voiture**. Certaines voitures s’endorment après des heures d’attente et ne démarrent pas : vérifiez les premières nuits.

## Les heures creuses la nuit

1. Ouvrez **Réglages** > **Programmation** et cochez **Programmer la charge**.
2. Réglez les jours, le **Début** et la **Fin** d’une plage, par exemple de 22:00 à 06:00. Une plage qui finit à son heure de début, ou avant, finit le lendemain. Vous pouvez avoir jusqu’à 6 plages.
3. Vérifiez le **Fuseau horaire**, appuyez sur **Enregistrer**, puis vérifiez l’heure de la borne affichée en dessous.
4. Sur l’écran **Charge**, choisissez le mode **Programmé**.

Branchez la voiture quand vous voulez. L’écran dit quand la charge commencera. Elle démarre dans la minute qui suit l’heure choisie, et s’arrête à la fin de la plage.

Pour ne charger qu’une certaine quantité, cochez **S’arrêter à un objectif** et choisissez l’énergie.

## Le soleil le jour, un complément la nuit

Avec la [charge solaire](solar-charging.md) activée, cochez **Charger au soleil hors des plages**. Le jour, la voiture prend l’électricité solaire que la maison n’utilise pas. La nuit, elle charge pendant vos plages. Avec un objectif, les plages ne complètent que ce que le soleil n’a pas donné.

## J’ai besoin de la voiture maintenant

Dans les modes **Solaire** et **Programmé**, appuyez sur **Boost**, gardez 2 heures ou choisissez une autre durée, puis appuyez sur **Démarrer**. Vous pouvez aussi choisir **Jusqu’au débranchement**. **Arrêter le Boost** rend la main au mode choisi. Il ne rétablit pas une pause que le Boost a levée.

Un Boost respecte votre limite de courant et le délestage. Il est oublié après une coupure de courant.

## Les mots à connaître

| Mot | Ce que c’est | Compté |
|---|---|---|
| Limite de courant (A) | La vitesse à laquelle la voiture peut charger | à chaque instant |
| Limite de cette charge | Arrêter cette charge après une durée ou une énergie | à partir du moment où vous la réglez |
| Objectif | L’énergie que les plages peuvent compléter | à partir du branchement |
| Boost | Charger tout de suite, sans attendre | à partir de votre appui |

Trois choses à savoir sur l’objectif :

- Un **Boost** et le mode **Normal** n’en tiennent pas compte.
- Après une coupure de courant, il peut être dépassé de 5 minutes de charge au plus.
- Si une autre voiture a été branchée pendant que le délestage, ou autre chose, retenait la charge après une coupure de courant, Nova la prend pour la première. Un **Boost** ou un objectif plus grand la charge.

## L’heure et le fuseau horaire

La borne demande l’heure au serveur de temps réglé sur la page **Installateur**. Après une coupure de courant, elle attend de la recevoir : sans Internet, les plages ne démarrent pas, mais le **Boost** et le soleil fonctionnent. Le serveur de temps peut être sur votre réseau : certaines box le peuvent.

Après l’enregistrement, la page **Programmation** affiche l’heure de la borne, dans le fuseau enregistré. Si elle est fausse, choisissez un autre fuseau et appuyez sur **Enregistrer**.

## Revenir à une version plus ancienne

À faire avant d’installer un firmware plus ancien, dans cet ordre :

1. Choisissez le mode **Arrêt**.
2. Pour un firmware d’avant les limites de charge, utilisez aussi **Enlever la limite** de cette charge.
3. Dans **Réglages** > **Programmation**, appuyez sur **Effacer la programmation**.
4. Attendez une minute et vérifiez qu’aucune alerte « Réglages non enregistrés » n’apparaît.

Sinon, l’ancien firmware démarre en mode Arrêt à 6 A et dit que vos réglages sont perdus. Après l’installation, choisissez de nouveau votre mode.
