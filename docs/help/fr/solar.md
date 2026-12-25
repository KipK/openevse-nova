# Charge solaire

En mode **Solaire**, la voiture charge avec l’électricité solaire que la maison n’utilise pas, entre 6 A et votre limite de charge. 6 A, c’est environ 1 400 W en monophasé, 4 100 W en triphasé.

Réglez dans cet ordre :

- envoyez les mesures du compteur à Nova (**MQTT**, puis **Mesures**) ;
- vérifiez le courant maximal et le nombre de phases dans **Installateur** ;
- activez la charge solaire, choisissez **Ce que Nova suit** et la batterie, puis **Enregistrer** ;
- choisissez **Solaire** sur l’écran de charge.

**Vérifiez le sens.** Comparez « partent vers le réseau » ou « viennent du réseau » avec le compteur. Puis chargez en mode **Normal**, par soleil régulier, et attendez une nouvelle valeur : il doit partir moins vers le réseau, ou en venir plus. Si c’est l’inverse, changez le signe là où la valeur est envoyée (avec l’automatisation Linky solaire, échangez apparent_power et injected_v_a). S’il ne bouge pas, le compteur ne voit pas la voiture (avec une batterie, regardez-la aussi).

La charge démarre après environ une minute de soleil régulier. Un départ, et le retour du soleil après un nuage, demandent de nouvelles valeurs de chaque mesure utilisée : jusqu’à 2 minutes quand l’une n’arrive que toutes les 60 secondes.

Après avoir désactivé le solaire, vérifiez sur l’écran **Charge** que la voiture charge, sinon **Reprendre** : une charge juste démarrée peut rester en pause.

[Guide complet](../../fr/solar-charging.md#réglage-rapide)
