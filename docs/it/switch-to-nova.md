[English](../en/switch-to-nova.md) · [Tutte le guide](README.md)

# Passare a Nova

La tua wallbox OpenEVSE ha già una pagina web? Puoi installarci Nova dal browser. Non c’è niente da aprire o smontare, e puoi [tornare indietro](#torna-al-firmware-originale).

**Le tue impostazioni attuali non vengono trasferite.** Annotale prima di iniziare.

[Funziona con la mia wallbox?](#funziona-con-la-mia-wallbox) · [Cosa cambia](#cosa-cambia) · [Installa Nova](#installa-nova) · [Torna indietro](#torna-al-firmware-originale) · [Via USB](#installa-nova-via-usb)

## Funziona con la mia wallbox?

Apri la pagina attuale della wallbox, poi **Settings** (Impostazioni) > **Firmware**. Guarda due righe:

| Riga | Ti serve |
|---|---|
| **Device Build Environment** (ambiente di build del dispositivo) | `openevse_wifi_v1` oppure `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** (firmware OpenEVSE) | **8.2.3 o successiva** |

I nomi possono variare un po’ da una versione all’altra.

- **Un altro nome sulla prima riga?** Nova non è adatto. È il caso delle wallbox con un grande schermo touch a colori o con una presa di rete (Ethernet).
- **Un numero più basso sulla seconda?** Fai prima aggiornare il controller della wallbox. [Ecco perché](installation.md#prima-di-installare-nova).

## Cosa cambia

Ritrovi le cose principali, a volte con un altro nome:

| Prima | In Nova |
|---|---|
| Eco mode (modalità Eco), Solar Divert (deviazione solare) | [Modalità **Solare**](solar-charging.md) |
| Current Shaper (limitatore di corrente) | [**Limite casa**](load-shedding.md) |
| Charge Manager (gestore di ricarica), timer rules (regole del timer) | [Modalità **Programmata**](scheduled-charging.md) |
| Session limit (limite di sessione) | [Limite in tempo, energia, batteria o autonomia](user-guide.md#fermare-questa-ricarica-dopo-un-tempo-o-unenergia) |
| RFID badges (badge RFID) | [Badge](badges.md), da aggiungere di nuovo |
| OpenEVSE integration of Home Assistant (integrazione OpenEVSE di Home Assistant) | [Discovery via MQTT](home-assistant.md), con una scheda propria |

**Nova non offre** OCPP, Emoncms, il collegamento diretto a un account Tesla, la condivisione della corrente tra più wallbox, o l’HTTPS integrato. Se non puoi fare a meno di una di queste funzioni, tieni il firmware originale.

**Le tue automazioni vanno rifatte.** La vecchia integrazione Home Assistant, i topic MQTT e l’API non funzionano con Nova.

## Installa Nova

### 1. Annota le tue impostazioni

Bastano gli screenshot:

- la corrente massima, e se la wallbox è monofase o trifase;
- il nome e la password del tuo Wi-Fi;
- l’indirizzo e il nome utente del tuo broker MQTT, e i topic del contatore;
- i tuoi orari di ricarica.

Lo storico delle tue ricariche non viene trasferito. Scaricalo prima se vuoi conservarlo.

### 2. Scarica Nova

Nella [pagina delle release di Nova](https://github.com/KipK/openevse-nova/releases), prendi il file `.bin` **senza** `usb` nel nome. Lo stesso file va bene per ogni wallbox supportata.

### 3. Installalo

1. **Scollega l’auto.**
2. Sulla pagina attuale della wallbox, apri **Settings** (Impostazioni) > **Firmware**.
3. Sotto **Firmware update** (aggiornamento del firmware), scegli il file, poi premi **Install firmware** (installa firmware).
4. Aspetta due minuti **senza togliere la corrente**. La vecchia pagina smette di rispondere: è normale.

### 4. Configura la wallbox

Compare una nuova rete Wi-Fi, `nova-` seguito da sei caratteri. La sua password è `openevse`. Collegati e segui la [prima configurazione](installation.md#prima-configurazione).

> **Imposta la corrente massima corretta del circuito**, quella che hai annotato. Chiedi al tuo elettricista se non sei sicuro.

Poi rimetti ciò che usavi: [contatore](home-meter.md), [limite casa](load-shedding.md#configurazione-rapida), [solare](solar-charging.md#configurazione-rapida), [programmazione](scheduled-charging.md), [badge](badges.md#aggiungere-un-badge).

Per conservare il totale dell’energia, apri **Settings** (Impostazioni) > **Energy counter** (Contatore di energia) e premi **Import the controller total** (Importa il totale del controller).

### 5. Prova

Collega l’auto e avvia una ricarica. Controlla nella schermata **Ricarica** che **Massimo consentito** sia quello che ti aspetti.

### Nessuna rete `nova-`?

| Cosa vedi | Cosa è successo | Cosa fare |
|---|---|---|
| La vecchia pagina risponde ancora | Il file non è stato installato | Controlla il file e riprova |
| Torna una rete `OpenEVSE_` | Nova non è partito, la wallbox ha rimesso il firmware vecchio | Collegati a quella rete, con password `openevse`, e inserisci di nuovo le tue impostazioni. Poi puoi riprovare |
| Nulla di nulla dopo 5 minuti | La wallbox potrebbe non essersi riavviata | Spegni il suo interruttore per un minuto, poi riaccendi. Se non torna niente, resta la [USB](#installa-nova-via-usb) |

## Torna al firmware originale

Le impostazioni di Nova vanno perse: [salvale in un file](installation.md#salvare-e-ripristinare-le-impostazioni) se potresti tornare indietro.

1. Scarica il firmware originale dalla [sua pagina delle release](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Prendi quello che avevi: `openevse_wifi_v1.bin`, oppure `openevse_wifi_v1_16mb.bin`.
2. **Scollega l’auto.** Nova rifiuta l’installazione mentre è collegata.
3. In Nova, apri **Impostazioni** > **Firmware** e scegli questo file.
4. Premi **Controlla l’installazione**. Nova ti avvisa che questo firmware viene da un altro progetto: conferma.
5. Aspetta la rete `OpenEVSE_`, con password `openevse`, e configura di nuovo la wallbox.

Il firmware originale ha proprie protezioni e limiti: controlla la corrente massima prima di caricare.

## Installa Nova via USB

Utile solo per una scheda nuova, oppure se la wallbox non risponde più.

> **Pericolo: tensione di rete.** La scheda Wi-Fi è dentro la wallbox. Un elettricista qualificato deve spegnere l’interruttore e poi estrarre la scheda **prima** che venga collegata a un computer.

Ti servono un adattatore USB-seriale a **3,3 V** e il programma [esptool](https://github.com/espressif/esptool).

**1. Scopri quale scheda hai.** Ha 4 MB oppure 16 MB di memoria:

```bash
esptool flash_id
```

Guarda la riga **Detected flash size**.

**2. Prendi il file corrispondente** nella [pagina delle release di Nova](https://github.com/KipK/openevse-nova/releases):

| Detected flash size | File il cui nome finisce con |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Installalo.** Sostituisci il nome del file con il tuo:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Tutto ciò che è sulla scheda viene cancellato**, impostazioni comprese. Rimetti la scheda al suo posto, riaccendi l’alimentazione, poi fai la [prima configurazione](installation.md#prima-configurazione).

**Hai messo il file da 4 MB su una scheda da 16 MB?** Nova funziona, ma tiene tre lingue aggiunte invece di tutte. Solo una nuova installazione via USB lo cambia: un aggiornamento dalla pagina non cambia mai come viene divisa la memoria. Il file da 16 MB non entra su una scheda da 4 MB: esptool lo rifiuta.
