# Valeur du compteur trop ancienne après

Après ce délai sans nouvelle valeur, Nova ne se fie plus au compteur. Il fait alors ce que vous avez choisi dans **Quand les valeurs du compteur n’arrivent plus**.

Choisissez environ **trois fois** le temps entre deux valeurs. Une valeur manquante ne gêne alors pas la charge.

- Une valeur toutes les 30 secondes : tapez 90.
- Une valeur toutes les 10 secondes : tapez 30.

Pour trouver ce temps, ouvrez **Mesures** et regardez pendant quelques minutes l’âge sur la ligne **Puissance réseau**, ou sur celle du courant si vous utilisez une limite de courant. Il repart de zéro à chaque nouvelle valeur. L’âge le plus élevé que vous voyez est le temps entre deux valeurs. S’il dépasse souvent plusieurs minutes, votre compteur n’envoie pas ses valeurs à intervalle fixe : voyez le guide.

- **Trop court** : la charge se met en pause ou passe à 6 A alors que le compteur fonctionne.
- **Trop long** : si le compteur s’arrête, Nova met plus de temps à s’en apercevoir.

**Ne laissez jamais votre domotique renvoyer la dernière valeur à intervalle régulier.** Un compteur arrêté semblerait encore fonctionner, et Nova continuerait la charge avec une ancienne valeur.

[Guide complet (en anglais)](../../load-shedding.md#the-other-settings)
