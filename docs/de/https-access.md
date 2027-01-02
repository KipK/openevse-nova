[English](../en/https-access.md) · [Alle Anleitungen](README.md)

# Nova auf Ihrem Handy hinzufügen

Für einen schnellen Zugriff [öffnen Sie Nova](user-guide.md#die-wallbox-wiederfinden) und legen Sie ein Lesezeichen für die Seite an.

Um die App mit eigenem Symbol zu installieren, brauchen Sie eine **https://**-Adresse. Beginnt Ihre Adresse mit **http://**, verwenden Sie weiter Ihr Lesezeichen oder bitten Sie die Person, die Ihr Netzwerk verwaltet, [HTTPS einzurichten](#was-sie-brauchen).

## Nova auf Ihrem Handy installieren

Öffnen Sie zuerst Ihre `https://`-Adresse.

**Android, mit Chrome** (nicht im Inkognito-Tab):

1. Öffnen Sie **Einstellungen** in Nova.
2. Drücken Sie **Auf meinem Telefon installieren** und bestätigen Sie.

Kein Knopf? Öffnen Sie das Menü von Chrome und wählen Sie **Zum Startbildschirm hinzufügen**, dann **Installieren**. Die Schaltfläche fehlt auch, wenn Nova bereits installiert ist. Um die App zu erstellen, sendet Chrome die Adresse der Seite an Google.

**iPhone oder iPad, mit Safari**

1. Tippen Sie auf die Schaltfläche **Teilen**.
2. Tippen Sie auf **Zum Home-Bildschirm**.

Hatten Sie Nova vorher über `http://` auf den Startbildschirm gelegt, entfernen Sie dieses Symbol und installieren Sie erneut.

---

## HTTPS in Ihrem Netzwerk einrichten

Nova verwendet HTTP. Um eine HTTPS-Adresse bereitzustellen, betreiben Sie einen **Reverse-Proxy** auf einem Server oder Router, der Anfragen an Nova weiterleitet. Ersetzen Sie in den Beispielen `nova.example.org` durch Ihren eigenen Domainnamen.

### Was Sie brauchen

- Ein gültiges Zertifikat für den Namen: Der Browser darf keine Warnung zeigen.
- Einen Namen, der nur für Nova dient: `https://nova.example.org/` funktioniert, `https://example.org/nova/` nicht.

**Überlegen Sie genau, bevor Sie Nova aus dem Internet erreichbar machen.** Wer Nova erreicht, kann eine Ladung starten und stoppen und jede Seite nutzen, die [kein Passwort verlangt](installation.md#wählen-sie-welche-seiten-nach-dem-passwort-fragen). Ist **Firmware** offen, kann diese Person die Wallbox übernehmen. Ein Proxy, der aus dem Internet erreichbar ist, muss seine eigene Anmeldung verlangen.

### Nova einrichten

Tun Sie dies über die übliche `http://`-Adresse Ihrer Wallbox.

1. Öffnen Sie **Einstellungen** > **Netzwerk** und entsperren Sie mit dem Installateur-Passwort.
2. Tragen Sie unter **Zusätzliche Hostnamen** nur den Namen ein, zum Beispiel `nova.example.org`.
3. Drücken Sie **Speichern** und dann **Nova neu starten**.

Tragen Sie nur Namen ein, die Ihnen gehören.

### Den Proxy einrichten

Für die Person, die den Proxy betreibt. Er muss:

- die Header `Host` und `Origin` so weitergeben, wie der Browser sie sendet: Nova prüft sie, um andere Webseiten abzuweisen;
- keine CORS-Header (`Access-Control-…`) hinzufügen und `OPTIONS`-Anfragen nicht selbst beantworten, sondern sie an Nova weiterleiten. Sonst könnte eine andere Webseite eine geöffnete Seite in Ihrem Browser verändern;
- WebSocket-Verbindungen für die Live-Werte durchlassen;
- Anfragen von mindestens 2 MB annehmen, für Firmware-Updates;
- bei einer Anmeldung eine **Anmeldeseite** verwenden, nicht das Passwortfenster des Browsers (HTTP Basic);
- keine Cookies an Nova weitergeben, da Nova dafür kaum Platz hat;
- eine Anmeldung verlangen, wenn er aus dem Internet erreichbar ist.

Ein nginx-Beispiel zum Anpassen: Name, Zertifikatsdateien und Adresse Ihrer Wallbox. Es hat **keine Anmeldung**: Fügen Sie Ihre eigene hinzu, bevor Sie Nova aus dem Internet erreichbar machen.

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

#### Wenn etwas nicht stimmt

| Was Sie sehen | Warum | Was zu tun ist |
|---|---|---|
| Nur ein Fehler mit `origin_rejected` | Nova kennt den Namen nicht, oder der Proxy ändert `Host` | Tragen Sie den Namen unter **Zusätzliche Hostnamen** ein und starten Sie neu. Prüfen Sie, ob der Proxy `Host` unverändert lässt |
| **Keine Verbindung zur Wallbox**, **Die Wallbox hat die Live-Verbindung abgelehnt** oder **Ergebnis unbekannt**, mit **Seite neu laden** | Ihre Anmeldung am Proxy ist vielleicht abgelaufen, oder die Wallbox ist aus | Drücken Sie **Seite neu laden** und melden Sie sich an. Eine Fehlerseite bedeutet, dass der Proxy die Wallbox nicht erreicht |
| Die Seite öffnet sich, zeigt aber nie Live-Werte | Der Proxy lässt WebSocket nicht durch | Prüfen Sie die Zeilen `Upgrade` und `Connection` |
| Ein Firmware-Update bleibt bis zu einer Minute bei 100 % stehen | Der Proxy empfängt zuerst die ganze Datei | Warten Sie |
| Ein Firmware-Update schlägt mit `Connection reset or unexpected reply` fehl | Der Proxy lehnt große Anfragen ab | Erlauben Sie mindestens 2 MB, oder aktualisieren Sie über die `http://`-Adresse |
| Manche Speichervorgänge scheitern, oder die Seite zeigt `Unexpected EOF while reading request` | Das Anmelde-Cookie erreicht Nova | Entfernen Sie die Cookies im Proxy (`proxy_set_header Cookie "";`) |
| Der Browser fragt immer wieder nach einem Passwort | Der Proxy nutzt das Passwortfenster des Browsers | Verwenden Sie eine Anmeldeseite |
