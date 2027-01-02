# Tensão

Opcional. Sem leitura, o Nova usa a tensão definida em **Instalação elétrica**.

Envie a **tensão por fase no carregador**, através de um tópico MQTT, como nova/meter/grid_voltage, ou por HTTP. Para um carregador de 230 V, evite a leitura de 400 V entre fases. Para um carregador de 240 V, evite uma leitura de tomada de 120 V.

Uma leitura baixa pode fazer com que a limitação de consumo deixe passar mais potência do que o limite da sua alimentação.

[Guia completo](../../pt/home-meter.md#tensão)
