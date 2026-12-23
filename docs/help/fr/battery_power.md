# Puissance de la batterie

La puissance de la batterie de la maison, en W ou VA (pas en kW). Tapez le **topic**, pas un nombre. Exemple : nova/meter/battery_power.

- **Positive** : la batterie alimente la maison.
- **Négative** : la batterie se charge.

Vérifiez : la ligne de **Mesures** doit dire « fournit » ou « se charge » comme le fait votre batterie. Si c’est l’inverse, changez le signe là où la valeur est envoyée.

Quand elle est nécessaire :

- **La voiture d’abord** : obligatoire. Sans elle, la charge solaire ne démarre pas.
- **La batterie d’abord** : facultative. Avec elle, Nova réagit plus vite quand la batterie alimente la maison.

Sinon, laissez vide.

Envoyez-la à intervalle fixe, et seulement tant que la batterie donne des nouvelles. Une ancienne valeur tromperait Nova.

[Guide complet](../../fr/home-meter.md#puissance-de-la-batterie)
