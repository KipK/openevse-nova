[English](../en/home-assistant.md) · [Todos os guias](README.md)

# Nova no Home Assistant

O Home Assistant pode mostrar o seu carregador e controlá-lo, se o permitir. Nada é acrescentado até o ativar.

Esta página trata de mostrar o carregador no Home Assistant. Para apenas enviar valores do contador ou do carro sem MQTT, veja [Enviar os valores por HTTP](home-meter.md#enviar-os-valores-por-http).

## Ativar

É preciso o Home Assistant com a integração **MQTT**, e o Nova [ligado ao mesmo broker](home-meter.md#ligar-ao-broker).

1. No Nova, abra **Definições** > **MQTT** com a palavra-passe do instalador.
2. Marque **Home Assistant** e toque em **Guardar**.
3. Em 30 segundos, o Home Assistant mostra um novo dispositivo em **Configuração** > **Dispositivos & serviços** > **MQTT**. Tem o nome do seu carregador.

Para controlar o carregador a partir do Home Assistant, marque também **Aceitar comandos**. **Quem puder publicar no broker pode então controlar a carga.** Mantenha o broker na sua rede doméstica, com palavra-passe. Pode também [cifrar a ligação](home-meter.md#cifrar-a-ligação).

Com a limitação de consumo ou a carga solar ligadas, leia [isto](#antes-de-alterar-uma-opção) antes de guardar.

## O cartão para o seu painel

O [**OpenEVSE Nova Card**](https://github.com/KipK/openevse-nova-card) mostra o seu carregador e controla-o a partir de um painel: estado, potência, limite de corrente, modo, Boost, limite de carga. Escolha o carregador, e o cartão encontra o resto.

<img src="../images/home-assistant-card.png" alt="O cartão: carga solar a 2,5 kW, bateria a 64 % com limite de 80 %, cursor de corrente, modo, pausa e Boost" width="320">

É preciso o Home Assistant 2026.11 ou mais recente, e uma conta de administrador para o instalar.

1. No Home Assistant, abra **Configuração** > **Marketplace** > **Adicionar a partir do link**.
2. Cole `https://github.com/KipK/openevse-nova-card`, adicione-o e depois instale o **OpenEVSE Nova Card**.
3. Recarregue a página. No seu painel, adicione o cartão **OpenEVSE Nova** e escolha o seu carregador.

Sem **Aceitar comandos**, o cartão só mostra valores. Para saber como o ler, ou se algo correr mal, veja [o guia do cartão](https://github.com/KipK/openevse-nova-card/blob/main/docs/en/guide.md).

## O que aparece

Os nomes estão em inglês, seja qual for a língua do Home Assistant. Quando o carregador não tem alimentação ou rede, todos aparecem como indisponíveis.

- **Carga**: Charge enabled, Status, Charging, Problem, Vehicle connected, Pause reason, Resumes in, Closed gates, Fault code, Controller link, Warnings, Current, Power, Voltage, Temperature, Session energy, Session charging time, Total energy, Wi-Fi signal.
- **Limites e modos**: Charging mode, Current limit, Temporary limit, Temporary limit left, Permitted current, Limited by, Installer maximum, Boost, Boost time, Session limit, Session energy limit, Session energy limit used, Session time limit, Session time limit used, Session limit reached.
- **Com a carga solar ligada**: Solar state, Solar reason, Solar hold left, Solar current, Solar power for the car, Battery power.
- **Com a limitação de consumo ligada**: Load shedding state, Load shedding reason, Load shedding current, Load shedding power limit.
- **Com uma das duas**: Grid power.
- **Com [tópicos do veículo](vehicle.md)**: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, e as duas definições Session battery limit e Session range limit.
- **Quando é exigido [um cartão](badges.md)**: Badge access, Start without badge allowed. Nunca o nome ou o número de um cartão.
- **Com a programação ligada**: In a schedule slot, Schedule goal reached, Schedule goal, Next schedule change, Schedule slots. Os períodos são alterados no Nova, não no Home Assistant.

**Charge enabled** fica desligado quando a carga está parada até que faça alguma coisa: modo Desligado, uma pausa, uma paragem por outra causa, um limite desta carga já atingido, ou um carro [à espera de Iniciar](user-guide.md#start-each-charge-yourself). Fica ligado enquanto o Nova apenas espera, por exemplo pela programação ou pelo sol.

**Current limit** é o que escolheu. **Permitted current** é o que o Nova permite agora, e **Limited by** indica o motivo. **Current** é o que o carro realmente consome.

**Total energy** pode ser adicionado ao painel de Energia.

## Um exemplo: ser avisado quando a carga para

Crie uma nova automação, abra-a em YAML e cole isto. Substitua os dois IDs de entidade pelos seus: na página do dispositivo, clique em **Charging**, depois na roda dentada, e copie o **ID da entidade**. Faça o mesmo para **Session energy**. Substitua `notify.mobile_app_my_phone` pelo seu telemóvel.

```yaml
alias: Car stopped charging
triggers:
  - trigger: state
    entity_id: binary_sensor.nova_a1b2c3_charging
    from: "on"
    to: "off"
actions:
  - action: notify.mobile_app_my_phone
    data:
      message: >
        Charging stopped: {{ states('sensor.nova_a1b2c3_session_energy') }} kWh added.
```

## Aceitar comandos

Com **Aceitar comandos** marcado, também obtém:

- **Charge enabled** passa a ser um interruptor: desligado põe em pausa, ligado retoma. Se o Nova recusar retomar, o interruptor fica desligado e **Command refused** indica o motivo. Não use uma automação que o volte a ligar sem parar: isso removeria um limite desta carga já atingido, e a carga voltaria a começar. Se o carregador tiver uma falha, confie no **Status**, e não neste interruptor. Se o carregador exigir um cartão, só começa a carregar se [iniciar sem cartão](badges.md#iniciar-sem-cartão) estiver permitido.
- Botões: **Boost until unplugged**, **Stop Boost**, **Clear session limit**.
- **Temporary limit command**: uma corrente em mA, um espaço, uma duração em segundos (de 1 minuto a 24 horas). `8000 7200` significa 8 A durante 2 horas. `0` remove-o. O relógio do carregador tem de estar definido. Este campo pode mostrar o último comando enviado, mesmo que tenha sido recusado: leia o resultado em **Temporary limit** e **Temporary limit left**.
- **Command refused**: um evento que indica porque é que um comando não foi aplicado.

Cinco valores passam a ser definições que pode alterar: **Charging mode** (uma lista), **Current limit** (de 6 A até ao máximo do instalador), **Boost time**, **Session energy limit** e **Session time limit**. Nas três últimas, `0` significa nenhum. Caso contrário, use pelo menos 15 minutos para o Boost, 1 kWh para a energia e 5 minutos para o tempo. Se o máximo do instalador for inferior a 6 A, **Current limit** não pode ser alterado.

Com [tópicos do veículo](vehicle.md), **Session battery limit** (%) e **Session range limit** (km ou mi) param a carga nesse valor. `0` significa nenhum. Um limite é recusado enquanto o Nova não tiver o valor do carro. Marcar ou desmarcar **Aceitar comandos** substitui também estes dois.

Continuam a aplicar-se os limites do Nova e do seu instalador. Nenhuma definição do instalador pode ser alterada.

**Ao marcar ou desmarcar Aceitar comandos**, estas cinco e **Charge enabled** são substituídas por novas entidades. Os nomes que lhes deu e as automações que as usam perdem-se: verifique depois as suas automações. Por isso, decida cedo.

### Um limite temporário com dois cursores

Crie um script, abra-o em YAML e cole isto. Substitua o ID pelo da sua entidade **Temporary limit command**, e `16` pelo seu máximo.

```yaml
alias: Nova temporary limit
fields:
  current:
    name: Current
    required: true
    default: 8
    selector:
      number: {min: 6, max: 16, step: 1, unit_of_measurement: A}
  duration:
    name: Duration
    required: true
    default: 60
    selector:
      number: {min: 5, max: 1440, step: 5, unit_of_measurement: min}
sequence:
  - action: text.set_value
    target:
      entity_id: text.nova_a1b2c3_temporary_limit_command
    data:
      value: "{{ (current | float * 1000) | int }} {{ (duration | float * 60) | int }}"
```

Ao executá-lo, o Home Assistant pede a corrente e a duração.

## Boas práticas

- **Um comando pode perder-se**, sem mensagem, por exemplo enquanto as definições **MQTT** estão a ser guardadas. Verifique o **Status** depois de um comando importante. Numa rede má, um comando pode também chegar até 45 segundos atrasado.
- **[Adicionar um idioma](user-guide.md#choose-your-language) interrompe o MQTT** durante 30 segundos no máximo. O carregador aparece como indisponível, e um comando enviado nesse período perde-se.
- **Não envie o mesmo limite desta carga vez após vez.** Cada vez, a contagem recomeça do zero, por isso o limite pode nunca ser atingido.
- **Não altere o modo nem o limite de corrente a toda a hora** (a cada poucos segundos ou minutos, durante o dia inteiro). Cada alteração pode ser gravada na memória do carregador, que se desgasta.
- **Se uma paragem for recusada** (**Command refused** indica `busy` ou `outcome_unknown`), verifique o **Status**. Se o carro continuar a carregar, envie-a de novo.
- Se publicar comandos por si, nunca defina `retain`. O Nova ignora os comandos retidos, mas com MQTT 3.1.1 um comando antigo pode voltar como novo, por exemplo quando dois brokers estão ligados entre si.

## Antes de alterar uma opção

Guardar as definições de **MQTT**, incluindo estas duas caixas, faz o Nova esquecer os valores do contador e voltar a ligar-se. Com a limitação de consumo ligada, a carga entra em pausa ou desce para 6 A, conforme as suas definições, até chegarem novos valores. Isto pode demorar mais de um minuto. O mesmo acontece com uma carga solar. Escolha um momento em que isso não faça diferença.

## Se o seu broker tiver regras de acesso

Pode saltar esta secção com o add-on Mosquitto e a sua configuração predefinida.

Substitua `nova/garage` pelo **Tópico base dos valores publicados** da página **MQTT**. O Nova precisa de:

- escrever em `nova/garage/#` e `homeassistant/#`;
- ler `nova/garage/set/+` (comandos) e `homeassistant/status`;
- ler os seus [tópicos de medição](home-meter.md#escolher-as-medições) e [tópicos do veículo](vehicle.md#quando-o-broker-recusa), se os usar.

Para um ficheiro de acesso do Mosquitto:

```text
user nova
topic write nova/garage/#
topic read nova/garage/set/+
topic write homeassistant/#
topic read homeassistant/status
topic read nova/meter/#
```

Se os comandos não fizerem nada, verifique se a leitura de `set/+` é permitida. O Mosquitto não dá nenhuma mensagem para isto; outros brokers fazem a página do Nova dizer `O broker não deixa passar os comandos`. As medições continuam a funcionar. Se, em vez disso, a ligação continuar a cair, desmarque as duas caixas ou corrija as regras.

Com MQTT 3.1.1, uma mensagem com mais de 512 bytes num tópico de comando corta a ligação. Se estiver retida, apague-a no broker.

Os tópicos de comando, em `nova/garage/set/`, são `mode`, `current_limit_ma`, `temporary_limit`, `boost_s`, `session_limit_wh`, `session_limit_s`, `session_limit_soc_pct`, `session_limit_range`, `charge_enabled` (envie `ON` para retomar, `OFF` para pausar), e `boost`, `stop_boost`, `clear_session_limit` (envie `PRESS`). `mode` aceita `normal`, `off`, `solar` ou `scheduled`. Os restantes aceitam um número inteiro na unidade com que o nome termina (mA, s, Wh, %), e `session_limit_range` na unidade escolhida para a autonomia (km ou milhas); `temporary_limit` aceita mA, um espaço e segundos.

## Remover tudo

1. Mantenha o MQTT ligado. Em **Definições** > **MQTT**, desmarque **Home Assistant** (e **Aceitar comandos**) e toque em **Guardar**.
2. Espere 30 segundos: o dispositivo sai do Home Assistant.

Se ficar (o carregador reiniciou entretanto), marque **Home Assistant**, guarde e depois desmarque-o e guarde de novo.

Se desligou primeiro o MQTT, mudou de broker, substituiu o carregador ou o repôs, apague o dispositivo no Home Assistant: **Configuração** > **Dispositivos & serviços** > **MQTT**, abra o dispositivo e depois **Eliminar** no seu menu.
