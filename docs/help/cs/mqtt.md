# MQTT

**Broker** přeposílá údaje elektroměru Nově. Zapněte MQTT a zadejte jeho IP adresu, port (obvykle **1883**) a přihlašovací údaje, pokud jsou potřeba. Názvy končící na .local nebudou fungovat.

S doplňkem Mosquitto použijte IP adresu Home Assistant.

**Šifrované spojení (TLS)** skryje vaše heslo a údaje před ostatními v síti. Zapněte ho, pokud ho váš broker nabízí, obvykle na portu **8883**. Volba certifikátu závisí na tom, jaký certifikát broker používá:

- **Let’s Encrypt**: žádný.
- **Jiná veřejná autorita**: kořenový certifikát této autority.
- **Vytvořený vámi**: certifikát vaší autority (soubor **ca.crt** z návodu).

Jakmile je certifikát uložen, Nova nepřijme nic jiného. Nikdy nevybírejte soubor, který obsahuje klíč. Adresa brokeru musí být název nebo adresa uvedená v certifikátu brokeru.

Klepněte na **Uložit**. Až **Připojení** ukáže **Připojeno**, otevřete **Měření**.

[Celý návod](../../cs/home-meter.md#připojení-k-brokeru)
