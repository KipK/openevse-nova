# Mesures

Nova ne mesure pas votre maison. C’est votre compteur qui le fait, et votre domotique (par exemple Home Assistant) envoie les valeurs à Nova par MQTT. Home Assistant ne le fait pas tout seul : il lui faut une automatisation, c’est la recette A du guide.

Un **topic** est le nom sous lequel une valeur est envoyée, par exemple nova/meter/grid_power. Chaque topic porte un simple nombre, comme 1240, sans unité ni autre texte.

Dans chaque ligne utile, tapez le topic exactement comme il est envoyé :

- Une limite de puissance dans Délestage a besoin de **Puissance réseau**.
- Une limite de courant a besoin du courant de chaque phase utilisée par la borne.
- **Tension** et **Limite de puissance reçue** sont facultatives.

Laissez les autres lignes vides.

Faites les réglages dans cet ordre : **MQTT**, puis **Mesures**, puis **Délestage**.

Quand vous enregistrez, Nova oublie les valeurs et en attend de nouvelles. Si le délestage est activé, la charge se met en pause ou passe à 6 A en attendant. Cela peut prendre plus d’une minute.

[Guide complet (en anglais)](../../mqtt-meter-recipe.md#choose-the-measurements)
