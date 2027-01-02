# Misure

Per ogni valore, scegli una **Sorgente**:

- **MQTT**: collega prima Nova al broker, poi inserisci il nome del messaggio, detto **topic**, per esempio nova/meter/grid_power.
- **HTTP**: il tuo mittente invia il valore a Nova. Crea prima un token in **Accesso**.

Per un limite di potenza, imposta la **Potenza di rete**. Per un limite di corrente, imposta ogni fase usata. Lascia disattivati gli altri.

Dopo aver toccato **Salva**, Nova attende letture aggiornate. Nel frattempo il limite casa può mettere in pausa la ricarica o limitarla a 6 A.

[Guida completa](../../it/home-meter.md#scegliere-le-misure)
