# Ce que Nova suit

**Puissance envoyée au réseau** est le choix habituel : votre compteur montre le surplus qui part vers le réseau.

**Puissance solaire pour la voiture** est une puissance que la voiture peut utiliser, envoyée par votre domotique ou votre installation solaire. Nova la prend telle quelle.

Lequel choisir :

- **Vous voyez le surplus partir vers le réseau** : Puissance envoyée au réseau.
- **Vous envoyez au réseau, mais le compteur transmis à Nova ne le montre pas** : Puissance solaire pour la voiture, avec la production des panneaux. La maison n’est pas retirée.
- **Envoi limité à moins de 1 380 W** (4 140 W en triphasé) : Puissance envoyée au réseau, avec assez de puissance réseau acceptée pour combler l’écart.
- **La batterie d’abord et un envoi limité à moins de 1 580 W** (4 340 W en triphasé) : la puissance réseau acceptée ne sert pas. Choisissez Puissance solaire pour la voiture, calculée par votre domotique.
- **Rien ne part jamais vers le réseau** : sans batterie et sans puissance réseau acceptée, la charge ne démarre jamais avec le chiffre du réseau. Votre domotique doit calculer la puissance disponible et l’envoyer comme Puissance solaire pour la voiture. Avec une batterie, retirez ce qu’elle doit recevoir d’abord.

Si l’envoi est limité ou nul, n’envoyez pas la production : les panneaux sont bridés.

[Guide complet](../../fr/solar-charging.md#quel-choix-pour-votre-maison)
