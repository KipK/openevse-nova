# Segnale di superamento del limite

Facoltativo. Il tuo contatore o la tua domotica dice **ON** quando viene superata la potenza impegnata, altrimenti **OFF**. Può solo abbassare la corrente.

Se entro il ritardo nessun valore del contatore supera il limite, la ricarica scende a 6 A. Un’auto da 7,4 kW vi arriva dopo al massimo 23 secondi, 38 con un valore in ritardo. Lascia 15 secondi. Con 10 si ha più margine su 6 kVA (18 e 28 secondi).

A 6 A, il segnale mette in pausa la ricarica solo in assenza di valori recenti del contatore, e poi fino a quando torna OFF, anche se il contatore riprende subito.

Usa lo stesso limite per il segnale e in Nova.

Invia il segnale con ogni messaggio del contatore, sia ON sia OFF, mai con un timer che ripete l’ultimo stato. Un ON non inviato di nuovo vale al massimo 15 minuti.

[Guida completa](../../it/load-shedding.md#il-segnale-di-superamento-del-limite)
