# Controller troppo vecchio

Il **controller** è la scheda della wallbox che gestisce la sicurezza elettrica. Nova ha bisogno della **versione 8.2.3 o successiva**. Con una versione più vecchia:

- **La ricarica può restare bloccata** (di solito fino alla 8.2.0). Questo controller non può controllare il suo collegamento con Nova. Per sicurezza, Nova non avvia la ricarica.
- **La ricarica può partire troppo presto** (fino alla 8.2.1). Dopo un’interruzione di corrente, un’auto collegata può caricare senza attendere Nova: senza badge, fuori dalla programmazione, oppure alla corrente massima del controller.
- **Altre funzioni potrebbero non funzionare bene**: Nova non è testato con queste versioni.

Fai aggiornare il controller. Nova non può farlo.

[Guida completa](../../it/installation.md#prima-di-installare-nova)
