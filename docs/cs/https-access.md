[English](../en/https-access.md) · [Všechny návody](README.md)

# Přidání Novy do telefonu

Pro rychlý přístup [otevřete Novu](user-guide.md#jak-znovu-najít-nabíjecí-stanici) a přidejte stránku do záložek.

Pro instalaci aplikace s vlastní ikonou potřebujete adresu **https://**. Pokud vaše adresa začíná na **http://**, používejte dál záložku, nebo požádejte správce sítě, aby [nastavil HTTPS](#co-potřebujete).

## Instalace Novy do telefonu

Nejdřív otevřete adresu `https://`.

**Android, s Chrome** (ne v anonymní záložce):

1. Otevřete v Nově **Nastavení**.
2. Stiskněte **Nainstalovat do telefonu** a potvrďte.

Tlačítko chybí? Otevřete nabídku Chrome a zvolte **Přidat na plochu**, potom **Instalovat**. Tlačítko se také neobjeví, když je Nova už nainstalovaná. Aby Chrome aplikaci sestavil, pošle adresu stránky Googlu.

**iPhone nebo iPad, se Safari**

1. Klepněte na tlačítko **Sdílet**.
2. Klepněte na **Přidat na plochu**.

Pokud jste Novu dříve přidali na plochu přes `http://`, odstraňte tu ikonu a instalujte znovu.

---

## Nastavení HTTPS ve vaší síti

Nova používá HTTP. Abyste získali adresu HTTPS, spusťte na serveru nebo routeru **reverzní proxy**, která přeposílá požadavky Nově. V příkladech nahraďte `nova.example.org` vlastním doménovým názvem.

### Co potřebujete

- Platný certifikát pro ten název: prohlížeč nesmí hlásit žádné varování.
- Název používaný jen pro Novu: `https://nova.example.org/` funguje, `https://example.org/nova/` nefunguje.

**Než ji zpřístupníte z internetu, dobře to zvažte.** Kdo se k Nově dostane, může nabíjení spouštět a zastavovat a používat každou stránku, která [nevyžaduje heslo](installation.md#které-stránky-se-ptají-na-heslo). Pokud je přístupná stránka **Firmware**, může nabíjecí stanici převzít. Proxy přístupná z internetu musí vyžadovat vlastní přihlášení.

### Nastavení Novy

Postupujte z obvyklé adresy `http://` vaší nabíjecí stanice.

1. Otevřete **Nastavení** > **Síť** a odemkněte instalatérským heslem.
2. V **Další názvy hostitele** zadejte jen název, například `nova.example.org`.
3. Stiskněte **Uložit** a potom **Restartovat Novu**.

Přidávejte jen názvy, které ovládáte.

### Nastavení proxy

Pro toho, kdo proxy spravuje. Musí:

- zachovat hlavičky `Host` a `Origin` tak, jak je prohlížeč poslal: Nova je používá k odmítnutí jiných webů;
- nepřidávat hlavičky CORS (`Access-Control-…`) a neodpovídat sama na požadavky `OPTIONS`: předávejte je Nově. Jinak by jiný web mohl přes váš prohlížeč měnit nastavení na stránkách bez hesla;
- předávat spojení WebSocket kvůli živým hodnotám;
- přijímat požadavky o velikosti aspoň 2 MB kvůli aktualizacím firmware;
- pokud se přihlašuje, používat **přihlašovací stránku**, ne okno hesla prohlížeče (HTTP Basic);
- nepředávat Nově cookies, protože na ně má velmi málo místa;
- vyžadovat přihlášení, pokud je dosažitelná z internetu.

Příklad pro nginx k přizpůsobení: název, soubory certifikátu a adresa vaší nabíjecí stanice. Nemá **žádné přihlášení**: než ji zpřístupníte z internetu, přidejte své.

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

#### Když něco nevypadá dobře

| Co vidíte | Proč | Co dělat |
|---|---|---|
| Jen chyba `origin_rejected` | Nova název nezná, nebo proxy mění `Host` | Přidejte název do **Další názvy hostitele** a restartujte. Zkontrolujte, že proxy zachovává `Host` |
| **Spojení s nabíjecí stanicí přerušeno**, **Nabíjecí stanice odmítla živé připojení** nebo **Výsledek není znám**, s tlačítkem **Znovu načíst stránku** | Přihlášení k proxy mohlo vypršet, nebo je nabíjecí stanice vypnutá | Stiskněte **Znovu načíst stránku** a přihlaste se. Chybová stránka znamená, že proxy nedosáhne nabíjecí stanice |
| Stránka se otevře, ale nikdy neukáže živé hodnoty | Proxy nepředává WebSocket | Zkontrolujte řádky `Upgrade` a `Connection` |
| Aktualizace firmware zůstane na 100 % až minutu | Proxy nejdřív přijme celý soubor | Počkejte |
| Aktualizace firmware selže s `Spojení resetováno nebo neočekávaná odpověď` | Proxy odmítá velké požadavky | Povolte aspoň 2 MB, nebo aktualizujte z adresy `http://` |
| Některá uložení selhávají nebo stránka ukazuje `Neočekávaný konec při čtení požadavku` | Přihlašovací cookie se dostane až k Nově | Odstraňte cookies v proxy (`proxy_set_header Cookie "";`) |
| Prohlížeč se znovu a znovu ptá na heslo | Proxy používá okno hesla prohlížeče | Použijte přihlašovací stránku |
