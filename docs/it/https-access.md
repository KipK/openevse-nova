[English](../en/https-access.md) · [Tutte le guide](README.md)

# Aggiungere Nova al telefono

Per un accesso rapido, [apri Nova](user-guide.md#find-your-charger-again) e salva la pagina nei preferiti.

Per installare l’app con una sua icona, serve un indirizzo **https://**. Se il tuo indirizzo inizia con **http://**, continua a usare il preferito, oppure chiedi a chi gestisce la tua rete di [configurare HTTPS](#di-cosa-hai-bisogno).

## Installare Nova sul telefono

Apri prima il tuo indirizzo `https://`.

**Android, con Chrome** (non in una scheda in incognito):

1. Apri **Impostazioni** in Nova.
2. Premi **Installa sul telefono**, poi conferma.

Nessun pulsante? Apri il menu di Chrome e scegli **Aggiungi a schermata Home**, poi **Installa**. Il pulsante non compare nemmeno quando l’app è già installata. Per creare l’app, Chrome invia a Google l’indirizzo della pagina.

**iPhone o iPad, con Safari**

1. Tocca il pulsante **Condividi**.
2. Tocca **Aggiungi alla schermata Home**.

Se avevi già aggiunto Nova alla schermata Home tramite `http://`, elimina quell’icona e installa di nuovo.

---

## Configurare HTTPS sulla tua rete

Nova usa HTTP. Per avere un indirizzo HTTPS, fai girare un **reverse proxy** su un server o sul router, che inoltra le richieste a Nova. Negli esempi, sostituisci `nova.example.org` con il tuo nome di dominio.

### Di cosa hai bisogno

- Un certificato valido per il nome: il browser non deve mostrare alcun avviso.
- Un nome usato solo per Nova: `https://nova.example.org/` funziona, `https://example.org/nova/` no.

**Pensaci bene prima di aprirlo a Internet.** Chiunque raggiunga Nova può avviare e fermare una ricarica, e usare ogni pagina che [non chiede la password](installation.md#scegliere-quali-pagine-chiedono-la-password): con **Firmware** accessibile, può prendere il controllo della wallbox. Un proxy aperto a Internet deve chiedere un proprio login.

### Configurare Nova

Fallo dal solito indirizzo `http://` della wallbox.

1. Apri **Impostazioni** > **Rete** e sblocca con la password installatore.
2. In **Nomi host extra**, scrivi solo il nome, per esempio `nova.example.org`.
3. Premi **Salva**, poi **Riavvia Nova**.

Aggiungi solo nomi che controlli.

### Configurare il proxy

Per chi gestisce il proxy. Deve:

- mantenere le intestazioni `Host` e `Origin` come le ha inviate il browser: Nova le usa per rifiutare altri siti;
- non aggiungere intestazioni CORS (`Access-Control-…`) e non rispondere lui stesso alle richieste `OPTIONS`, ma passarle a Nova. Altrimenti un altro sito potrebbe modificare una pagina aperta nel tuo browser;
- inoltrare le connessioni WebSocket, per i valori in tempo reale;
- accettare richieste di almeno 2 MB, per gli aggiornamenti del firmware;
- se chiede un login, usare una **pagina di login**, non la finestra della password del browser (HTTP Basic);
- non inoltrare i cookie a Nova, che ha pochissimo spazio per quelli;
- chiedere un login se è raggiungibile da Internet.

Ecco un esempio nginx da adattare: nome, file dei certificati e indirizzo della tua wallbox. **Non ha un login**: aggiungilo prima di aprirlo a Internet.

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name nova.example.org;

    ssl_certificate     /etc/nginx/certs/nova.example.org.pem;
    ssl_certificate_key /etc/nginx/certs/nova.example.org.key;

    # Firmware updates are larger than the 1 MB that nginx allows by default.
    client_max_body_size 2m;

    location / {
        proxy_pass http://192.168.1.50;    # the address of your charger
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Cookie "";
    }
}
```

#### Se qualcosa non va

| Cosa vedi | Perché | Cosa fare |
|---|---|---|
| Solo un errore con `origin_rejected` | Nova non conosce il nome, oppure il proxy cambia `Host` | Aggiungi il nome in **Nomi host extra** e riavvia. Controlla che il proxy mantenga `Host` |
| **Nessun collegamento con la wallbox**, **La wallbox ha rifiutato la connessione in diretta** oppure **Esito sconosciuto**, con **Ricarica la pagina** | Il login del proxy potrebbe essere scaduto, oppure la wallbox è spenta | Premi **Ricarica la pagina** e accedi. Una pagina di errore significa che il proxy non raggiunge la wallbox |
| La pagina si apre ma non mostra mai i valori in tempo reale | Il proxy non inoltra WebSocket | Controlla le righe `Upgrade` e `Connection` |
| Un aggiornamento del firmware resta al 100% fino a un minuto | Il proxy riceve prima tutto il file | Attendi |
| Un aggiornamento del firmware fallisce con `Connection reset or unexpected reply` | Il proxy rifiuta le richieste grandi | Consenti almeno 2 MB, oppure aggiorna dall’indirizzo `http://` |
| Alcuni salvataggi falliscono, oppure la pagina mostra `Unexpected EOF while reading request` | Il cookie di login arriva a Nova | Rimuovi i cookie nel proxy (`proxy_set_header Cookie "";`) |
| Il browser chiede la password di continuo | Il proxy usa la finestra della password del browser | Usa una pagina di login |
