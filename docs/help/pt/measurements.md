# Medições

Para cada valor, escolha uma **Origem**:

- **MQTT**: ligue primeiro o Nova ao broker, depois introduza o nome da mensagem, chamado **tópico**, por exemplo nova/meter/grid_power.
- **HTTP**: o seu remetente envia o valor ao Nova. Crie primeiro um token em **Acesso**.

Para um limite de potência, configure a **Potência da rede elétrica**. Para um limite de corrente, configure cada fase usada. Deixe os outros desativados.

Depois de tocar em **Guardar**, o Nova espera por leituras recentes. Entretanto, a limitação de consumo pode pôr a carga em pausa ou limitá-la a 6 A.

[Guia completo](../../pt/home-meter.md#escolher-as-medições)
