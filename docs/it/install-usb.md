[English](../en/install-usb.md) · [Tutte le guide](README.md)

# Installa Nova via USB

Per una scheda nuova, o per una wallbox che non risponde più. Se la tua wallbox mostra la sua pagina web, non ti serve l’USB: [aggiornala dalla pagina](user-guide.md#aggiorna-nova), oppure [passa a Nova dal firmware originale](switch-to-nova.md#installa-nova).

> **Pericolo: tensione di rete.** La scheda Wi-Fi è dentro la wallbox. Un elettricista qualificato deve spegnere l’interruttore e poi estrarre la scheda **prima** di collegarla a un computer.

Questa pagina riguarda la scheda **OpenEVSE WiFi V1**: senza schermo a colori e senza presa di rete. Nova non funziona sulle altre.

## Due modi per installare

| | Nuova installazione | Aggiornamento |
|---|---|---|
| Per | Una scheda nuova, un altro firmware, una scheda che non si avvia | Una scheda che ha già Nova |
| Le tue impostazioni | **Tutte cancellate**, Wi-Fi compreso | Mantenute |
| File da prendere | Termina con `usb-4mb.bin` o `usb-16mb.bin` | Quello senza `usb` nel nome |

Se non sei sicuro, prova prima l’aggiornamento: non cancella nessuna impostazione. Se Nova continua a non avviarsi, fai una nuova installazione.

## Collega la scheda

Ti servono un computer e un adattatore USB-seriale. **Imposta l’adattatore a 3,3 V.** Il pin di alimentazione della scheda accetta anche 5 V, se il tuo adattatore dà solo quella tensione.

1. Collega l’adattatore alla scheda: TX a RX, RX a TX, massa (GND) a massa, e l’alimentazione.
2. Metti la scheda in modalità installazione: **tieni premuto il pulsante `GPIO0`**, premi e rilascia `RESET`, poi rilascia `GPIO0`.

Se il computer non riceve risposta, ripeti il passo 2. Potrebbe servire prima di ogni comando.

## Con il browser

Il modo più semplice, senza installare nulla: apri la **[pagina di installazione di Nova](https://kipk.github.io/openevse-nova/install/)** in Chrome, Edge o Opera su un computer. Riconosce la memoria della scheda, prende i file giusti e ti propone entrambi i modi.

1. Spunta la casella di sicurezza, poi premi **Scegli la porta e collegati** e scegli la porta del tuo adattatore.
2. Scegli **Aggiorna, mantieni le mie impostazioni** oppure **Nuova installazione**.
3. Attendi **Fatto** senza scollegare nulla: circa quattro minuti al massimo.

Per collegarti di nuovo, rimetti prima la scheda in modalità installazione.

## Con i comandi

### 1. Installa esptool

[esptool](https://github.com/espressif/esptool) è lo strumento del produttore del chip. Usa la versione 5 o successiva:

- **Windows, Mac, Linux**: scaricalo dalla [pagina delle release di esptool](https://github.com/espressif/esptool/releases), decomprimilo e apri un terminale nella sua cartella;
- **oppure con Python**: `pip install esptool`.

Se l’hai scaricato, scrivi `.\esptool` invece di `esptool` su Windows, e `./esptool` su Mac e Linux.

### 2. Controlla la scheda

```bash
esptool flash-id
```

Leggi la riga **Detected flash size**: `4MB` o `16MB`. Se esptool sceglie la porta sbagliata, aggiungi la tua: `esptool --port COM5 flash-id` su Windows, `esptool --port /dev/ttyUSB0 flash-id` su Linux.

### 3. Installa

Scarica il file dalla [pagina delle release di Nova](https://github.com/KipK/openevse-nova/releases) e, nei comandi qui sotto, sostituisci il nome del file con quello del tuo.

**Nuova installazione: tutto ciò che è sulla scheda viene cancellato.**

Per una scheda da 4 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Per una scheda da 16 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Aggiornamento: le tue impostazioni vengono mantenute.** Gli stessi due comandi per entrambe le schede, in quest’ordine:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

Il primo scrive Nova. Il secondo dice alla scheda di avviare questa versione, non quella che aveva prima.

Controlla gli indirizzi prima di premere Invio: un file nel posto sbagliato impedisce alla scheda di avviarsi. In tal caso puoi sempre fare una nuova installazione.

## Rimetti a posto la scheda

1. Scollega l’adattatore.
2. Con l’interruttore ancora spento, l’elettricista rimette la scheda, chiude la wallbox e poi accende l’alimentazione.
3. Dopo una nuova installazione, fai la [prima configurazione](installation.md#prima-configurazione). Dopo un aggiornamento, apri Nova come al solito.

## Se qualcosa va storto

| Quello che vedi | Cosa fare |
|---|---|
| `Failed to connect`, o nessuna risposta | Rimetti la scheda in modalità installazione. Controlla che TX e RX siano incrociati |
| La porta è occupata o non si trova | Chiudi gli altri programmi che la usano. Prova un altro cavo USB: alcuni portano solo corrente |
| Il cavo si è staccato durante la scrittura | Ricomincia la stessa installazione. Non si rompe nulla in modo definitivo |
| Il file da 16 MB viene rifiutato | La scheda ha 4 MB: usa il file `usb-4mb.bin` |
| Una scheda da 16 MB conserva solo tre lingue aggiunte | Ha il file da 4 MB. Solo una nuova installazione con il file `usb-16mb.bin` cambia questo |
