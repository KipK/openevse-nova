# MQTT

Nova reads your meter through a **broker**: a server on your network that passes messages on. It is often part of a smart home system.

Turn on **Enable MQTT**, then fill in:

- **Broker host**: its IP address, for example 192.168.1.10. With the Mosquitto add-on, it is the IP address of Home Assistant. A name ending in .local does not work.
- **Broker port**: 1883 in most homes.
- **User** and **Password**: those of the broker, if it asks for them.
- **Client id** and **Base topic for published values**: leave them empty. Nova then uses names made from its device id.

After **Save**, **Connection** should say Connected. If the last error is “The broker’s answer could not be read.”, choose **MQTT 3.1.1** under **Protocol**.

**Ignored messages** counts what Nova did not use:

- **retained**: old values kept by the broker. A few are normal.
- **unknown topic**: a message that Nova did not ask for.
- **too large**: a message that cannot be a plain number.

Next, open **Measurements** to choose the values.

[Full guide](../../en/home-meter.md#connect-to-the-broker)
