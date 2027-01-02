# Hálózati áram

Csak akkor töltse ki, ha a terheléskorlátozás fázisonként korlátozza az áramot.

Állítson be egy forrást minden fázisra, amelyet a töltő használ (MQTT-topic, például nova/meter/grid_current_l1, vagy HTTP). Minden értéknek az egész fázist le kell fednie, az autóval együtt, amperben.

Ellenőrizze, hogy az amper- és a wattértékek együtt változnak-e. A késve érkező értékek feleslegesen szüneteltethetik a töltést.

[Teljes útmutató](../../hu/home-meter.md#késve-érkező-értékek)
