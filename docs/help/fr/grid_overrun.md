# Signal de dépassement

Facultatif. Votre compteur ou votre domotique dit **ON** quand la puissance de votre abonnement est dépassée, sinon **OFF**. Il ne peut que baisser le courant.

Sans valeur du compteur au-dessus de la limite avant la fin du délai, la charge passe à 6 A. Une voiture de 7,4 kW y est au plus tard après 23 secondes, 38 avec une valeur tardive. Gardez 15 secondes. 10 laisse plus de marge en 6 kVA (18 et 28 secondes).

À 6 A, le signal ne met en pause que sans valeur récente du compteur, et alors jusqu’à sa fin, même si le compteur revient aussitôt.

Mettez la même limite pour le signal et dans Nova.

Envoyez le signal avec chaque message du compteur, actif ou non, jamais avec une temporisation qui répète le dernier état. Un ON non renvoyé dure 15 minutes au plus.

[Guide complet](../../fr/load-shedding.md#le-signal-de-dépassement)
