[English](../en/solar-charging.md) · [Todos os guias](README.md)

# Carga com energia solar

Conecte o carro e escolha **Solar** no ecrã **Carga**. O Nova ajusta a carga para usar a potência que sobra depois de satisfeitas as necessidades da casa. Não vê o **Solar**? Veja a [configuração](#configuração-rápida).

## Porque é que o carro espera?

A carga começa ao fim de cerca de um a dois minutos de excedente estável. Com as definições habituais, o mínimo de 6 A exige cerca de **1 400 W numa fase** ou **4 100 W em trifásico**. Dar prioridade à bateria da casa aumenta este limiar.

Mesmo depois de tocar em **Retomar**, o carro espera por sol suficiente.

## Vou usar energia da rede?

Pode acontecer. Quando passa uma nuvem, o Nova continua a carregar a 6 A durante cinco minutos por predefinição. A rede pode fornecer a diferença. Se a nuvem ficar, a carga entra em pausa e retoma automaticamente quando houver potência suficiente disponível.

As suas definições podem também [permitir potência extra da rede](#potência-da-rede-aceite), mesmo de noite.

## Vai sair cedo?

- Para carregar já, toque em [**Boost**](scheduled-charging.md#preciso-do-carro-já).
- Para completar a carga durante a noite, [programe a carga em horas de vazio](scheduled-charging.md#sol-de-dia-complemento-à-noite).
- Para manter a carga desligada depois de uma falha de energia, escolha **Desligado**.

## Mensagens no ecrã Carga

![O ecrã Carga no modo Solar: 2,5 kW, a seguir o sol até 11 A](../images/en/solar.png)

| O que vê | O que significa |
|---|---|
| `A seguir o sol: até …` | O carro carrega com o excedente |
| `Sol insuficiente: 6 A durante mais …, depois pausa.` | Uma nuvem |
| `Sem carga. Arranca sozinha com sol suficiente. O Boost carrega já.` | À espera. Para carregar já, toque em **Boost**, ou escolha **Normal** |
| `A 6 A, pausa em …` ou `Em pausa:`, seguido de um motivo | Não chega nenhum valor utilizável. Verifique o seu contador ou a automação da casa, e **Definições** > **Medições** |
| `A carga solar está desligada: escolha Normal ou Desligado.` | A definição **Solar** está desligada |

---

## Configuração solar para instaladores

### Configuração rápida

As páginas de definições pedem a palavra-passe do instalador, a não ser que as tenha [deixado abertas](installation.md#escolher-as-páginas-que-pedem-a-palavra-passe).

1. [Ligue o seu contador de eletricidade ao Nova](home-meter.md), por MQTT ou [por HTTP](home-meter.md#enviar-os-valores-por-http). Para acompanhar o excedente, a leitura tem de mostrar tanto as importações como as exportações.
2. **Verifique os limites do carregador.** Em **Definições** > **Instalação elétrica**, verifique a **Corrente máxima do circuito** e o **Número de fases**, e depois **Guardar**.
3. Abra **Definições** > **Solar** e ative **Ligar a carga solar**.
4. Escolha **O que o Nova segue**: veja [Qual a escolha para a sua casa](#qual-a-escolha-para-a-sua-casa).
5. Com uma bateria em casa, defina a **Bateria da casa**: veja [Bateria da casa](#bateria-da-casa). Deixe as outras definições como estão e toque em **Guardar**.
6. **Verifique o sentido.** A página mostra uma linha como `Neste momento: 1 200 W vão para a rede elétrica`. Compare-a com o seu contador.
7. **Verifique se o contador vê o carro.** Conecte o carro e carregue no modo **Normal**. Com sol estável, espere por um valor novo na página **Solar**: tem de ir menos para a rede elétrica, ou tem de vir mais dela.
   - Se se mover no sentido contrário, o sinal está errado. Altere-o onde o valor é enviado. Com a [automação solar do Linky](home-meter.md#linky-com-painéis-solares), troque `apparent_power` e `injected_v_a` no `payload`.
   - Se a leitura não mudar, verifique se a bateria da casa está a alimentar o carro. Caso contrário, o contador pode não estar a ver o consumo do carro. Resolva isto antes de usar o **Solar**.
8. No ecrã **Carga**, escolha o modo **Solar**.

Com a **Potência solar para o carro**, não há valor da rede. Verifique, em vez disso, que o valor na página **Solar** corresponde à sua origem. Se a automação da casa o calcular, o valor não pode baixar só porque o carro carrega.

### Qual a escolha para a sua casa

Algumas casas podem enviar pouco ou nada para a rede: o sistema solar reduz então a produção dos painéis. Pergunte ao seu instalador solar se não souber.

| A sua casa | **O que o Nova segue** |
|---|---|
| O seu contador mostra o excedente enviado para a rede | **Potência enviada para a rede elétrica** (a escolha habitual) |
| Envia potência para a rede, mas o contador que envia ao Nova não a mostra | **Potência solar para o carro**, com a potência dos seus painéis. O Nova não subtrai o que a casa consome |
| A sua exportação está limitada a menos de 1 380 W (4 140 W em trifásico) | **Potência enviada para a rede elétrica**, com [potência da rede aceite](#potência-da-rede-aceite) suficiente para preencher a diferença. Exemplo numa fase: exportação limitada a 1 000 W, aceitar 400 W. Não com **A bateria primeiro** |
| Nunca se envia nada para a rede (exportação zero), sem bateria | **Potência solar para o carro**, [calculada pela automação da casa](home-meter.md#exportação-zero) |
| Exportação zero com bateria da casa | O mesmo. Subtraia primeiro o que a bateria tem de receber |

Com **A bateria primeiro**, a exportação já é demasiado limitada abaixo de 1 580 W (4 340 W em trifásico).

Com exportação limitada ou zero, não envie ao Nova a potência que os seus painéis produzem: os painéis são reduzidos, por isso esse valor não mostra o que poderiam dar.

### Bateria da casa

Esta definição existe apenas com **Potência enviada para a rede elétrica**.

- **Nenhuma**: não tem bateria.
- **A bateria primeiro**: a bateria carrega antes do carro. Para isso, o Nova deixa cerca de 200 W para a rede elétrica. O carro arranca quando cerca de 1 580 W vão para a rede elétrica (4 340 W em trifásico). O valor da **Potência da bateria** é opcional; com ele, o Nova reage mais depressa quando a bateria alimenta a casa.
- **O carro primeiro**: a potência que carrega a bateria conta para o carro. O Nova precisa do valor da **Potência da bateria**. A bateria pode também fornecer a [potência da rede aceite](#potência-da-rede-aceite).

Para enviar o valor da bateria, veja [Potência da bateria](home-meter.md#potência-da-bateria).

**Um termoacumulador que usa o seu excedente** (um desviador solar): com **A bateria primeiro**, mantém a prioridade sobre o carro até a água aquecer.

**A bateria da casa continua baixa em dias de sol?** Escolha **Desligado** para dar tempo à bateria para carregar.

**Contador em VA**, como um Linky: com **A bateria primeiro**, o Nova precisa de um valor da rede em W, senão a bateria pode perder a carga para o carro. Como **Potência da rede elétrica**, envie a leitura da rede do sistema de bateria, se tiver uma (em W). Se não tiver, veja [a correção para um Linky](home-meter.md#linky-com-painéis-solares). Sem bateria, ou com **O carro primeiro**, os VA funcionam como estão.

### Potência da rede aceite

A **Potência da rede aceite (W ou VA)** é o que aceita comprar para que o carro atinja 6 A. É 0, a menos que a altere.

Acima de 6 A, só a potência solar adicional aumenta a corrente de carga. Veja como funciona uma margem de 700 W numa fase.

| Excedente | O carro recebe |
|---|---|
| 500 W | nada: 500 + 700 W é menos do que o necessário para 6 A |
| 900 W | 6 A, com complemento da rede |
| 2 300 W | 10 A, só do sol |

**A partir de 1 380 W aceites** (4 140 W em trifásico), o carro carrega a 6 A sem qualquer sol, **também de noite**.

Para carregar a 16 A com sol e rede em conjunto, use o modo **Normal** com um [limite de carga](user-guide.md#definir-um-limite-de-carga) de 16 A. A potência solar disponível continua a ser usada, e a rede fornece o resto. Uma bateria da casa também pode alimentar o carro e descarregar-se.

Esta definição não é usada com **A bateria primeiro**.

### Nuvens, paragens e dias sem sol

Se as leituras do contador pararem, o Nova mantém 6 A durante o tempo abaixo, depois põe em pausa. A limitação de consumo pode pôr a carga em pausa de imediato.

**Continuar a carregar quando o sol baixa (segundos)** define durante quanto tempo a carga continua a 6 A: 300 (5 minutos) por predefinição, 0 para nenhum. Com 300, o carregador liga no máximo 10 vezes por hora. **Com 0, pode ligar e desligar até 40 vezes por hora.** Com **O carro primeiro**, mantenha 300: abaixo de 240, um pequeno excedente pode parar e voltar a arrancar a carga repetidamente. Alguns carros desistem de carregar após várias pausas: aumente o valor.

### Pausa, retoma e paragem

Mudar para **Solar** durante a carga pode reduzir a corrente de imediato. Um temporizador no próprio carregador também pode parar a carga sem que o Nova o detete. [Pausar e retomar](user-guide.md#pausar-e-retomar)

Depois de desligar a carga solar, verifique no ecrã **Carga** se o carro continua a carregar, ou toque em **Retomar**: uma carga que acabava de começar pode ficar em pausa.

### Convém saber

- **Trifásico**: são precisos cerca de 4 100 W de excedente para arrancar, também para um carro que carrega numa só fase.
- **Alguns carros precisam de mais de 6 A** para carregar. O Renault Zoe, por exemplo, precisa de 8 a 10 A.
- A **Limitação de consumo** também pode estar ligada: aplica-se o mais baixo dos dois limites.
- **Dois carregadores num só contador**: use o modo **Solar** num de cada vez, ou deixe a automação da casa repartir o excedente, com a **Potência solar para o carro**.
- O **Valor do contador demasiado antigo após (segundos)** é partilhado com a limitação de consumo. Um valor mais longo faz a limitação de consumo reagir mais tarde quando o contador parar.
- **O seu contador** deve enviar os valores atuais a intervalos fixos. Uma média de um minuto está bem. Uma média de dois minutos ou mais não está.
- **W ou VA**: o Nova conta 1 VA como 1 W. Se tiver um contador em W, prefira-o.
