# MQTT

Il **broker** inoltra a Nova le letture del contatore. Attiva MQTT e inserisci il suo indirizzo IP, la porta (di solito **1883**) e i dati di accesso, se richiesti. I nomi che finiscono con .local non funzionano.

Con l’add-on Mosquitto, usa l’indirizzo IP di Home Assistant.

La **Connessione cifrata (TLS)** nasconde la tua password e le letture agli altri della rete. Attivala se il tuo broker la offre, di solito sulla porta **8883**. Il certificato da scegliere dipende da quello del broker:

- **Let’s Encrypt**: nessuno.
- **Un’altra autorità pubblica**: il certificato radice di quell’autorità.
- **Creato da te**: quello della tua autorità (il file **ca.crt** nella guida).

Una volta memorizzato un certificato, Nova non accetta altro. Non scegliere mai un file che contiene una chiave. Il nome host del broker deve essere il nome o l’indirizzo scritto nel certificato del broker.

Tocca **Salva**. Quando **Connessione** mostra **Connesso**, apri **Misure**.

[Guida completa](../../it/home-meter.md#collegare-il-broker)
