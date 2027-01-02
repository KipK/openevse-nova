[English](../en/load-shedding.md) · [Todos os guias](README.md)

# Porque é que a carga abranda em casa?

A carga abranda quando liga o forno? Isso é a **limitação de consumo**. Quando ativada, o Nova ajusta a carga conforme a casa usa mais ou menos potência, para o ajudar a ficar dentro do limite da sua alimentação.

Se sobrar pouca potência, a carga entra em pausa. **Não é preciso reiniciá-la.** Quando houver potência suficiente, o carro pode demorar cerca de 30 segundos a retomar a carga.

A limitação de consumo demora tempo a reagir. **Não substitui o disjuntor geral.**

[Perceber uma mensagem do contador](#quando-algo-parece-errado) · [Configurar a limitação de consumo](#configuração-rápida)

## Um exemplo

Uma fase, um contrato de 6 kVA (limite 6000, 230 V, um carregador de 32 A).

| A casa, sem o carro | O carro recebe |
|---|---|
| consome 1 200 W | 20 A |
| mais um forno (2 000 W) | 12 A |
| mais uma chaleira (2 000 W) | uma pausa: sobra menos de 6 A |
| a chaleira para | 12 A |

---

## Configuração da limitação de consumo para instaladores

### Configuração rápida

Siga os passos por esta ordem. Se guardar a limitação de consumo antes de chegarem os valores do contador, a carga entra em pausa ou desce para 6 A até eles chegarem. Estas páginas pedem a palavra-passe do instalador, a não ser que as tenha [deixado abertas](installation.md#escolher-as-páginas-que-pedem-a-palavra-passe).

1. [Ligue o contador](home-meter.md), por MQTT ou [por HTTP](home-meter.md#enviar-os-valores-por-http). Ligue uma chaleira de 2 000 W e verifique se a **Potência da rede elétrica** sobe cerca de 2 000 W. Sem painéis solares, nunca deve ver `A casa envia`. Se alguma das verificações falhar, mande verificar a configuração antes de continuar.
2. **Verifique os limites do carregador.** Em **Definições** > **Instalação elétrica**, verifique a **Corrente máxima do circuito** e o **Número de fases**, e depois **Guardar**. Descrevem o carregador, não a casa: têm de corresponder ao que o eletricista instalou. O Nova não pode guardar a limitação de consumo antes disto. Se o Nova disser que não consegue ler os limites guardados, defina outra vez a corrente máxima, verifique o número de fases e marque **Confirmo o número de fases.** e **Confirmo a colocação em funcionamento.**
3. Abra **Definições** > **Limitação de consumo** e ative **Ligar a limitação de consumo**.
4. Preencha o **Limite de potência (W ou VA)** com a potência do seu contrato de eletricidade:

   | O seu contrato | Introduza |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   O Nova não acrescenta margem própria. Se quiser uma, introduza um número mais baixo.

5. **Trifásico?** Se o seu contador indicar a corrente de cada fase, preencha também o **Limite de corrente por fase (A)**: uma fase pode ficar sobrecarregada enquanto o total parece correto.
6. Toque em **Guardar**. Deixe as outras definições como estão.

Com uma fase e um contrato de 9 kVA, introduziu apenas um número: 9000.

![A página de limitação de consumo com um limite de potência de 9000](../images/en/load-shedding.png)

### Se o contador parar

O Nova espera 90 segundos por predefinição, e depois faz o que escolheu em **Quando os valores do contador deixam de chegar**:

- **Pôr a carga em pausa**: a escolha segura, e a habitual.
- **Carregar a 6 A**: cerca de 1 400 W numa fase, ou 4 100 W em trifásico. O Nova deixa de ver a sua casa. Escolha esta opção só se a casa e o carro juntos nunca puderem ultrapassar o seu limite com essa potência. Se os últimos valores não deixavam margem para o carro, a carga fica em pausa. Mas depois de um reinício, o Nova esqueceu-os: o carro pode carregar a 6 A mesmo que a casa consuma demasiado.

Quando o contador voltar a funcionar, a carga volta ao normal sozinha.

### As outras definições

**Limite de corrente por fase (A).** Com uma fase e um contador que indica a potência, deixe-o vazio. Preencha-o quando:

- tiver uma fase e o contador indicar amperes mas não potência. Exemplo: um disjuntor geral de 45 A, introduza `45`;
- tiver três fases. Exemplo: um disjuntor geral de 3 × 25 A, introduza `25`.

Use o **disjuntor geral** da casa, e não o disjuntor do carregador. Uma marcação como 15/45 é um intervalo: veja a que valor o disjuntor está regulado. Se o seu contrato for inferior ao disjuntor, introduza os amperes do contrato (9 kVA numa fase: 45. 12 kVA em trifásico: 20).

Conta tudo na fase, incluindo o carro. Precisa da corrente de cada fase usada pelo carregador, em **Medições**. Com os dois limites definidos, prevalece o mais restritivo. Se o contador enviar os amperes com atraso, use apenas o limite de potência ([como verificar](home-meter.md#valores-atrasados)).

**Valor do contador demasiado antigo após (segundos).** Cerca de três vezes o tempo entre dois valores do contador: `90` para um a cada 30 segundos. Um valor mais longo faz o Nova dar por um contador parado mais tarde.

**Espera antes de aumentar a corrente (segundos).** Mantenha `60`. O Nova só acelera depois de a potência ter estado livre durante esse tempo. Uma espera mais curta pode deixar a casa ultrapassar o limite. Nunca atrasa a redução da corrente.

**Um limite que muda ao longo do dia.** A sua automação da casa pode baixar o limite de potência, por exemplo nas horas de pico: veja [Limite de potência recebido](home-meter.md#limite-de-potência-recebido). Por MQTT, envie-o retido; por HTTP, uma vez por cada alteração. Depois de um reinício ou de guardar as definições, aplica-se o limite configurado até voltar a chegar.

**W ou VA.** Alguns contadores indicam VA em vez de W. O Nova conta 1 VA como 1 W. Não converta nada.

### Sinal de excesso do limite

Opcional. Alguns contadores enviam a potência com atraso, mas conseguem indicar de imediato que a potência contratada foi ultrapassada. Com este sinal de ligado/desligado, o Nova abranda mais cedo. Para o configurar, veja [Enviar o sinal de excesso do limite](home-meter.md#enviar-o-sinal-de-excesso-do-limite).

O sinal só pode baixar a corrente. **Não substitui o contador**: continuam a ser necessários o limite de potência e os valores do contador. **Também não garante que a sua alimentação não seja cortada.**

Enquanto o sinal estiver ligado:

- Um valor do contador acima do limite baixa a corrente na medida certa, como habitualmente.
- Se nenhum chegar dentro do **Atraso antes de 6 A** (15 segundos), a carga desce para 6 A.
- Se um chegar, o atraso recomeça, uma vez. Se o sinal ainda estiver ligado no fim, a carga desce para 6 A.
- A 6 A, a carga continua enquanto o contador enviar valores recentes dentro do limite. Se o sinal continuar ligado, passado de novo o mesmo atraso, e não houver valor recente, a carga entra em pausa até o sinal desligar, mesmo que o contador volte logo.
- A corrente nunca sobe.

Quando o sinal desligar, aplicam-se as regras habituais. Uma carga que o sinal tinha posto em pausa espera primeiro pela **Espera antes de aumentar a corrente** (60 segundos). Depois, retoma a 6 A, fica aí pelo menos outro tanto, e acelera.

Um `ON` conta no máximo 15 minutos, a não ser que seja reenviado.

**Que atraso?** Mantenha 15 segundos. Exemplo com um carro de 7,4 kW:

| Carro a 6 A, no máximo, com um atraso de | 15 segundos | 10 segundos |
|---|---|---|
| nenhum valor do contador acima do limite | ao fim de 23 segundos | ao fim de 18 segundos |
| um chega com atraso, logo acima do limite | ao fim de 38 segundos | ao fim de 28 segundos |

Num contrato de 6 kVA já totalmente utilizado, o contador pode cortar a alimentação ao fim de cerca de 24 segundos (calculado). Aí, 10 segundos dão mais margem, ao preço de algumas descidas para 6 A que não eram necessárias.

**O mesmo limite nos dois.** Dê ao Nova, como **Limite de potência**, o mesmo limite de que o sinal avisa, normalmente o do seu contrato. Se o do Nova for mais alto, o excesso pode continuar enquanto o carro carrega a 6 A.

### Se o Nova reiniciar

Se o Nova tinha posto a carga em pausa, lembra-se disso, e a carga retoma sozinha quando houver margem. Isto também se aplica depois de uma falha de energia.

Mas uma falha de energia cancela uma pausa feita com **Pausar**. Para manter o carregador parado, escolha o modo **Desligado**.

Por vezes, o Nova não tem a certeza de ter sido ele a pôr a carga em pausa. Mostra então `Em pausa. Toque em Retomar para carregar.` e espera por **Retomar**. Isto pode acontecer se tiver tocado em **Pausar** antes do reinício, depois de dois reinícios seguidos, ou depois de uma atualização falhada.

### Velocidade de reação do Nova

- **Abrandar**: de imediato, na próxima leitura do contador. Com um aparelho ligado, em cerca de 15 a 45 segundos, conforme a frequência do envio do contador. Várias alterações seguidas podem levar até cerca de 2 minutos.
- **Acelerar**: cerca de 60 a 90 segundos depois de a potência ficar livre, por vezes mais.
- **Retomar depois de uma pausa**: cerca de 30 segundos depois de voltar a haver margem.

Para o contador funcionar bem, tem de enviar um valor a intervalos fixos, mesmo quando nada muda, e cada valor tem de chegar ao Nova em 10 segundos. Não pode enviar uma média de vários minutos.

### Quando algo parece errado

Estas mensagens aparecem no ecrã **Carga**. Para as outras, como `Em pausa. Toque em Retomar para carregar.`, veja o [guia do utilizador](user-guide.md#se-algo-estiver-errado). Se escolheu **Carregar a 6 A**, podem começar por `A carregar a 6 A:` ou `Limitado a 6 A:`.

| O que vê | Porquê | O que fazer |
|---|---|---|
| `Em pausa: o contador não enviou um valor recente. Retoma sozinha.` | O contador está desligado, ou envia com pouca frequência | Em **O que o Nova vê**, verifique a idade de cada valor. Sem valor novo: verifique o contador. Os valores chegam devagar: aumente o **Valor do contador demasiado antigo após (segundos)** |
| `Em pausa: o Nova aguarda uma segunda medição do contador. Retoma sozinha.` | O Nova acabou de reiniciar, ou foram guardadas definições do contador | Aguarde até um minuto e meio |
| `Em pausa: a casa consome demasiado. Retoma sozinha.` | Um carro não pode carregar abaixo de 6 A | Desligue algum aparelho, ou aguarde |
| `Em pausa: o sinal de excesso do limite. Retoma sozinha.`, ou `A carregar a 6 A: o sinal de excesso do limite.` | O seu contador ou a automação da casa indica que o limite da alimentação foi ultrapassado | Desligue algum aparelho, ou aguarde. Se persistir, verifique o valor de **Sinal de excesso do limite** em **Medições** |
| A carga para e volta a arrancar com frequência | O que sobra fica perto de 6 A | Use menos aparelhos enquanto o carro carrega |
| `Em pausa: falta um valor do contador.` ou `nenhum valor do contador configurado` | Há um limite definido, mas falta o seu valor | A página **Limitação de consumo** indica qual. Acrescente o seu tópico em **Medições**, ou esvazie esse limite |
| `Em pausa: o contador enviou um valor que o Nova não consegue ler. Retoma sozinha.` | O contador enviou uma palavra, como “unavailable”, ou um número impossível | Verifique o contador na automação da casa |
| A casa ultrapassa o limite durante algum tempo | Os valores chegam com atraso, ou a tensão está errada | Veja [Valores atrasados](home-meter.md#valores-atrasados) e [Tensão](home-meter.md#tensão) |
| **Definições MQTT ilegíveis** | As definições do contador guardadas estão danificadas | [Introduza-as outra vez](home-meter.md#se-as-definições-se-perderam) |
| `Em pausa: as definições da limitação de consumo foram perdidas.` | As definições guardadas estão danificadas | Verifique e guarde a **Corrente máxima do circuito**, depois preencha outra vez a **Limitação de consumo** e guarde |
