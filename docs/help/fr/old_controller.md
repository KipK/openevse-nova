# Contrôleur trop ancien

Le **contrôleur** est la carte de la borne qui gère la sécurité électrique. Nova a besoin de sa **version 8.2.3 ou plus récente**. Avec une version plus ancienne :

- **La charge peut rester bloquée** (en général jusqu’à la 8.2.0). Ce contrôleur ne sait pas surveiller sa liaison avec Nova. Par sécurité, Nova ne lance pas la charge.
- **La charge peut partir trop tôt** (jusqu’à la 8.2.1). Après une coupure de courant, une voiture branchée peut charger sans attendre Nova : sans badge, hors programmation, ou au courant maximal du contrôleur.
- **D’autres fonctions peuvent mal marcher** : Nova n’est pas testé avec ces versions.

Faites mettre à jour le contrôleur. Nova ne peut pas le faire.

[Guide complet](../../fr/installation.md#avant-dinstaller-nova)
