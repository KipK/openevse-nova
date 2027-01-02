# MQTT

A **broker** továbbítja a mérőértékeket Novának. Kapcsolja be az MQTT-t, és adja meg a broker IP-címét, portját (általában **1883**), valamint a bejelentkezési adatokat, ha kell. A .local végű nevek nem működnek.

Mosquitto bővítménnyel a Home Assistant IP-címét használja.

A **Titkosított kapcsolat (TLS)** elrejti a jelszavát és az értékeket a hálózat többi résztvevője elől. Kapcsolja be, ha a broker támogatja, általában a **8883**-as porton. A kiválasztandó tanúsítvány a broker tanúsítványától függ:

- **Let’s Encrypt**: nincs szükség fájlra.
- **Más nyilvános hitelesítésszolgáltató**: annak a hitelesítésszolgáltatónak a gyökértanúsítványa.
- **Saját készítésű**: a saját hitelesítésszolgáltatójának fájlja (az útmutatóban: **ca.crt**).

Ha egy tanúsítvány már el van tárolva, Nova mást nem fogad el. Soha ne válasszon privát kulcsot tartalmazó fájlt. A broker címe a broker tanúsítványában szereplő név vagy cím legyen.

Koppintson a **Mentés** gombra. Ha a **Kapcsolat** **Csatlakozva** állapotot mutat, nyissa meg a **Mérések** oldalt.

[Teljes útmutató](../../hu/home-meter.md#csatlakozás-a-brokerhez)
