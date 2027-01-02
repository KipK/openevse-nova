[English](../en/scheduled-charging.md) · [Todos os guias](README.md)

# Carga em horas de vazio

Configure até seis períodos sem palavra-passe.

## Horas de vazio da noite

1. Abra **Definições** > **Programação** e marque **Programar a carga**.
2. Selecione os dias em que a carga deve começar. Para sexta à noite até sábado, escolha sexta-feira, defina **Início** para as 22:00 e **Fim** para as 06:00.
3. Verifique o **Fuso horário**, toque em **Guardar** e confirme a hora do carregador mostrada.
4. No ecrã **Carga**, escolha **Programado**.

![O ecrã Programação: todas as noites das 22:00 às 06:00, com arranque aleatório e objetivo de 20 kWh](../images/en/schedule.png)

Conecte o carro quando quiser. O ecrã mostra a próxima hora de início. A carga começa até um minuto depois da hora indicada e para no fim do período. Uma hora de fim igual ou anterior à de início significa que o período acaba no dia seguinte.

## Nem todos ao mesmo minuto

O **Arranque aleatório (min)** atrasa o início de cada período em alguns minutos, escolhidos ao acaso, para que nem todos os carregadores arranquem ao mesmo tempo quando começa a tarifa de vazio. Introduza o atraso máximo, até 60, e depois **Guardar**; 0 desliga-o.

Exemplo: com 30 e um período a partir das 22:00, a carga pode começar às 22:17 numa noite e às 22:04 na seguinte. O ecrã **Carga** mostra a hora real. O **Boost** continua a arrancar logo.

O período continua a terminar à mesma hora. Um período curto fica então com menos tempo, e um objetivo pode não ser atingido.

## Sol de dia, complemento à noite

Com a [carga solar](solar-charging.md) ativada, marque **Carregar com sol fora dos períodos**. Mantenha **Programado** selecionado no ecrã **Carga**.

## Termos a conhecer

**Parar num objetivo** limita a energia fornecida durante os períodos programados. Com um objetivo de 20 kWh, se o carro já tiver recebido 8 kWh desde a ligação, a carga programada pode acrescentar mais 12 kWh.

O objetivo fica definido para as cargas seguintes. O Solar e o Boost contam para o total. A carga solar pode continuar para além do objetivo, tal como **Normal** e **Boost**.

Para limitar só esta carga, use [**Esta carga**](user-guide.md#parar-esta-carga-após-um-tempo-ou-uma-energia).

## Preciso do carro já

Nos modos **Solar** ou **Programado**, toque em **Boost**, escolha uma duração (2 horas por predefinição) ou **Até desconectar o carro**, e depois toque em **Iniciar**.

O Boost respeita o limite de corrente e a limitação de consumo. Pode terminar uma pausa e remove um limite desta carga já atingido. **Parar o Boost** volta ao modo anterior sem repor a pausa. Uma falha de energia cancela o Boost.

## Hora e fuso horário

Depois de uma falha de energia, a carga programada espera que o relógio se sincronize pela Internet ou com o servidor de hora local definido na página **Rede**. O Solar e o Boost continuam a funcionar. Se a hora mostrada estiver errada, corrija o fuso horário e guarde.

[Depois de uma falha de energia](troubleshooting.md#programação-depois-de-um-corte-de-energia)
