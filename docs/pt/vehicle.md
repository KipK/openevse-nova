[English](../en/vehicle.md) · [Todos os guias](README.md)

# A bateria do meu carro

[A carga não retoma depois de uma pausa?](#a-carga-não-retoma) As duas opções para isto funcionam sem MQTT.

O Nova pode mostrar o nível da bateria ou a autonomia do carro, e parar uma carga aos 80 % ou aos 300 km.

O Nova não fala com o carro. Algo na sua casa tem de já conhecer estes valores, por exemplo a integração do seu carro no Home Assistant, ou o TeslaMate, e enviá-los por MQTT ou [por HTTP](#enviar-os-valores-por-http).

## O que precisa

- O Nova [ligado ao seu broker MQTT](home-meter.md#ligar-ao-broker), ou um [token para HTTP](home-meter.md#o-token).
- Por MQTT, um **tópico** (nome da mensagem) para cada valor que tiver. Cada mensagem contém apenas um número.

| Valor | Enviar | Exemplo |
|---|---|---|
| Nível da bateria | percentagem, de 0 a 100 | `62` |
| Autonomia | km ou milhas, de 0 a 2000 | `312.5` |
| Tempo de carga restante | **segundos** | `5400` para 1 h 30 |
| O limite de carga do próprio carro | percentagem, de 0 a 100 | `90` |

Os quatro são opcionais. Não envie texto, unidade nem JSON: `62 %` e `{"level": 62}` não são lidos.

## Definir os tópicos

1. No Nova, abra **Definições** > **Veículo** com a palavra-passe do instalador.
2. Para cada valor que tiver, escolha **Origem** > **MQTT** e introduza o tópico, por exemplo `car/soc` e `car/range`. Para HTTP, escolha **HTTP** e veja [mais abaixo](#enviar-os-valores-por-http).
3. Para a autonomia, escolha **km** ou **mi**, a unidade que o seu remetente usa. O Nova não converte.
4. Toque em **Guardar**.

Com o MQTT ligado, guardar faz o Nova voltar a ligar-se ao broker. Com a limitação de consumo ligada e o contador por MQTT, a carga pode entrar em pausa durante um momento.

## Enviar os valores a partir do Home Assistant

Crie uma nova automação, abra-a em YAML e cole isto. Substitua os dois nomes dos sensores pelos do seu carro.

```yaml
alias: Send my car to Nova
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: "{{ 'car/soc' if trigger.entity_id == 'sensor.my_car_battery' else 'car/range' }}"
      payload: "{{ trigger.to_state.state }}"
      retain: true
mode: queued
```

- Envia um valor quando este muda e ignora `unavailable` e `unknown`.
- `retain: true` permite ao broker guardar o último valor, para que o Nova o mostre depois de um reinício.

### Tempo restante

O Nova só o mostra **durante uma carga**, logo que o carro envie um novo valor. No resto do tempo fica desconhecido no Home Assistant, mesmo que o broker guarde um valor antigo: deixaria de estar certo.

O Nova espera **segundos**. Se o seu carro indicar **horas**, crie uma **segunda** automação só para o tempo restante, e não altere a primeira:

```yaml
alias: Send my car’s time left to Nova
triggers:
  - trigger: state
    entity_id: sensor.my_car_time_to_full
    to:
conditions:
  - condition: template
    value_template: "{{ trigger.to_state.state not in ['unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.to_state.state | float * 3600) | round | int }}"
      retain: true
mode: queued
```

Depois, introduza `car/time_left` no Nova.

### Com o TeslaMate

O TeslaMate já envia `battery_level`, `est_battery_range_km` e `charge_limit_soc` como números: introduza os seus tópicos no Nova. O seu `time_to_full_charge` está em horas. Converta-o com esta automação e depois introduza `car/time_left` no Nova:

```yaml
alias: Send TeslaMate time left to Nova
triggers:
  - trigger: mqtt
    topic: teslamate/cars/1/time_to_full_charge
conditions:
  - condition: template
    value_template: "{{ trigger.payload not in ['', 'unavailable', 'unknown'] }}"
actions:
  - action: mqtt.publish
    data:
      topic: car/time_left
      payload: "{{ (trigger.payload | float * 3600) | round | int }}"
      retain: true
mode: queued
```

## Enviar os valores por HTTP

Primeiro [crie um token](home-meter.md#o-token), depois escolha **HTTP** para cada valor em **Definições** > **Veículo** e toque em **Guardar**. Leia o aviso sobre HTTP com o token.

```sh
curl -X POST http://<charger address>/api/v1/inputs/vehicle \
  -H "Authorization: Bearer <token>" \
  -H "Content-Type: application/json" \
  -d '{"soc_pct": 62}'
```

Os campos são `soc_pct` (bateria, %), `range_km` ou `range_mi` (a unidade escolhida na página), `charge_time_left_s` (**segundos**) e `charge_limit_pct` (%). São aceites decimais. Envie `null` quando o carro deixar de dar um valor: o Nova deixa de o mostrar de imediato.

**Envie um valor só quando ele mudar.** Um valor antigo repetido parece novo e pode parar uma carga cedo demais. Verifique o valor e a sua idade na página.

### A partir do Home Assistant

Coloque o token em `secrets.yaml`, como [para o contador](home-meter.md#a-partir-do-home-assistant), e acrescente isto a `configuration.yaml`:

```yaml
rest_command:
  nova_car:
    url: "http://<charger address>/api/v1/inputs/vehicle"
    method: post
    content_type: "application/json"
    headers:
      authorization: !secret nova_authorization
    timeout: 5
    payload: >-
      {% set value = states(entity) %}
      {"{{ field }}": {{ value if is_number(value) else 'null' }}}
```

Se já tiver uma linha `rest_command:`, acrescente apenas o que está por baixo dela. Reinicie o Home Assistant e depois crie esta automação com os seus dois sensores:

```yaml
alias: Send my car to Nova over HTTP
triggers:
  - trigger: state
    entity_id:
      - sensor.my_car_battery
      - sensor.my_car_range
    to:
actions:
  - action: rest_command.nova_car
    data:
      entity: "{{ trigger.entity_id }}"
      field: "{{ 'soc_pct' if trigger.entity_id == 'sensor.my_car_battery' else 'range_km' }}"
mode: queued
```

Envia um valor quando este muda, `null` quando passa a `unavailable` ou `unknown`, e uma mensagem após a outra. Em milhas, escreva `range_mi`.

Depois de um reinício do carregador ou de guardar as suas definições, um valor volta a aparecer na próxima alteração.

## O que vê

Com um carro conectado, o ecrã **Carga** mostra o nível da bateria ou, em alternativa, a autonomia. **Detalhes** mostra todos os valores e quando chegaram.

Um valor a cinzento tem mais de uma hora, ou uma idade desconhecida. Sem notícias durante 24 horas, o Nova deixa de o mostrar. Desconectar o carro não apaga os valores.

**Um carro por carregador.** O Nova não consegue saber qual o carro conectado. Com dois carros, os tópicos têm de ser do que carrega.

## Parar num nível de bateria ou de autonomia

1. Abra **Limite de carga** > **Esta carga**.
2. Escolha **Bateria** ou **Autonomia**. Só aparecem enquanto o Nova tiver o valor.
3. Defina o valor e toque em **Aplicar limite**.

O ecrã mostra, por exemplo, **62 / 80 %**. Desconectar o carro remove o limite. Se o limite do próprio carro for mais baixo, o carro para primeiro.

Se o carro deixar de enviar valores, **a carga continua**. Um limite é uma comodidade: o seu carro continua a proteger a bateria.

## Quando um limite não para a carga, ou para tarde

O Nova só para com um valor **novo** enviado depois de conectar o carro.

- **O carro envia valores raramente**, ou está a dormir. A carga para no envio seguinte, possivelmente bem acima do seu limite.
- **O carro repete o valor de antes.** Conectado com 85 % e um limite de 80 %, a carga só para quando o carro enviar outro número, por exemplo 86 %. O ecrã diz **A aguardar um novo valor do carro**.
- **O Nova acabou de voltar a ligar-se ao broker.** O valor que o broker devolve nessa altura (guardado graças a `retain: true`) é mostrado, mas nunca para uma carga. As mensagens novas, sim.
- **A unidade da autonomia foi alterada.** Remova o limite e defina-o de novo.

Depois de **Retomar sem limite**, não fica nenhum limite. Se uma automação sua definir o limite repetidamente, voltará a parar a carga.

Uma automação deve repetir **apenas um limite**. Se repetir 80 % e 300 km, cada um substitui o outro: uma carga parada volta a arrancar e volta a parar.

## Quando o broker recusa

Se o seu broker tiver regras de acesso, permita ao Nova **ler** cada tópico do veículo. Para um ficheiro de acesso do Mosquitto:

```text
user nova
topic read car/soc
topic read car/range
```

Um tópico recusado fica assinalado na sua linha em **Definições** > **Veículo**.

Com MQTT 3.1.1, uma mensagem com mais de 512 bytes corta a ligação, e a limitação de consumo abranda ou põe em pausa a carga. Se a mensagem estiver retida, apague-a no broker ou esvazie o tópico no Nova.

## A carga não retoma

O terceiro interruptor aí, **Arranque manual**, é outra coisa: veja [Iniciar cada carga por si](user-guide.md#start-each-charge-yourself).

Se a carga retomar normalmente, deixe as duas opções desligadas. Caso contrário, verifique primeiro o temporizador e o limite de carga do próprio carro. Se o carro só voltar a arrancar quando o desbloquear ou o voltar a conectar, pode ter adormecido.

Em **Definições** > **Veículo**, experimente uma opção de cada vez. Toque em **Guardar** logo abaixo dos interruptores. As alterações aplicam-se de imediato, sem MQTT.

- **Acordar o carro**. Quando o Nova retoma a carga e o carro não pede corrente durante um minuto, o Nova põe em pausa, interrompe brevemente o sinal para o carro e volta a oferecer energia. A interrupção dura 10 segundos na primeira tentativa e 30 segundos na segunda. O carregador pode mostrar “Disabled” ou “Desligado” durante cada interrupção. No modo Solar, cada tentativa volta a esperar por sol suficiente.
- **Carga curta ao conectar**. Se o carro tivesse de esperar pelo sol ou por um período programado, o Nova oferece até 8 A durante 30 segundos de carga antes de esperar. **Isto pode consumir energia da rede**, mesmo fora das suas horas habituais. Experimente esta opção na próxima vez que conectar o carro. Uma pausa manual e a limitação de consumo continuam a aplicar-se.

Os resultados dependem do carro. Depois de duas tentativas falhadas, o ecrã **Carga** indica que o carro não está a pedir corrente. Pode estar totalmente carregado, à espera do seu próprio temporizador ou a dormir.

Por favor, [comunique os seus resultados no GitHub](https://github.com/KipK/openevse-nova/issues), mesmo que nenhuma das opções tenha ajudado. Indique o modelo e o ano do carro, o modo de carga, o que pôs a carga em pausa e durante quanto tempo, as opções que ativou e se a carga retomou à primeira tentativa, à segunda ou nunca.
