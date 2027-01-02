# MQTT

El **broker** reenvía las lecturas del contador a Nova. Activa MQTT e indica su dirección IP, su puerto (normalmente **1883**) y el usuario y la contraseña si los pide. Los nombres que terminan en .local no funcionan.

Con el complemento Mosquitto, usa la dirección IP de Home Assistant.

La **Conexión cifrada (TLS)** oculta tu contraseña y las lecturas a los demás de la red. Actívala si tu broker la ofrece, normalmente en el puerto **8883**. El certificado que hay que elegir depende del de tu broker:

- **Let’s Encrypt**: ninguno.
- **Otra autoridad pública**: el certificado raíz de esa autoridad.
- **Hecho por ti**: el de tu propia autoridad (el archivo **ca.crt** de la guía).

Una vez guardado un certificado, Nova no acepta ningún otro. Nunca elijas un archivo que contenga una clave. El host del broker debe ser el nombre o la dirección que figura en el certificado del broker.

Pulsa **Guardar**. Cuando **Conexión** muestre **Conectado**, abre **Medidas**.

[Guía completa](../../es/home-meter.md#conectar-al-broker)
