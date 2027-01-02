[English](../en/https-access.md) · [Alle handleidingen](README.md)

# Nova op je telefoon zetten

Voor snelle toegang [open je Nova](user-guide.md#je-laadpaal-opnieuw-vinden) en zet de pagina als bladwijzer.

Om de app met een eigen pictogram te installeren, heb je een **https://**-adres nodig. Begint je adres met **http://**, blijf dan je bladwijzer gebruiken, of vraag aan wie je netwerk beheert om [HTTPS in te stellen](#wat-je-nodig-hebt).

## Nova op je telefoon installeren

Open eerst je `https://`-adres.

**Android, met Chrome** (niet in een incognitotabblad):

1. Open **Instellingen** in Nova.
2. Tik op **Installeren op je telefoon** en bevestig.

Geen knop? Open het menu van Chrome en kies **Toevoegen aan startscherm**, daarna **Installeren**. De knop ontbreekt ook als Nova al is geïnstalleerd. Om de app te maken, stuurt Chrome het adres van de pagina naar Google.

**iPhone of iPad, met Safari**

1. Tik op de knop **Delen**.
2. Tik op **Zet op beginscherm**.

Had je Nova eerder al op je beginscherm gezet, via `http://`? Verwijder dat pictogram dan en installeer opnieuw.

---

## HTTPS instellen op je netwerk

Nova gebruikt HTTP. Om een HTTPS-adres te geven, draai je een **reverse proxy** op een server of router die verzoeken naar Nova doorstuurt. Vervang `nova.example.org` door je eigen domeinnaam in de voorbeelden.

### Wat je nodig hebt

- Een geldig certificaat voor de naam: de browser mag geen waarschuwing tonen.
- Een naam die alleen voor Nova dient: `https://nova.example.org/` werkt, `https://example.org/nova/` niet.

**Denk na voordat je het voor internet openzet.** Wie Nova bereikt, kan een laadbeurt starten en stoppen, en elke pagina gebruiken die [niet om het installateurswachtwoord vraagt](installation.md#kies-welke-paginas-om-het-wachtwoord-vragen): met de pagina **Firmware** open kan iemand de laadpaal overnemen. Een proxy die voor internet openstaat, moet om een eigen login vragen.

### Nova instellen

Doe dit vanaf het gewone `http://`-adres van je laadpaal.

1. Open **Instellingen** > **Netwerk** en ontgrendel met het installateurswachtwoord.
2. Typ bij **Extra hostnamen** alleen de naam, bijvoorbeeld `nova.example.org`.
3. Druk op **Opslaan** en daarna op **Nova herstarten**.

Voeg alleen namen toe die van jou zijn.

### De proxy instellen

Voor wie de proxy beheert. Hij moet:

- de headers `Host` en `Origin` behouden zoals de browser ze stuurde: Nova gebruikt ze om andere websites te weigeren;
- geen CORS-headers toevoegen (`Access-Control-…`) en `OPTIONS`-verzoeken niet zelf beantwoorden: geef ze door aan Nova. Anders kan een andere website vanuit je browser een opengezette pagina wijzigen;
- WebSocket-verbindingen doorgeven, voor de live waarden;
- verzoeken van minstens 2 MB accepteren, voor firmware-updates;
- als hij om een login vraagt, een **inlogpagina** gebruiken, en niet het wachtwoordvenster van de browser (HTTP Basic);
- geen cookies doorgeven aan Nova, die daar maar weinig ruimte voor heeft;
- om een login vragen als hij bereikbaar is vanaf internet.

Een nginx-voorbeeld om aan te passen: naam, certificaatbestanden en adres van je laadpaal. Het heeft **geen login**: voeg die van jou toe voordat je het voor internet openzet.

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

#### Als er iets niet klopt

| Wat je ziet | Waarom | Wat je doet |
|---|---|---|
| Alleen een fout met `origin_rejected` | Nova kent de naam niet, of de proxy wijzigt `Host` | Voeg de naam toe bij **Extra hostnamen** en herstart. Controleer of de proxy `Host` behoudt |
| **Geen verbinding met de laadpaal**, **De laadpaal heeft de live verbinding geweigerd** of **Resultaat onbekend**, met **Pagina opnieuw laden** | Je login bij de proxy is misschien verlopen, of de laadpaal staat uit | Druk op **Pagina opnieuw laden** en log in. Een foutpagina betekent dat de proxy de laadpaal niet kan bereiken |
| De pagina opent, maar toont nooit live waarden | De proxy geeft WebSocket niet door | Controleer de regels `Upgrade` en `Connection` |
| Een firmware-update blijft tot een minuut op 100% staan | De proxy ontvangt eerst het hele bestand | Wacht |
| Een firmware-update mislukt met `Connection reset or unexpected reply` | De proxy weigert grote verzoeken | Sta minstens 2 MB toe, of update vanaf het `http://`-adres |
| Sommige opslagacties mislukken, of de pagina toont `Unexpected EOF while reading request` | Het inlogcookie bereikt Nova | Verwijder de cookies in de proxy (`proxy_set_header Cookie "";`) |
| De browser vraagt steeds opnieuw om een wachtwoord | De proxy gebruikt het wachtwoordvenster van de browser | Gebruik een inlogpagina |
