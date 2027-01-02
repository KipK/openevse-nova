# MQTT

The **broker** forwards meter readings to Nova. Enable MQTT and enter its IP address, port (usually **1883**) and login details if required. Names ending in .local won’t work.

With the Mosquitto add-on, use the IP address of Home Assistant.

**Encrypted connection (TLS)** hides your password and readings from others on the network. Turn it on if your broker offers it, usually on port **8883**. With a certificate that you made yourself, choose the certificate of your authority (the file **ca.crt** in the guide). Never choose a file that holds a key. The broker host must be the name or address written in the broker’s certificate.

Tap **Save**. When **Connection** shows **Connected**, open **Measurements**.

[Full guide](../../en/home-meter.md#connect-to-the-broker)
