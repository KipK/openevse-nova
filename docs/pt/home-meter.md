[English](../en/home-meter.md) · [Todos os guias](README.md)

# Ligar o contador de eletricidade ao Nova

Este guia destina-se a quem configura a automação da casa. Para perceber a carga sem alterar definições, veja a [Limitação de consumo](load-shedding.md) ou a [Carga solar](solar-charging.md).

> Verifique as leituras antes de ativar a limitação de consumo ou a carga solar.

A automação da casa pode enviar leituras de duas formas: por **MQTT**, ou por **HTTP** (sem broker). Em **Definições**, use a palavra-passe do instalador para [ligar o MQTT](#ligar-ao-broker) ou [criar um token para HTTP](#enviar-os-valores-por-http), e depois [escolher as medições](#escolher-as-medições). Verifique se as leituras chegam com regularidade antes de passar à **Limitação de consumo** ou à **Solar**.

## Que exemplo se adapta à sua instalação?

- [Contadores que já publicam números por MQTT](#contadores-que-enviam-sozinhos)
- [Linky com o Home Assistant](#automação-no-home-assistant) e [alterações para painéis solares](#linky-com-painéis-solares)
- [Bateria da casa ou painéis solares com o Home Assistant](#enviar-valores-da-bateria-e-dos-painéis-a-partir-do-home-assistant)
- [Solar com exportação zero](#exportação-zero)
- [Enviar por HTTP, sem MQTT](#enviar-os-valores-por-http)
- [Um contador que indica “limite ultrapassado”](#enviar-o-sinal-de-excesso-do-limite)

O **MQTT** permite aos dispositivos trocar mensagens. O **broker** encaminha-as. Cada leitura tem um nome, o seu **tópico**, como `nova/meter/grid_power`. O broker guarda as mensagens **retidas** e volta a enviá-las quando há ligação.

## Ligar ao broker

1. Abra **Definições** > **MQTT** e marque **Ligar MQTT**.
2. Introduza o **Anfitrião do broker (endereço IP ou nome DNS, não .local)**, por exemplo `192.168.1.10`, e a **Porta do broker** (`1883` na maioria das casas). Com o add-on Mosquitto, o anfitrião é o endereço do Home Assistant.
3. Preencha **Utilizador** e **Palavra-passe** se o broker as pedir.
4. Deixe os outros campos como estão e toque em **Guardar**. Mais tarde, se mudar o endereço ou a porta do broker, introduza a palavra-passe outra vez (ou apague-a): o Nova não a envia sozinho para um endereço novo.

A **Ligação** deve mostrar `Ligada`. Se o **Último erro** disser `A resposta do broker não pode ser lida.`, escolha **MQTT 3.1.1** em **Protocolo**.

## Cifrar a ligação

Sem cifra, alguém da sua rede pode ler a palavra-passe do broker e as suas leituras. Ative a cifra se outras pessoas usarem a sua rede, ou se o broker não estiver em sua casa. Numa rede doméstica em que confia, pode dispensá-la. O broker tem de oferecer **TLS 1.3**. O add-on Mosquitto do Home Assistant oferece, depois de ter um certificado.

O Nova verifica o certificado do broker antes de ligar. O que entrega ao Nova depende da origem desse certificado:

| Certificado do broker | Ficheiro a escolher no Nova |
|---|---|
| Let’s Encrypt | nenhum |
| Outra autoridade pública (ZeroSSL, Sectigo, DigiCert…) | o certificado **raiz** dessa autoridade |
| Criado por si | o certificado da sua própria autoridade, `ca.crt` abaixo |

Depois de entregar um certificado, o Nova não aceita mais nenhum: os certificados Let’s Encrypt são então recusados, até o remover.

**Se o seu broker já tem um certificado Let’s Encrypt** (por exemplo, o do endereço do seu Home Assistant): no Nova, introduza esse nome como anfitrião do broker, marque **Ligação cifrada (TLS)**, introduza outra vez a palavra-passe MQTT, se tiver uma (a porta muda), e toque em **Guardar**. Não há ficheiro a escolher. Esse nome tem também de levar ao seu broker a partir da rede de casa.

**Se o certificado vier de outra autoridade pública**: transfira o certificado raiz no site dessa autoridade. Por vezes vem com o seu certificado, com um nome como `root` ou `CA`. No Nova, faça como para o Let’s Encrypt, e escolha também este ficheiro antes de tocar em **Guardar**. Tem de conter um só certificado: `fullchain.pem`, por exemplo, contém vários e é recusado. Quando renovar o certificado do broker, nada muda no Nova enquanto a raiz for a mesma.

**Se não, crie o seu próprio certificado.** Precisa de um computador com OpenSSL 3, por exemplo um computador Linux. No Windows, use o Git Bash, instalado com o Git para Windows, e escreva primeiro `export MSYS_NO_PATHCONV=1`. No macOS, instale `openssl@3` com o Homebrew e escreva `$(brew --prefix openssl@3)/bin/openssl` em vez de `openssl`. Neste exemplo, o broker está em `192.168.1.10`: coloque o seu próprio endereço. Para um nome, escreva `DNS:` e o nome em vez de `IP:` e o endereço.

1. Numa pasta vazia, execute estes dois comandos. O primeiro cria a sua própria **autoridade**, o segundo o certificado do broker, assinado por ela. Ambos valem dez anos.

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My home authority" -keyout ca.key -out ca.crt
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 -subj "/CN=My broker" -addext "subjectAltName=IP:192.168.1.10" -addext "basicConstraints=critical,CA:FALSE" -CA ca.crt -CAkey ca.key -keyout mqtt-key.pem -out mqtt-cert.pem
```

2. Copie `mqtt-cert.pem` e `mqtt-key.pem` para a pasta `ssl` do Home Assistant.
3. Nas definições do add-on Mosquitto, defina **certfile** como `mqtt-cert.pem` e **keyfile** como `mqtt-key.pem`, e depois reinicie o add-on. Não substitua outros ficheiros da pasta `ssl`: o Home Assistant pode usá-los.
4. No Nova, abra **Definições** > **MQTT**. O anfitrião do broker tem de ser exatamente o endereço ou o nome do passo 1. Marque **Ligação cifrada (TLS)**: a porta passa para `8883`. Por isso, introduza outra vez a palavra-passe MQTT, se tiver uma. Escolha o ficheiro `ca.crt` e toque em **Guardar**.

Guarde o `ca.key` num lugar seguro, e não o copie para lado nenhum: quem o tiver pode imitar o seu broker. Os ficheiros cujo nome contém `key` continuam secretos, e o Nova nunca os pede.

**Entregue ao Nova a autoridade (`ca.crt`), e não o certificado do broker.** Assim, pode renovar o certificado do broker sem mexer no Nova. Se só tiver um certificado do broker que se assinou a si próprio, o Nova aceita também esse ficheiro, até ser renovado.

Convém saber:

- O Nova aceita chaves **ECDSA P-256 ou P-384** e chaves **RSA** de 2048 a 4096 bits. Aceita um certificado por ficheiro, em PEM ou DER.
- O broker tem de enviar uma cadeia curta: o seu certificado e uma ou duas autoridades, cerca de 4 000 bytes no total. O Nova recusa uma cadeia mais longa.
- Para verificar datas, o Nova precisa da hora. Sem Internet, veja o servidor de hora na página **Rede**.
- Alterar ou remover o certificado exige a palavra-passe do instalador, mesmo que a página MQTT esteja aberta. Para desligar a cifra, introduza outra vez a palavra-passe MQTT.
- Se deixar toda a gente abrir a página MQTT (**Acesso**), qualquer pessoa da sua rede pode alterar as definições do broker.
- Se o Nova reiniciar repetidamente depois de ligar a cifra, pare o broker e depois desligue a cifra no Nova.

## O que enviar

**Um número simples por tópico** (exceto o [sinal de excesso do limite](#enviar-o-sinal-de-excesso-do-limite)): `1240` ou `230.5`. Sem unidade, sem texto, sem JSON, sem vírgula decimal. Qualquer outra coisa aparece como erro.

| Linha em **Medições** | Valor |
|---|---|
| **Potência da rede elétrica** | potência de toda a casa, com o carro, em W ou VA. Positiva quando retira potência da rede, negativa quando a envia |
| **Corrente da rede L1** (com uma fase: **Corrente da fase onde está ligado o carregador**) | amperes nessa fase, com o carro |
| **Corrente da rede L2**, **Corrente da rede L3** | só em trifásico |
| **Potência da bateria** (carga solar com bateria da casa) | veja [Potência da bateria](#potência-da-bateria) |
| **Potência solar para o carro** (carga solar) | veja [Potência solar para o carro](#potência-solar-para-o-carro) |
| **Tensão** (opcional) | volts, veja [Tensão](#tensão) |
| **Limite de potência recebido** (opcional) | veja [Limite de potência recebido](#limite-de-potência-recebido) |
| **Sinal de excesso do limite** (opcional) | `ON` ou `OFF`, e não um número: veja [Enviar o sinal de excesso do limite](#enviar-o-sinal-de-excesso-do-limite) |

Um limite de potência precisa da **Potência da rede elétrica**. Um limite de corrente precisa da corrente de cada fase usada pelo carregador. Deixe as outras linhas vazias.

**Watts, e não quilowatts.** Para 1,24 kW, envie `1240`. Se enviar `1.24`, a limitação de consumo nunca abranda a carga.

**W ou VA.** Alguns contadores, como o Linky francês, indicam VA. Envie-o tal como é: o Nova conta 1 VA como 1 W. Para a limitação de consumo, isto fica do lado da prudência. Para a carga solar nem sempre: o que envia para a rede pode parecer maior do que é. Sem bateria, ou com **O carro primeiro**, está bem. Com **A bateria primeiro**, o Nova precisa de um valor em W, ou da [correção](#linky-com-painéis-solares). Se tiver um contador em W, prefira-o.

**Envie a intervalos fixos**, mesmo quando o valor não muda, por exemplo a cada 30 segundos. Caso contrário, o Nova pensa que o contador parou.

**Nunca use um temporizador que reenvie o último valor.** Um contador morto pareceria vivo, e o Nova continuaria a carregar com números antigos. Um temporizador só é seguro se verificar primeiro que o sensor ainda comunica, como [aqui](#enviar-valores-da-bateria-e-dos-painéis-a-partir-do-home-assistant).

## Escolher as medições

1. Abra **Definições** > **Medições**.
2. Em cada linha de que precisa, escolha a **Origem**: **MQTT**, e depois escreva o tópico em **Tópico MQTT**, exatamente como é enviado; ou [**HTTP**](#enviar-os-valores-por-http). Deixe as outras em **Desligado**. Algumas linhas estão em **Outras medições**. Pode misturar as duas.
3. Toque em **Guardar**. O Nova esquece os valores e espera por novos. Com a limitação de consumo ligada, a carga entra em pausa ou desce para 6 A entretanto.

Cada linha mostra então o último valor e a sua idade, por exemplo `A casa consome 1 240 W da rede elétrica`. Verifique: ligue uma chaleira, e a potência deve subir cerca de 2 000 W. Se o sentido estiver invertido, altere o sinal onde o valor é enviado.

As **Mensagens ignoradas** incluem leituras retidas, tópicos desconhecidos e mensagens demasiado grandes. Algumas mensagens retidas na ligação são normais.

## Automação no Home Assistant

O Home Assistant não envia valores por si: precisa de uma automação. Esta é para um contador Linky lido por um ZLinky através do zigbee2mqtt. Executa-se sempre que o contador envia uma mensagem, e só então.

Substitua `zigbee2mqtt/zlinky` pelo tópico do seu dispositivo, e verifique os nomes dos valores na sua página no zigbee2mqtt:

```yaml
alias: Nova meter feed
description: Republish the ZLinky values to Nova as raw numbers.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - repeat:
      for_each:
        - key: apparent_power # three-phase Linky in standard mode: total_apparent_power
          topic: nova/meter/grid_power
          factor: 1 # -1 if the direction is wrong, 1000 if your meter sends kW
        - key: rms_current
          topic: nova/meter/grid_current_l1
        - key: rms_voltage
          topic: nova/meter/grid_voltage
        # Three-phase Linky only:
        # - key: rms_current_ph_b
        #   topic: nova/meter/grid_current_l2
        # - key: rms_current_ph_c
        #   topic: nova/meter/grid_current_l3
      sequence:
        - if:
            - condition: template
              value_template: "{{ trigger.payload_json.get(repeat.item.key) is number }}"
          then:
            - action: mqtt.publish
              data:
                topic: "{{ repeat.item.topic }}"
                payload: "{{ (trigger.payload_json[repeat.item.key] * (repeat.item.factor | default(1))) | round(3) }}"
                qos: 0
                retain: false
```

- **Sinal e unidade**: altere o `factor` apenas na potência da rede, nunca na tensão ou na corrente. Use `-1000` para kW e sentido invertido em simultâneo.
- **Linky trifásico em modo padrão**: `apparent_power` é só a fase 1. Substitua-o por `total_apparent_power`, senão a limitação de consumo verá cerca de um terço do que a casa consome.
- **Painéis solares**: a potência aparente do Linky mostra apenas o que retira. Veja [Linky com painéis solares](#linky-com-painéis-solares).
- **Mantenha `retain: false`**, e deixe desligada a opção `retain` do dispositivo zigbee2mqtt.
- **Valores antigos**: com a opção `cache_state` do zigbee2mqtt (ligada por predefinição), cada mensagem repete todos os valores. Se um deixar de se atualizar enquanto os outros continuam, o Nova não o consegue distinguir.
- **Sensores seus**: defina [`force_update: true`](https://www.home-assistant.io/integrations/sensor.mqtt/) e use um gatilho `state`, para que o mesmo valor volte a ser enviado.

## Contadores que enviam sozinhos

Um contador que envia números simples por MQTT não precisa de automação da casa: basta escrever o seu tópico no Nova. Exemplo para um Shelly Gen1: `shellies/<id>/emeter/0/power`.

O zigbee2mqtt também pode enviar cada valor no seu próprio tópico. No seu `configuration.yaml`:

```yaml
advanced:
  output: attribute_and_json
```

Depois, use tópicos como `zigbee2mqtt/zlinky/apparent_power` (trifásico em modo padrão: `total_apparent_power`) ou `zigbee2mqtt/zlinky/rms_current`. Um ZLinky lê alguns valores só a cada 600 segundos, a menos que altere o seu `measurement_poll_interval`: verifique que cada valor que usa chega cerca de a cada 30 segundos. Não use só `attribute`: o Home Assistant deixaria de se atualizar. Esta definição aplica-se a todos os seus dispositivos Zigbee e quase duplica as suas mensagens. Mantenha os tópicos curtos (52 caracteres no máximo): renomeie o dispositivo se for preciso.

## Linky com painéis solares

Para a carga solar, a **Potência da rede elétrica** precisa de um só valor com sinal: o que retira **menos** o que envia. Nunca envie os dois em dois tópicos.

Com um ZLinky no zigbee2mqtt, o que retira é `apparent_power` e o que envia é `injected_v_a`. Na [automação acima](#automação-no-home-assistant), apague as três linhas de `apparent_power` (`key`, `topic`, `factor`), para que só uma automação envie a **Potência da rede elétrica**. Depois, acrescente esta:

```yaml
alias: Nova solar meter feed
description: Send drawn minus sent power of a Linky to Nova.
mode: queued
max: 10
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
actions:
  - if:
      - condition: template
        value_template: >
          {{ trigger.payload_json.get('apparent_power') is number
             and trigger.payload_json.get('injected_v_a') is number }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_power
          payload: "{{ trigger.payload_json.apparent_power - trigger.payload_json.injected_v_a }}"
          qos: 0
          retain: false
```

- Verifique na página do dispositivo que os dois valores existem. Só existem com o Linky em modo padrão. Ambos têm de chegar cerca de a cada 30 segundos: veja `measurement_poll_interval` [nas definições do contador](#contadores-que-enviam-sozinhos).
- **Linky trifásico**: use `total_apparent_power` para o que retira. `apparent_power` é só a fase 1.
- **A bateria primeiro, sem contador em W**: subtraia 300 ao que envia. Substitua as linhas de `payload` por:

```yaml
          payload: >
            {{ trigger.payload_json.apparent_power
               - ([trigger.payload_json.injected_v_a - 300, 0] | max) }}
```

  Se o sistema de bateria tiver uma leitura própria da rede, em W com sinal, envie essa como **Potência da rede elétrica** em vez desta.

## Potência da bateria

Um valor em W: **positivo** quando a bateria alimenta a casa, **negativo** quando carrega. É também o sinal que o Home Assistant usa no seu painel de energia. Se o seu sensor fizer o contrário, altere o sinal. Para kW, multiplique por 1000.

Se a sua bateria ou inversor enviar por si um número simples por MQTT, basta escrever o seu tópico no Nova. Se não, use a automação abaixo.

## Potência solar para o carro

Usada quando **O que o Nova segue** é **Potência solar para o carro**. O Nova usa o valor tal como está: não subtrai a casa nem a bateria.

- **A potência dos seus painéis** basta se envia potência para a rede mas o seu contador não a mostra. O Nova não desconta o consumo da casa, por isso pode retirar mais potência da rede.
- **Com exportação limitada ou zero**, não envie a potência dos painéis: veja [Exportação zero](#exportação-zero).

## Enviar valores da bateria e dos painéis a partir do Home Assistant

Substitua `sensor.battery_power` e `sensor.solar_power` pelos seus sensores, e apague a parte de que não precisa.

```yaml
alias: Nova battery and solar feed
description: Send battery power and solar panel power to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
actions:
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.battery_power')
             and now() - states.sensor.battery_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/battery_power
          payload: "{{ states('sensor.battery_power') | float | round(0) }}"
  - if:
      - condition: template
        value_template: >
          {{ has_value('sensor.solar_power')
             and now() - states.sensor.solar_power.last_reported < timedelta(seconds=90) }}
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/solar_power
          payload: "{{ states('sensor.solar_power') | float | round(0) }}"
```

A automação envia a cada 30 segundos, mas **só enquanto o próprio sensor continuar a comunicar**. Não retire esta verificação: sem ela, um sensor morto parece vivo, e o carro carrega a partir da rede.

Teste: desligue a fonte, espere 3 minutos e verifique em **Medições** que o valor deixa de chegar. Algumas integrações continuam a dar um valor antigo como novo; não use esse sensor. Um sensor que só comunica quando o valor muda deixa de ser enviado quando este está estável, e a carga entra em pausa.

Um inversor que desliga de noite não envia nada nessa altura. O Nova indica que não tem um valor recente: é normal.

## Exportação zero

Com exportação zero, o sol não usado não aparece em nenhum contador. O Home Assistant tem de calcular a potência que o carro pode usar, e enviá-la como **Potência solar para o carro**:

**o que os painéis poderiam dar agora − a casa sem o carro − o que a bateria precisa primeiro − uma margem**

- **O que os painéis poderiam dar**: a potência potencial que o seu inversor indica, uma previsão solar para este momento, ou um sensor de luz no telhado convertido em watts. A potência que os painéis produzem agora **não** é isso.
- **A casa sem o carro**: o seu contador conta o carro. Retire-o, senão a carga para sozinha repetidamente.
- **A bateria**: retire o que deve receber primeiro. Não retire nada para deixar o carro ir primeiro. O Nova ignora aqui a sua própria definição de **Bateria da casa**.
- **Potência da rede aceite**: não a acrescente. O Nova acrescenta-a.
- **Dois carregadores**: reparta a potência entre eles.

O Nova publica a potência do carro. Acrescente-a ao Home Assistant em `configuration.yaml`, e depois reinicie o Home Assistant. Substitua `nova/<device id>` pelo **Tópico base dos valores publicados** da página **MQTT**:

```yaml
mqtt:
  sensor:
    - name: "Nova charge power"
      state_topic: "nova/<device id>/power_w"
      unit_of_measurement: "W"
      device_class: power
      force_update: true
```

Mantenha `force_update: true`: sem ele, o Home Assistant não regista um valor que se mantém igual, e a automação abaixo deixa de enviar. O mesmo vale para os seus próprios sensores MQTT.

Depois, esta automação. Substitua `sensor.solar_possible_power` e `sensor.house_power` pelos seus sensores, e `sensor.nova_charge_power` se o sensor do carro tiver outro nome. Os três têm de estar em W.

`sensor.house_power` **não** é o valor do contador da rede. É tudo o que os aparelhos da casa usam, venha de onde vier (painéis, bateria ou rede), com o carro, **sem** o que carrega a bateria.

Se um nome estiver errado, não é enviado nada, e não aparece nenhuma mensagem de erro. Verifique se a **Potência solar para o carro** mostra um valor em **Medições**. Se não mostrar, procure cada nome na lista de estados do Home Assistant.

```yaml
alias: Nova spare solar power
description: Work out the power the car may use and send it to Nova.
mode: single
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ has_value('sensor.solar_possible_power')
         and has_value('sensor.house_power')
         and has_value('sensor.nova_charge_power')
         and now() - states.sensor.solar_possible_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.house_power.last_reported < timedelta(seconds=90)
         and now() - states.sensor.nova_charge_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: mqtt.publish
    data:
      topic: nova/meter/solar_power
      payload: >
        {% set possible = states('sensor.solar_possible_power') | float %}
        {% set house = states('sensor.house_power') | float %}
        {% set car = states('sensor.nova_charge_power') | float %}
        {% set house_without_car = [house - car, 0] | max %}
        {# W the battery should get first. 0: no battery, or car first #}
        {% set battery = 0 %}
        {# Raise it if the house takes power from the grid while the car charges #}
        {% set margin = 300 %}
        {{ (possible - house_without_car - battery - margin) | round(0) }}
```

Para uma bateria que deve ser carregada primeiro, a linha `battery` pode ser assim (2 000 W até estar a 95 %):

```yaml
        {% set battery = 2000 if states('sensor.battery_level') | float(0) < 95 else 0 %}
```

**Uma previsão** muda menos vezes do que a cada 90 segundos. Dê à sua linha um limite próprio, um pouco mais do que o tempo entre duas das suas atualizações (para atualizações horárias, `timedelta(minutes=70)`), e use uma margem maior. Continua a ser uma estimativa.

## Enviar o sinal de excesso do limite

Opcional. Use-o se o seu contador indicar quando a potência contratada é ultrapassada. Só atua com a limitação de consumo ligada. O que o Nova faz com ele: [Sinal de excesso do limite](load-shedding.md#sinal-de-excesso-do-limite).

1. Em **Definições** > **Medições**, abra **Outras medições**. Em **Sinal de excesso do limite**, escolha a **Origem**. Para MQTT, introduza o **Tópico MQTT**, por exemplo `nova/meter/grid_overrun`. Depois **Guardar**.
2. Por MQTT, envie `ON` ou `OFF` (`true`/`false` e `1`/`0` também funcionam). Por HTTP, envie `true`, `false`, ou `null` se o valor se perder.
3. Verifique que a linha mostra **Sim** ou **Não**, com uma idade recente.

Regras:

- Tire-o **da mesma mensagem** que os valores do contador, e envie-o **com cada uma**, tanto ligado como desligado.
- **Nunca de um temporizador** que repete o último estado: um contador morto pareceria vivo.
- **Não retido.** O Nova ignora um sinal retido.
- **Um só remetente.** Com dois, vence a última mensagem.

Com o Home Assistant, acrescente isto no fim de `actions` da [automação do contador](#automação-no-home-assistant). Serve para um Linky em modo padrão lido por um ZLinky (`status_register_breakout`, `depassement_ref_pow`). Para outro contador, substitua, nos dois sítios, `(trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow')` por `trigger.payload_json.get('name')`, em que `name` é o nome do valor de «limite ultrapassado» nas mensagens do seu contador. Esse valor tem de estar em todas as mensagens:

```yaml
  - if:
      - condition: template
        value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
    then:
      - action: mqtt.publish
        data:
          topic: nova/meter/grid_overrun
          payload: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') }}"
          qos: 0
          retain: false
```

**Por HTTP**, envie o sinal **num pedido próprio**: se não puder ser lido, o valor da potência continua a chegar. Com o [token](#o-token) e o `secrets.yaml` de [A partir do Home Assistant](#a-partir-do-home-assistant), acrescente este comando sob `rest_command:` em `configuration.yaml`, e depois reinicie o Home Assistant:

```yaml
  nova_grid_overrun:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: '{"grid_overrun": {{ value }}}'
```

Depois, esta automação, que corre em cada mensagem do contador:

```yaml
alias: Nova limit exceeded signal over HTTP
mode: queued
max: 5
triggers:
  - trigger: mqtt
    topic: zigbee2mqtt/zlinky
conditions:
  - condition: template
    value_template: "{{ (trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') is not none }}"
actions:
  - action: rest_command.nova_grid_overrun
    data:
      value: >-
        {{ {'on': 'true', 'true': 'true', '1': 'true', 'off': 'false', 'false': 'false', '0': 'false'}
           .get((trigger.payload_json.get('status_register_breakout') or {}).get('depassement_ref_pow') | string | lower, 'null') }}
```

## Tensão

Opcional. Torna os valores de energia mais exatos, e a limitação de consumo usa-a para converter o seu limite de potência em amperes. Sem ela, o Nova usa a **Tensão por fase** de **Definições** > **Instalação elétrica**.

Envie a tensão de **uma fase no carregador**: cerca de 230 V na Europa, 240 V nos EUA. Não os 400 V entre duas fases, nem os 120 V de uma tomada dos EUA.

Um valor errado é perigoso para o seu disjuntor geral. Com um limite de 9000 e 3000 W usados pela casa, numa fase, 230 V dão ao carro 26 A. Se o tópico enviar `120`, o Nova permite até 50 A.

O Nova mantém a última tensão recebida, mesmo que o contador pare.

## Limite de potência recebido

Opcional. A sua automação da casa pode baixar o limite da limitação de consumo, por exemplo nas horas de pico. Escreva em **Limite de potência recebido** o **tópico** que ela usa, e não um número.

- O Nova usa o mais baixo entre este valor e o seu próprio limite. Nunca o pode elevar. `0` põe a carga em pausa.
- **Por MQTT, envie-o retido.** O Nova esquece-o a cada reinício e a cada gravação de **MQTT** ou **Medições**, e recebe de volta um retido de imediato.
- **Por HTTP, envie-o uma vez por cada alteração** (`grid_power_limit_w`). Depois de um reinício ou de uma gravação, só se aplica o seu próprio limite até ser enviado de novo. Pode enviá-lo de novo de vez em quando para o recuperar mais cedo.
- Nunca expira: para voltar ao normal, envie o seu limite normal.

```sh
mosquitto_pub -h <broker> -r -t nova/meter/grid_power_limit -m 4000
```

Em **O que o Nova vê** na **Limitação de consumo**, o **Limite de potência aplicado** mostra então `4 000 W`.

## Enviar os valores por HTTP

Use isto se não tiver um broker MQTT, ou se o seu remetente preferir HTTP. Os valores, unidades e sinais são os mesmos que por MQTT.

1. [Crie um token](#o-token).
2. Em **Definições** > **Medições**, escolha **HTTP** como **Origem** para cada valor que enviar, e depois **Guardar**. Cada linha mostra então o endereço e o nome do valor (o *campo*).
3. Envie os valores, como abaixo.
4. Verifique a linha: mostra o valor e a sua idade. Ligue uma chaleira: a potência da rede deve subir cerca de 2 000 W.

```sh
curl -X POST http://<charger address>/api/v1/inputs/measurements \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"grid_power_w": 2300}'
```

`<charger address>` é o endereço que escreve para abrir a página do Nova, de preferência o endereço IP. O carregador responde `{"accepted":true}`.

| Campo | Valor |
|---|---|
| `grid_power_w` | potência da casa em W ou VA: positiva quando retirada da rede, negativa quando enviada para ela |
| `grid_current_l1_a`, `grid_current_l2_a`, `grid_current_l3_a` | amperes em cada fase |
| `grid_voltage_v` | volts, veja [Tensão](#tensão) |
| `grid_power_limit_w` | veja [Limite de potência recebido](#limite-de-potência-recebido) |
| `battery_power_w` | positivo: a bateria alimenta a casa; negativo: carrega |
| `solar_power_w` | [potência solar para o carro](#potência-solar-para-o-carro) |
| `grid_overrun` | `true` ou `false`: o [sinal de excesso do limite](#enviar-o-sinal-de-excesso-do-limite) |

- **Os decimais são aceites**: `2300.5`. Um número simples, com ponto, sem aspas e sem unidade.
- **W, nunca kW.** Para 2,3 kW envie `2300`. Se enviar `2.3`, o Nova acredita que a casa consome 2 W: a limitação de consumo deixa de proteger o disjuntor geral.
- **Vários valores** podem ir numa só mensagem: `{"grid_power_w": 2300, "grid_voltage_v": 231}`. Se um for recusado, nenhum é aceite.
- **Um valor perdido**: envie `null`, por exemplo `{"grid_power_w": null}`. O Nova reage então de imediato, como se o contador tivesse parado. A última tensão e o limite de potência recebido continuam em uso.
- **Com que frequência**: como por MQTT, a intervalos fixos, por exemplo a cada 30 segundos, e apenas valores recentes. Se os valores pararem, o Nova aplica o que escolheu para um contador parado, depois do atraso definido em **Limitação de consumo**.
- **Durante uma atualização do firmware** do carregador, uma mensagem pode ser recusada. Envie a seguinte com um valor recente. Nunca guarde um valor antigo para o enviar mais tarde.

### O token

O token é um segredo longo que permite a um remetente entregar valores ao carregador.

1. Abra **Definições** > **Acesso**. Em **Token HTTP**, toque em **Criar um token**.
2. Introduza a palavra-passe do instalador e confirme.
3. Toque em **Copiar** de imediato: o token só é mostrado uma vez.

- Há **um só token** para todos os remetentes, e não expira. Mantém-se depois de um reinício ou de uma alteração da palavra-passe. Uma reposição de fábrica remove-o.
- Só **pode enviar valores**. Não pode alterar uma definição nem controlar a carga.
- Use **Substituir o token** se o perdeu ou se achar que alguém o viu. O antigo deixa de funcionar de imediato: entregue o novo a cada remetente.
- Use **Revogar o token** quando deixar de usar HTTP. Os valores já recebidos envelhecem como se o remetente tivesse parado. A última tensão e o último limite de potência recebido continuam em uso até um reinício ou uma gravação das definições.

O HTTP **não é cifrado**: alguém da sua rede local pode ler o token, reenviá-lo, ou enviar valores falsos. Use-o apenas numa rede em que confie, e nunca o abra à Internet.

### A partir do Home Assistant

Isto envia um sensor a cada 30 segundos, sem alterações. Coloque o token em `secrets.yaml`, depois da palavra `Bearer`:

```yaml
nova_authorization: "Bearer <token>"
```

Em `configuration.yaml`, e depois reinicie o Home Assistant:

```yaml
rest_command:
  nova_grid_power:
    url: "http://<charger address>/api/v1/inputs/measurements"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states('sensor.grid_power') %}
      {"grid_power_w": {{ value if is_number(value) else 'null' }}}
```

Depois, esta automação:

```yaml
alias: Nova grid power over HTTP
triggers:
  - trigger: time_pattern
    seconds: "/30"
conditions:
  - condition: template
    value_template: >
      {{ not has_value('sensor.grid_power')
         or now() - states.sensor.grid_power.last_reported < timedelta(seconds=90) }}
actions:
  - action: rest_command.nova_grid_power
mode: single
```

- O comando envia `sensor.grid_power` tal como está: tem de estar **em W**, com o sinal da tabela. Se não estiver, substitua a **linha final inteira** de `payload` pela única linha que se adapta:
  - em kW: `{"grid_power_w": {{ (value | float * 1000) | round(1) if is_number(value) else 'null' }}}`
  - em W, com o sinal ao contrário: `{"grid_power_w": {{ (value | float * -1) | round(1) if is_number(value) else 'null' }}}`
  - em kW **e** com o sinal ao contrário: `{"grid_power_w": {{ (value | float * -1000) | round(1) if is_number(value) else 'null' }}}`
- Um sensor em `unavailable` ou `unknown` é enviado como `null`.
- Um sensor que deixa de comunicar **não é enviado**: um valor antigo nunca parece recente. Não retire esta verificação.
- `mode: single` nunca inicia uma segunda mensagem enquanto outra ainda está a caminho, e `timeout: 5` desiste ao fim de 5 segundos.
- **Para outro valor**, crie um segundo comando e uma segunda automação da mesma forma, para que cada sensor tenha a sua verificação. Não para o limite de potência: é enviado uma vez por cada alteração, e não a cada 30 segundos.

O Home Assistant não mostra erro quando o carregador recusa uma mensagem: veja em **Configuração** > **Sistema** > **Logs** o `Status code`, e consulte [Resolução de problemas](troubleshooting.md#valores-enviados-por-http).

## Valores atrasados

Alguns contadores enviam os amperes mais tarde do que os watts, o que abranda ou põe em pausa a carga sem motivo. Para verificar, enquanto o carro não estiver a carregar:

1. Observe a potência e a corrente em **Medições**.
2. Ligue uma chaleira e, um minuto depois, desligue-a.
3. Amperes vezes cerca de 230 devem variar em conjunto com os watts (em trifásico, some as três).

Se os amperes ficarem para trás, deixe o **Limite de corrente por fase (A)** vazio e use só o limite de potência. Em trifásico, nenhuma fase fica então protegida individualmente.

## Se as definições se perderam

Se o Nova mostrar **Definições MQTT ilegíveis**, o MQTT está desligado e as definições perderam-se. Introduza outra vez o **MQTT** e guarde, depois cada tópico em **Medições**. Não se esqueça do **Limite de potência recebido**: sem ele, só se aplica o seu próprio limite, e nada o avisa.

## Mais detalhes

**Valores retidos.** Deixe **Usar valores retidos** desligado. Uma mensagem retida pode ter horas. Desligado, o Nova ignora-a e conta-a em **Mensagens ignoradas**. Ligado, o Nova mostra-a como `retido, idade da medição desconhecida`; para a limitação de consumo, só pode baixar a corrente. O **Limite de potência recebido** é aceite em qualquer dos casos.

**Tópicos.** Sem `+` nem `#`, sem `/` em nenhuma das extremidades, sem `$` no início, cada um usado uma só vez. Não podem estar sob o próprio **Tópico base dos valores publicados** do Nova (`nova/<device id>`, salvo se o alterar). O Nova publica `online` ou `offline` em `<base>/availability`.

**Teste sem contador.** Com `nova/meter/grid_current_l1` na linha L1, isto mostra `12,5 A`:

```sh
mosquitto_pub -h <broker> -t nova/meter/grid_current_l1 -m 12.5
```

Se o broker pedir uma palavra-passe, acrescente `-u <user> -P <password>` aos comandos de teste.
