[English](../en/badges.md) · [Tutte le guide](README.md)

# Ricaricare con un badge

Se la tua wallbox ha un lettore di badge, puoi riservare la ricarica a chi ha un badge. All’inizio l’accesso è libero: nessuno ha bisogno di un badge.

Il badge da solo basta per avviare, fermare e riprendere la ricarica, anche senza Wi-Fi.

## Ogni giorno

| Vorrei… | Cosa fare |
|---|---|
| Ricaricare | Avvicina il badge, poi collega l’auto entro un minuto. Oppure collega prima l’auto, poi avvicina il badge |
| Fermare | Avvicina lo stesso badge |
| Riprendere | Avvicinalo di nuovo |

Tieni il badge sul lettore per circa un secondo. Tra due avvicinamenti, allontanalo per almeno tre secondi. Un badge lasciato sul lettore conta una sola volta.

Esempio: la sera Anna collega l’auto in modalità **Programmata** e avvicina il badge. La ricarica parte da sola alle 22:00. Se alle 21:00 cambia idea, avvicina di nuovo il badge e non parte nulla.

- La modalità scelta viene rispettata: in **Solare** o **Programmata**, l’auto attende il sole o l’orario previsto. In **Spento**, un badge non avvia nulla.
- Dopo un arresto, la wallbox attende 30 secondi prima di ripartire. Non devi avvicinare di nuovo il badge.
- Se la casa consuma troppa potenza, il [limite casa](load-shedding.md) fa attendere l’auto. Poi riparte da sola.
- Mentre l’auto di Anna carica, il badge di Marc non fa nulla.
- Se un [limite per questa ricarica](user-guide.md#fermare-questa-ricarica-dopo-un-tempo-o-unenergia) ha fermato l’auto, avvicinare il badge toglie il limite e riavvia la ricarica.

**Devi avvicinare di nuovo il badge** dopo che l’auto è stata scollegata, e dopo un’interruzione di corrente, un aggiornamento o un riavvio della wallbox. Quindi dopo un’interruzione di corrente di notte, l’auto attende il tuo badge. Il consenso dato con [**Avvia**](user-guide.md#avviare-ogni-ricarica-da-solo) per una ricarica è diverso: dopo un’interruzione di corrente non viene richiesto di nuovo.

## Aggiungere un badge

1. Apri **Impostazioni** > **Accesso** e inserisci la [password installatore](installation.md#la-password-installatore).
2. Sotto **Badge**, scrivi un nome, per esempio “Anna”, poi premi **Aggiungi badge**.
3. Lo schermo della wallbox mostra `Aggiungi badge`. Avvicina il badge al lettore entro un minuto: lì compare `Badge aggiunto`, e nella pagina **Badge aggiunto.**.
4. Spunta **Richiedi un badge per ricaricare**.

Puoi memorizzare fino a 16 badge. Per eliminarne uno, premi **Rimuovi**. Se quel badge ha avviato la ricarica in corso, la ricarica si ferma. Finché è richiesto un badge, ne deve restare almeno uno.

**Spuntare la casella ferma la ricarica in corso.** Poi avvicina un badge per riprenderla.

Di solito un telefono non può fare da badge: ogni volta invia un numero diverso.

## Avvia senza badge

Hai dimenticato il badge? Con **Consenti l’avvio senza badge dalla pagina web o da MQTT**, la schermata **Ricarica** offre **Avvia senza badge** quando un’auto è collegata. All’inizio l’opzione è disattivata.

**Chiunque sia sulla tua rete può allora avviare la ricarica**, anche dal Wi-Fi della wallbox stessa. Lo può fare anche Home Assistant, se hai spuntato [**Accetta i comandi**](home-assistant.md#accetta-i-comandi): [la scheda](home-assistant.md#la-scheda-per-la-tua-dashboard) mostra allora lo stesso pulsante.

Questo permesso vale per l’auto collegata. La ricarica successiva richiede un badge, oppure un altro **Avvia senza badge**. Qualsiasi badge memorizzato può fermare questa ricarica.

Senza questa opzione, chiunque può comunque mettere in pausa dalla pagina, e riprendere una ricarica che un badge aveva già autorizzato.

## Cosa dice la wallbox

| Schermata Ricarica | Schermo della wallbox | Cosa fare |
|---|---|---|
| **Avvicina il badge per ricaricare.** | `Avvicina badge` | Avvicina il tuo badge |
| **Badge sconosciuto.** | `Badge ignoto` | Questo badge non è memorizzato: aggiungilo |
| **Il lettore di badge non risponde.** | `Errore RFID` | Vedi sotto |

Mentre aggiungi un badge, lo schermo della wallbox può anche mostrare `Badge gia noto` (questo badge è già nell’elenco) oppure `Non aggiunto` (aggiungilo di nuovo).

Lo schermo della wallbox mostra questi testi solo se [Nova vi scrive](user-guide.md#lo-schermo-della-wallbox).

## Se il lettore smette di rispondere

La ricarica in corso continua. Non può partire nessuna nuova ricarica, nemmeno con **Avvia senza badge**.

Finché non viene riparato, deseleziona **Richiedi un badge per ricaricare** in **Impostazioni** > **Accesso**. I tuoi badge restano memorizzati.

Se la pagina dice che le impostazioni dei badge sono danneggiate, premi **Disattiva la protezione**, poi aggiungi di nuovo i tuoi badge.

## Da sapere

- **Un badge si può copiare.** Impedisce a un passante di usare la tua wallbox, ma non è una serratura ad alta sicurezza.
- Nova non mostra né invia mai il numero di un badge. I nomi compaiono solo nella pagina **Accesso**.
