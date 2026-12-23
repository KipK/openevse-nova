# Continuer quand le soleil baisse

Quand il reste moins de 6 A de surplus, au passage d’un nuage par exemple, la charge continue à 6 A, en partie sur le réseau. Après cette durée sans assez de soleil, elle se met en pause. Elle repart toute seule quand le soleil revient.

Il se passe la même chose quand les valeurs du compteur n’arrivent plus.

- **300** (5 minutes) est la valeur habituelle. La borne s’enclenche alors au plus 10 fois par heure.
- **0** met en pause tout de suite, ou en moins de 15 secondes quand rien n’est acheté. La borne peut alors s’enclencher et se couper **jusqu’à 40 fois par heure**.
- **Plus long** : pour une voiture qui abandonne la charge après plusieurs pauses.

Une durée plus longue donne moins de pauses, et plus de courant acheté les jours nuageux.

[Guide complet](../../fr/solar-charging.md#nuages-arrêts-et-jours-sans-soleil)
