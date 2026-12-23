# Utiliser les valeurs retenues

**Laissez cette option décochée.** Presque aucune maison n’en a besoin.

Un broker peut garder le dernier message d’un topic et le renvoyer quand Nova se connecte. Cette ancienne valeur peut dater de plusieurs heures, par exemple si le compteur s’est arrêté entre-temps.

- **Décochée** : Nova ignore ces anciennes valeurs et attend la prochaine valeur du compteur.
- **Cochée** : Nova utilise tout de suite l’ancienne valeur et l’indique comme retenue. Pour le délestage, elle ne peut que baisser le courant de charge. Elle ne le relève jamais et ne met jamais fin à une pause.

Exemple : votre compteur envoie une valeur toutes les 30 secondes. Avec l’option décochée, la première valeur arrive au plus 30 secondes après un redémarrage. L’option ne fait gagner que cela.

**Limite de puissance reçue** n’a pas besoin de cette option : Nova accepte une limite retenue même si la case est décochée.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#retained-measurements)
