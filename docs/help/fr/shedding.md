# Délestage

Nova ralentit la charge ou la met en pause pour que la maison ne dépasse pas ce que votre abonnement permet. Quand la maison consomme moins, la charge accélère ou reprend toute seule.

Nova réagit après quelques secondes. Il ne remplace pas votre disjoncteur général.

Suivez ces étapes dans l’ordre :

- **MQTT** : connectez Nova à votre broker.
- **Mesures** : tapez le topic de **Puissance réseau** et vérifiez la valeur.
- **Installateur** : vérifiez **Courant maximal (A)** et **Nombre de phases**, puis enregistrez. Ce sont ceux de la borne, pas de la maison.
- **Délestage** : cochez **Activer le délestage**, remplissez au moins une limite, puis enregistrez.

Chaque limite a besoin de sa valeur dans Mesures : la puissance pour la limite de puissance, le courant pour la limite de courant. Si vous enregistrez avant l’arrivée des valeurs, la charge se met en pause ou passe à 6 A en les attendant.

Quelle limite choisir ?

- **Monophasé** : la limite de puissance suffit pour la plupart des maisons. Exemple : avec un abonnement de 9 kVA, tapez 9000 dans **Limite de puissance (W ou VA)** et ne changez pas les autres réglages.
- **Triphasé** : remplissez aussi **Limite de courant par phase (A)**, si votre compteur donne les ampères de chaque phase, car une phase peut être surchargée alors que le total semble correct.

[Guide complet (en anglais)](../../load-shedding.md#quick-setup)
