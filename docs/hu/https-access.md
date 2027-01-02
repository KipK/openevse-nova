[English](../en/https-access.md) · [Minden útmutató](README.md)

# Nova hozzáadása a telefonhoz

A gyors eléréshez [nyissa meg Novát](user-guide.md#találja-meg-újra-a-töltőjét), és tegye könyvjelzőbe az oldalt.

Az alkalmazást a saját ikonjával az **https://** címmel telepítheti. Ha a címe **http://**-tel kezdődik, használja tovább a könyvjelzőt, vagy kérje meg azt, aki a hálózatát kezeli, hogy [állítsa be a HTTPS-t](#mire-van-szükség).

## Nova telepítése a telefonra

Előbb nyissa meg az `https://` címet.

**Androidon, Chrome böngészővel** (nem inkognitó lapon):

1. Nyissa meg a **Beállítások** oldalt Novában.
2. Nyomja meg a **Telepítés a telefonra** gombot, majd erősítse meg.

Nincs gomb? Nyissa meg a Chrome menüjét, és válassza a **Főképernyőhöz adás** lehetőséget, majd a **Telepítés** gombot. A gomb akkor is hiányzik, ha Nova már telepítve van. Az alkalmazás elkészítéséhez a Chrome az oldal címét elküldi a Google-nek.

**iPhone vagy iPad, Safari böngészővel**

1. Koppintson a **Megosztás** gombra.
2. Koppintson a **Főképernyőhöz adás** pontra.

Ha korábban `http://` címen már hozzáadta Novát a főképernyőhöz, törölje azt az ikont, és telepítse újra.

---

## HTTPS beállítása a hálózaton

Nova HTTP-t használ. HTTPS-cím biztosításához futtasson egy **fordított proxyt** egy szerveren vagy routeren, amely továbbítja a kéréseket Novának. A példákban cserélje le a `nova.example.org` nevet a saját domain nevére.

### Mire van szükség

- Érvényes tanúsítvány a névhez: a böngészőnek nem szabad figyelmeztetést mutatnia.
- Csak Nova számára használt név: a `https://nova.example.org/` jó, a `https://example.org/nova/` nem.

**Gondolja át, mielőtt megnyitja az internet felé.** Aki eléri Novát, indíthat és leállíthat töltést, és használhatja az összes olyan oldalt, amely [nem kér jelszót](installation.md#melyik-oldal-kérjen-jelszót). Ha a **Firmware** oldal jelszó nélkül elérhető, átvehetik a töltő irányítását. Az internetre nyitott proxynak saját bejelentkezést kell kérnie.

### Nova beállítása

Ezt a töltő szokásos `http://` címéről végezze.

1. Nyissa meg a **Beállítások** > **Hálózat** oldalt, és oldja fel a telepítői jelszóval.
2. A **További gépnevek** mezőbe csak a nevet írja be, például `nova.example.org`.
3. Nyomja meg a **Mentés** gombot, majd a **Nova újraindítása** gombot.

Csak olyan neveket adjon meg, amelyek felett Önnek van ellenőrzése.

### A proxy beállítása

A proxy üzemeltetőjének. A proxynak:

- meg kell őriznie a `Host` és az `Origin` fejlécet úgy, ahogy a böngésző küldte: Nova ezek alapján utasítja el a többi weboldalt;
- nem adhat hozzá CORS-fejléceket (`Access-Control-…`), és nem válaszolhat maga az `OPTIONS` kérésekre: ezeket továbbítsa Novának. Különben egy másik weboldal az Ön böngészőjéből módosíthatna egy jelszó nélkül elérhető oldalt;
- továbbítania kell a WebSocket-kapcsolatokat az élő értékekhez;
- legalább 2 MB-os kéréseket kell fogadnia a firmware-frissítésekhez;
- ha bejelentkezést kér, használjon **bejelentkező oldalt**, ne a böngésző jelszóablakát (HTTP Basic);
- ne továbbítson sütiket Novának, amelynek nagyon kevés hely jut rájuk;
- kérjen bejelentkezést, ha az internetről is elérhető.

Egy nginx-példa, amelyet a saját adataihoz igazíthat: a név, a tanúsítványfájlok és a töltője címe. **Nincs benne bejelentkezés**: az internetre nyitás előtt adja hozzá a sajátját.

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

#### Ha valami nem stimmel

| Mit lát | Az ok | Mit tegyen |
|---|---|---|
| Csak egy hiba jelenik meg: `origin_rejected` | Nova nem ismeri a nevet, vagy a proxy módosítja a `Host` fejlécet | Adja hozzá a nevet a **További gépnevek** mezőben, majd indítsa újra. Ellenőrizze, hogy a proxy megtartja a `Host` fejlécet |
| **Nincs kapcsolat a töltővel**, **A töltő elutasította az élő kapcsolatot** vagy **Az eredmény ismeretlen**, az **Oldal újratöltése** gombbal | A proxy bejelentkezése lejárhatott, vagy a töltő ki van kapcsolva | Nyomja meg az **Oldal újratöltése** gombot, és jelentkezzen be. Ha hibaoldal jelenik meg, a proxy nem éri el a töltőt |
| Az oldal megnyílik, de élő értékeket soha nem mutat | A proxy nem továbbítja a WebSocketet | Ellenőrizze az `Upgrade` és a `Connection` sorokat |
| A firmware-frissítés legfeljebb egy percig 100%-on áll | A proxy előbb a teljes fájlt fogadja | Várjon |
| A firmware-frissítés a `Connection reset or unexpected reply` hibával meghiúsul | A proxy visszautasítja a nagy kéréseket | Engedjen legalább 2 MB-ot, vagy frissítsen az `http://` címről |
| Egyes mentések meghiúsulnak, vagy az oldal az `Unexpected EOF while reading request` szöveget mutatja | A bejelentkezési süti eljut Novához | Távolítsa el a sütiket a proxyban (`proxy_set_header Cookie "";`) |
| A böngésző újra és újra jelszót kér | A proxy a böngésző jelszóablakát használja | Használjon bejelentkező oldalt |
