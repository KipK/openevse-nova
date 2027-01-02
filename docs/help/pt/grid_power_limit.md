# Limite de potência recebido

Opcional. Para reduzir a potência disponível nas horas de pico, a sua automação da casa envia o limite em W ou VA.

O Nova aplica o mais baixo dos dois limites. **0 põe a carga em pausa.**

- **MQTT**: envie-o com **retain: true**.
- **HTTP**: envie-o uma vez por cada alteração.

Enquanto não chegar nenhum valor, também depois de um reinício ou de guardar o MQTT ou as Medições, aplica-se o limite de potência da **Limitação de consumo**.

[Guia completo](../../pt/home-meter.md#limite-de-potência-recebido)
