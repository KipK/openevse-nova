# MQTT

O **broker** envia as leituras do contador para o Nova. Ative o MQTT e introduza o endereço IP, a porta (normalmente **1883**) e os dados de início de sessão, se forem necessários. Os nomes que terminam em .local não funcionam.

Com o add-on Mosquitto, use o endereço IP do Home Assistant.

A **Ligação cifrada (TLS)** esconde a sua palavra-passe e as leituras de outras pessoas na rede. Ative-a se o seu broker a oferecer, normalmente na porta **8883**. O certificado a escolher depende do broker:

- **Let’s Encrypt**: nenhum.
- **Outra autoridade pública**: o certificado raiz dessa autoridade.
- **Criado por si**: o da sua autoridade (o ficheiro **ca.crt** no guia).

Depois de um certificado ficar guardado, o Nova não aceita nenhum outro. Nunca escolha um ficheiro que contenha uma chave. O anfitrião do broker tem de ser o nome ou o endereço escrito no certificado do broker.

Toque em **Guardar**. Quando **Ligação** mostrar **Ligada**, abra **Medições**.

[Guia completo](../../pt/home-meter.md#ligar-ao-broker)
