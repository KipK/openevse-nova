[English](../en/scheduled-charging.md) · [Tutte le guide](README.md)

# Ricarica con tariffe fuori picco

Imposta fino a sei fasce orarie senza password.

## Ore notturne convenienti

1. Apri **Impostazioni** > **Programmazione** e spunta **Programma la ricarica**.
2. Seleziona i giorni in cui la ricarica deve iniziare. Per il venerdì sera fino al sabato mattina, scegli venerdì, imposta **Inizio** alle 22:00 e **Fine** alle 06:00.
3. Controlla il **Fuso orario**, tocca **Salva** e verifica l’orario della wallbox mostrato.
4. Nella schermata **Ricarica**, scegli **Programmata**.

![La pagina Programmazione: ogni notte dalle 22:00 alle 06:00, con avvio casuale e obiettivo di 20 kWh](../images/en/schedule.png)

Collega l’auto quando vuoi. La schermata mostra il prossimo orario di avvio. La ricarica parte entro un minuto dall’orario indicato e si ferma alla fine della fascia. Un orario di fine uguale o precedente a quello di inizio significa che la fascia finisce il giorno dopo.

## Non tutti nello stesso minuto

**Avvio casuale (min)** ritarda l’inizio di ogni fascia di qualche minuto, scelto a caso, così non tutte le wallbox partono insieme quando iniziano le tariffe fuori picco. Inserisci il ritardo massimo, fino a 60, poi **Salva**; 0 lo disattiva.

Esempio: con 30 e una fascia dalle 22:00, la ricarica può partire alle 22:17 una notte e alle 22:04 la notte dopo. La schermata **Ricarica** mostra l’orario reale. **Boost** parte comunque subito.

La fascia finisce comunque alla stessa ora. Una fascia breve lascia quindi meno tempo, e un obiettivo potrebbe non essere raggiunto.

## Sole di giorno, completamento di notte

Con la [ricarica solare](solar-charging.md) attiva, spunta **Ricarica con il sole fuori dalle fasce**. Lascia selezionata **Programmata** nella schermata **Ricarica**.

## Termini da conoscere

**Fermati a un obiettivo** limita l’energia fornita durante le fasce programmate. Con un obiettivo di 20 kWh, se l’auto ha già ricevuto 8 kWh dal collegamento, la ricarica programmata può aggiungerne altri 12.

L’obiettivo resta impostato per le sessioni future. La ricarica solare e Boost contano nel totale. La ricarica solare può andare oltre l’obiettivo, come possono farlo **Normale** e **Boost**.

Per limitare solo questa sessione, usa [**Questa ricarica**](user-guide.md#fermare-questa-ricarica-dopo-un-tempo-o-unenergia).

## Mi serve l’auto adesso

In modalità **Solare** o **Programmata**, tocca **Boost**, scegli una durata (2 ore per impostazione predefinita) oppure **Fino allo scollegamento**, poi tocca **Avvia**.

Boost rispetta il limite di corrente e il limite casa. Può togliere una pausa e cancella un limite di questa ricarica già raggiunto. **Ferma il Boost** torna alla modalità precedente senza ripristinare la pausa. Un’interruzione di corrente annulla Boost.

## Ora e fuso orario

Dopo un’interruzione di corrente, la ricarica programmata attende che l’orologio si sincronizzi via Internet o con il server dell’ora locale impostato nella pagina **Rete**. La ricarica solare e Boost funzionano comunque. Se l’orario mostrato è sbagliato, correggi il fuso orario e salva.

[Dopo un’interruzione di corrente](troubleshooting.md#programmazione-dopo-uninterruzione-di-corrente)
