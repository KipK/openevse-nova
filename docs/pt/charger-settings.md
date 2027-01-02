[English](../en/charger-settings.md) · [Todos os guias](README.md)

# As definições do controlador

O **controlador** é a parte do carregador que executa a carga e as verificações de segurança; o Nova comanda-o. Este guia explica as suas definições. Destina-se ao instalador, ou a quem conhece a palavra-passe do instalador.

[Correntes máximas](#as-três-correntes-máximas) · [Tensão](#nível-de-tensão) · [Cabo](#deteção-do-cabo) · [Segurança](#segurança) · [Calibração](#calibração-da-corrente) · [Reinício](#reiniciar-o-controlador)

Cada definição é guardada automaticamente, e a página mostra depois o valor lido de volta no carregador. Desconecte o carro antes de alterar uma definição do controlador: com o carro conectado, ficam a cinzento. **Não disponível neste carregador** ou **Este carregador não permite alterar esta definição.**: o seu carregador não a oferece.

## As três correntes máximas

Estão em **Definições** > **Instalação elétrica**: a primeira em **Definições do Nova**, as outras duas em **Definições do controlador (módulo EVSE)**. Exemplo: um circuito de 20 A e um carregador de 32 A.

| Definição | O que protege | No exemplo |
|---|---|---|
| **Corrente máxima do circuito** | a instalação elétrica e o disjuntor: o Nova nunca pede mais. É esta a que deve alterar se o circuito mudar | 20 |
| **Máximo do controlador** | o circuito em qualquer momento, também enquanto o Nova não comanda o carregador, por exemplo logo após um reinício | 20 ou menos |
| **Máximo do equipamento** | o próprio carregador | 32 |

- O cursor do circuito para no máximo do equipamento: o carregador não pode dar mais. O do controlador para no mais baixo dos dois. Para o subir, suba primeiro o do circuito, se a instalação e o disjuntor o permitirem.
- Mantenha o máximo do controlador igual ou inferior ao do circuito. Se for inferior, também limita a carga. Se for superior, a página avisa-o.
- O máximo do equipamento é a capacidade impressa no carregador, **e não a do circuito**. Só pode ser definido **uma vez**, e apenas se nunca tiver sido: caso contrário, a página mostra-o sem permitir alterá-lo. **Guardar** só funciona depois de mover o cursor, mesmo que volte ao mesmo valor. Um valor demasiado baixo nunca poderá ser corrigido.

## Nível de tensão

**120 V** ou **208 a 240 V** (o caso da Europa). Para o alterar, escolha primeiro o modo **Desligado** no ecrã **Carga**. Depois, verifique o máximo do controlador antes de sair de **Desligado**.

## Deteção do cabo

O carregador lê então a corrente que o cabo de carga pode transportar.

- **Ligue-a** para uma tomada que aceita um cabo amovível.
- **Deixe-a desligada** se o cabo estiver preso ao carregador: pode recusar carregar, com a falha **Calibre do cabo não encontrado**. Depois, desconecte o carro e desligue-a.

Quando o cabo suporta menos do que os outros limites, o ecrã Carga mostra **O cabo limita a carga a …**. O limite mais baixo prevalece sempre ([as mensagens](troubleshooting.md#porque-é-que-a-carga-está-limitada-ou-em-pausa)).

## Segurança

**Definições** > **Segurança** pede sempre a palavra-passe. Deixe todas as verificações ligadas. **Uma verificação que continua a falhar é motivo para chamar um eletricista, e não para a desligar.**

| Verificação | O que faz | Sem ela |
|---|---|---|
| **Teste do diferencial** | verifica se a proteção do carregador contra fugas de corrente funciona | essa proteção deixa de ser verificada |
| **Teste do díodo** | garante que há um veículo real na extremidade do cabo | o carregador deixa de o garantir |
| **Verificação da ventilação** | recusa carregar um veículo que pede uma divisão ventilada | carrega-o também |
| **Verificação da terra** | verifica a ligação à terra | o carregador pode carregar sem terra |
| **Verificação do relé colado** | verifica se o interruptor interno do carregador abre | a ficha pode ficar com tensão sem veículo, e nada o avisa |
| **Verificação da temperatura** | reduz ou para a carga quando o carregador está demasiado quente | deixa de o fazer |
| **Verificação de sobrecorrente** | para um veículo que consome mais do que o permitido | deixa de o parar |
| **Bloqueio ao arranque** | depois de um reinício, o carregador espera pelo Nova antes de carregar | o carregador pode iniciar uma carga sozinho, mesmo em **Desligado** ou em pausa, ao seu máximo próprio, até o Nova assumir o controlo |

Para desligar uma verificação, leia a frase apresentada e depois toque em **Desligar**. O carregador mostra então o aviso **Uma proteção está desligada**, exceto no caso do teste do diferencial. Para desligar o **Bloqueio ao arranque**, a página pode pedir que escolha primeiro o modo **Desligado**.

- **Teste do diferencial**: desligue-o apenas se o circuito tiver um diferencial próprio. Depois, [reinicie o controlador](#reiniciar-o-controlador) antes da próxima carga.
- **Relé colado**: se o relé estiver colado, a ficha pode estar com tensão neste momento. Desligue o circuito no disjuntor e mande verificar o relé.
- **Temperatura e sobrecorrente**: em alguns controladores, estas duas verificações são uma só definição. Desligar ou ligar uma faz o mesmo à outra, e a página mostra ambas. Se a verificação de sobrecorrente não voltar a ligar-se, ligue primeiro a verificação da temperatura.
- Se o carregador continuar a assinalar uma falha depois de uma verificação ter sido desligada, a página pede que reinicie o controlador.

**Contadores de falhas**: um número que sobe indica um problema; chame um eletricista ([o que contam](troubleshooting.md#o-estado-de-saúde-do-carregador)). **Repor a zero** apaga também o total de energia do próprio controlador; o do Nova mantém-se.

## Calibração da corrente

Em **Definições** > **Contador de energia**. A energia contada, a limitação de consumo e a verificação de sobrecorrente dependem desta medição: altere-a só se uma pinça amperimétrica mostrar uma diferença.

- **Fator de escala**: quanto mais alto, maior é a corrente medida.
- **Desvio (mA)**: uma correção fixa em miliamperes, subtraída à corrente medida. Na maioria das vezes, mantenha o valor mostrado.

Uma pinça amperimétrica mede um só condutor, dentro de um quadro ou de uma caixa: deixe esta medição a um eletricista.

1. **Anote os dois valores mostrados**, por exemplo 220 e 0.
2. Inicie uma carga. Compare a **Corrente medida** (ecrã Carga, **Detalhes**) com a pinça: por exemplo, Nova 15 A, pinça 16 A.
3. Desconecte o carro. Aqui, o Nova lê baixo demais: aumente um pouco o fator, por exemplo para 230. Se o Nova lesse alto demais, baixe-o. Toque em **Guardar**.
4. Conecte o carro outra vez, compare de novo e ajuste até os dois valores ficarem próximos.

**Para voltar atrás**, introduza os valores que anotou e guarde. Alguns controladores mais antigos guardam mal um desvio negativo: o valor mostrado depois de guardar não é então o que introduziu. Introduza 0 como desvio e guarde.

## Tipo de ecrã

Em **Definições** > **Luz e ecrã**, **Tipo de ecrã**: escolha **Cor** ou **Monocromático**, conforme o ecrã do seu carregador.

## Reiniciar o controlador

Em **Definições** > **Firmware**, toque em **Reiniciar o controlador** e depois em **Confirmar reinício**. Aguarde até 25 segundos.

É útil depois de um teste do diferencial falhado, ou depois de uma verificação ter sido desligada. Não reinicia o Nova, não altera nenhuma definição e não repara nada: se a causa ainda existir, a falha volta. Uma carga que estava em pausa continua em pausa.

| Mensagem | O que fazer |
|---|---|
| **Ponha primeiro a carga em pausa.** | Toque em **Pausar** no ecrã Carga |
| **Desconecte primeiro o veículo.** | Desconecte-o. Com uma falha de relé colado, desligue o circuito no disjuntor antes de tocar na ficha |
| **Aguarde um minuto e tente novamente.** | Aguarde |
| **Desligue o circuito no disjuntor e mande verificar o relé.** | Faça-o, sem tentar de novo |
| **Desligue e volte a ligar o carregador no disjuntor.** | Faça-o. Isto cancela uma pausa |
| **A resposta perdeu-se.** | O reinício pode ter acontecido. Veja o ecrã Carga antes de tentar de novo |
| **Assinala uma falha: …** | O controlador reiniciou, mas a falha persiste: veja [resolução de problemas](troubleshooting.md#se-algo-estiver-errado) |
