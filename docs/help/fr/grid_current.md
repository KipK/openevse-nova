# Courant réseau

Le courant d’**une phase de toute la maison**, voiture comprise, en ampères. Seule une limite de courant dans Délestage en a besoin. Sinon, laissez vide.

Tapez le **topic**, pas le nombre d’ampères. Exemple : nova/meter/grid_current_l1.

- **Borne monophasée** : une seule ligne, pour la phase où la borne est branchée. Si vous ne savez pas laquelle, demandez à votre électricien.
- **Borne triphasée** : un topic pour chacune des phases L1, L2 et L3.

Exemple : pour 12,5 A, le topic doit envoyer 12.5, avec un point. Si votre compteur envoie des milliampères, la ligne affiche 12 500 A et indique **Refusée par le délestage**. Envoyez plutôt la valeur en ampères.

Certains compteurs envoient les ampères plusieurs secondes après les watts. Ce retard peut ralentir la charge ou la mettre en pause sans raison. Pour vérifier, pendant que la voiture ne charge pas, allumez une bouilloire, puis éteignez-la : les ampères et les watts doivent changer ensemble. Si les ampères arrivent en retard, utilisez seulement la limite de puissance. En triphasé, aucune phase n’est alors protégée séparément. Le guide explique ce test.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#7-late-values)
