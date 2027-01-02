[English](../en/user-guide.md) · [Todos os guias](README.md)

# Carregar o seu carro

## Encontrar o carregador outra vez

1. Ligue o seu telemóvel ou computador à Wi-Fi de casa.
2. No navegador, abra o endereço indicado durante a [primeira configuração](installation.md), por exemplo `http://nova-a1b2c3.local`.
3. Guarde a página nos marcadores ou [instale o Nova no seu telemóvel](https-access.md).

Se o nome `.local` não funcionar, encontre o endereço IP do carregador na lista de dispositivos do seu router. Abra esse endereço, por exemplo `http://192.168.1.50`.

## Carregar o carro

Conecte o carro e escolha **Normal** no ecrã **Carga**. A carga começa sozinha quando as condições o permitem, a menos que tenha escolhido [iniciar cada carga por si](#iniciar-cada-carga-por-si). Se tiver pausado a carga antes, toque em **Retomar**.

Procure **A carregar agora**. Se o ecrã pedir um cartão, veja [Carregar com um cartão](badges.md). Se o carro estiver à espera ou carregar devagar, abra **Detalhes** ou consulte a [resolução de problemas](troubleshooting.md).

## Modos de carga

| Quero… | Modo |
|---|---|
| Carregar o mais depressa possível | **Normal** |
| Usar a energia solar excedente | [**Solar**](solar-charging.md) |
| Carregar em horas específicas | [**Programado**](scheduled-charging.md) |
| Manter a carga desligada, mesmo depois de um corte de energia | **Desligado** |

**Solar** e **Programado** aparecem depois de os ativar. Precisa de sair mais cedo? Use [**Boost**](scheduled-charging.md#preciso-do-carro-já) em qualquer dos dois modos. Para sair de **Desligado**, escolha **Normal**.

## Pausar e retomar

Toque em **Pausar** e, quando estiver pronto, em **Retomar**. Um toque curto no botão do carregador faz o mesmo, exceto se o modo for **Desligado**. Passar para **Solar** ou **Programado** também termina a pausa.

O carregador espera pelo menos 30 segundos depois de uma pausa. Toque em **Manter em pausa** durante a contagem decrescente **Retoma em** para cancelar a retoma.

**Um reinício ou um corte de energia cancela uma pausa.** O carro pode voltar a carregar sozinho ou esperar por **Retomar**. Escolha **Desligado** para o manter parado.

## Iniciar cada carga por si

Prefere que o carro espere pela sua ordem? Abra **Definições** > **Veículo** (palavra-passe do instalador), marque **Arranque manual** e depois **Guardar**, logo abaixo. Está desativado ao início.

Exemplo: conecta o carro às 18 h. O ecrã mostra **Toque em Iniciar para carregar.** Toque em **Iniciar** e o carro carrega até o desconectar. Da próxima vez, volta a esperar.

- Também pode ligar **Charge enabled** no [Home Assistant](home-assistant.md#aceitar-comandos), ou premir brevemente o botão do carregador, nos carregadores em que esse botão pausa a carga. Se a carga parar logo outra vez, use a página.
- Aplica-se só ao modo **Normal**. **Solar**, **Programado** e **Boost** não esperam por **Iniciar**. Um carro que esteja só à espera do sol ou de um período programado passa a esperar por **Iniciar** se depois escolher **Normal**.
- Um **Iniciar** basta até desconectar o carro. **Depois de um corte de energia, uma carga já iniciada continua sozinha.** Um carro ainda não iniciado continua à espera.
- Se a [limitação de consumo](load-shedding.md) segurar a carga, pode tocar em **Iniciar** mesmo assim: a carga começa quando houver margem.
- Se o carregador não vir o carro, por exemplo logo após um corte de energia, **Iniciar** vale durante um minuto. Se o ecrã voltar a pedir, toque outra vez.
- Ligar a opção não para uma carga em curso.
- Onde for [exigido um cartão](badges.md), o cartão é o arranque.
- **Não impede que outros carreguem**: qualquer pessoa na sua Wi-Fi pode tocar em **Iniciar**.

## Definir um limite de carga

Para abrandar a carga, abra **Limite de carga** (à direita, num computador).

1. Escolha **Permanente** ou **Temporário**.
2. Defina a corrente entre 6 A e o máximo do instalador.
3. Para um limite temporário, escolha uma duração entre 5 minutos e 24 horas.
4. Toque em **Aplicar limite**.

Um limite temporário precisa do [relógio do carregador](scheduled-charging.md#hora-e-fuso-horário). Quando o tempo acabar, ou tocar em **Remover o limite**, volta a aplicar-se o limite permanente.

## Parar esta carga após um tempo ou uma energia

Para acrescentar 10 kWh ou carregar duas horas só desta vez, siga estes passos.

1. Abra **Limite de carga** > **Esta carga**.
2. Escolha **Energia** (de 1 a 200 kWh) ou **Duração** (de 5 minutos a 24 horas).
3. Defina o valor e toque em **Aplicar limite**.

A contagem começa agora ou, se o carro estiver desconectado, quando o conectar da próxima vez. As pausas não contam. O carro pode parar mais cedo.

Depois de atingir o limite, espere 30 segundos antes de tocar em **Retomar sem limite**. Desconectar o carro remove normalmente o limite. [O que acontece depois de um corte de energia?](troubleshooting.md#limites-de-carga-e-cortes-de-energia)

Se o Nova receber os valores do seu carro, pode também escolher **Bateria** ou **Autonomia**, por exemplo para parar nos 80 %: veja [A bateria do meu carro](vehicle.md).

Qualquer pessoa na sua Wi-Fi pode parar a carga e alterar este limite, e também iniciar a carga, a menos que seja exigido um [cartão](badges.md) para a iniciar. Nunca conte com ele para a segurança elétrica.

## O ecrã Carga

![O ecrã Carga: potência num bloco verde preenchido com a bateria do carro, máximo permitido, bateria, energia, tempo, modo e o botão Pausar](../images/en/charging.png)

No topo do ecrã está o que está a acontecer, por exemplo **Nenhum veículo conectado**, **Veículo conectado**, **A carregar agora** ou **Carga em pausa**. Uma etiqueta, **Conectado** ou **Desconectado**, indica o estado do carro nos outros casos.

Durante uma carga, este bloco enche-se como um indicador: com a bateria do seu carro, ou então com o que um limite de carga já usou. A linha tracejada marca o nível da bateria onde a carga para. Sem nenhum dos dois, o bloco fica de uma cor lisa.

| No ecrã | O que significa |
|---|---|
| **kW** e **A** | a rapidez com que o carro carrega, e a corrente que consome |
| **Máximo permitido** | a corrente máxima que o carro pode receber neste momento |
| **Limite escolhido** | o limite que escolheu |
| **Bateria** ou **Autonomia** | o valor do seu carro, se o [Nova o receber](vehicle.md) |
| **Energia fornecida** | energia entregue desde que o carro foi conectado |
| **Tempo de carga** | tempo de carga desde que o carro foi conectado |

**Detalhes** mostra todos os limites e o que bloqueia a carga. Um valor a cinzento é antigo. O controlador só indica a capacidade de um cabo amovível quando é inferior ao seu próprio máximo; caso contrário, o Nova mostra, por exemplo, **32 A ou mais**.

## A luz do carregador

Alguns carregadores têm uma luz colorida na sua placa Wi-Fi; outros não têm nenhuma. A cor mostra o que o carregador está a fazer.

| Cor | Significado |
|---|---|
| **Verde** | nenhum carro conectado |
| **Amarelo** | carro conectado, sem carregar |
| **Azul-petróleo** (verde-azulado) | a carregar |
| **Violeta** | em pausa, **Desligado**, ou à espera da sua autorização: cartão, **Iniciar**, programação. Com ou sem carro |
| **Vermelho** | falha: veja [resolução de problemas](troubleshooting.md#se-algo-estiver-errado) |
| **Branco** | estado ainda desconhecido, por exemplo logo após o arranque, ou ligação perdida dentro do carregador |

- **Fixa**: o carregador está ligado à sua Wi-Fi de casa.
- **Pisca devagar**: a Wi-Fi própria do carregador está ligada, por exemplo durante a configuração.
- **Pisca depressa**: o carregador está a ligar-se à sua Wi-Fi de casa.
- **Um, dois ou três piscos** a cada 2 segundos: alguém está a usar [o botão da placa Wi-Fi](installation.md#o-botão-da-placa-wi-fi).
- Uma falha fica sempre em vermelho fixo.

Ao ligar, a luz mostra vermelho, verde e azul, um de cada vez: é um teste.

Quando nada muda, a luz repousa: ao fim de 1 minuto escurece, a menos que tenha escolhido outra coisa. Uma alteração, um aviso, uma falha, ou um carro conectado ou desconectado, volta a acendê-la; o vermelho mantém-se durante uma falha. Um toque curto no botão do carregador também pode acordá-la, mas **também pausa ou retoma a carga** (exceto em **Desligado**).

Para alterar o brilho e o tempo até ao repouso, abra **Definições** > **Luz e ecrã**. Pede a [palavra-passe do instalador](installation.md#a-palavra-passe-do-instalador), a menos que a página esteja aberta.

**A luz não é um sinal de segurança.** A cor nunca indica que um cabo ou uma ficha pode ser tocado em segurança.

## O ecrã do carregador

Se o seu carregador tiver um ecrã de duas linhas, o Nova pode escrever nele, em inglês, francês, espanhol, alemão, checo, neerlandês, italiano, português ou húngaro, sem acentos. Não é transferido nada. O ecrã não consegue mostrar chinês, japonês ou coreano. Exige um controlador na versão 8.2.3 ou mais recente: veja **Versão do controlador** em **Definições** > **Estado do carregador**.

Abra **Definições** > **Luz e ecrã**, escolha um idioma em **Texto do ecrã**, por exemplo **English**, e depois **Guardar**, logo abaixo. O idioma da sua página aparece primeiro na lista, quando o ecrã o consegue mostrar. Esta escolha é só para o ecrã. A opção **O próprio carregador** devolve o ecrã ao carregador.

A primeira linha indica o que o carregador está a fazer, e a corrente. A segunda mostra, à vez, a energia desta carga, o próximo início ou fim programado e o endereço da página do Nova. Por exemplo, durante uma carga:

    Charging  15.8 A
    Session 12.4 kWh

- O ecrã toma a cor da luz, sem piscar. Escurece após o tempo até ao repouso, mas fica aceso durante uma carga. Para o manter sempre aceso, desmarque **Apagar o ecrã em repouso**.
- **Uma falha é sempre mostrada pelo próprio carregador**, seja qual for a sua escolha.
- Se o Nova parar ou perder a ligação ao carregador, o último texto e a última cor podem ficar no ecrã. Não confie neles nesse caso; desligar e voltar a ligar o disjuntor do carregador apaga-os.

Com o texto do próprio carregador, uma pausa com um carro conectado aparece a branco no ecrã, enquanto a luz está violeta.

## Energia

O ecrã Carga mostra a energia e o tempo de carga desde que o carro foi conectado. Os números mantêm-se depois de desconectar, até conectar o carro seguinte.

O total desde que o contador começou está em **Definições** > **Estado do carregador**, em **Energia total**.

A energia é uma estimativa. O seu carro pode mostrar um pouco menos por causa das perdas de carga.

Para mudar o tema, abra [Definições](installation.md#definições).

## Histórico

O separador **Histórico** lista as suas últimas 50 cargas, da mais recente para a mais antiga: quando conectou o carro, a energia fornecida e o tempo de carga, sem as pausas. Uma carga aparece quando o carro é desconectado. Por exemplo:

    5/4/27, 1:30 AM    12.4 kWh    2:05:10

A 4 de maio de 2027, às 1:30 da manhã, conectou o carro; o carro recebeu 12,4 kWh em 2 horas e 5 minutos de carga.

![O separador Histórico: uma linha por carga, com a data, a energia e o tempo](../images/en/history.png)

- **As cargas com menos de 0,1 kWh não são guardadas**, para que uma ficha defeituosa que liga e desliga não encha a lista.
- **Data desconhecida**: o Nova nunca soube a hora antes de a carga terminar, por exemplo porque o router ficou desligado após um corte de energia. A carga em curso durante a atualização que trouxe o Histórico também não tem data.
- **Após um corte de energia**, perdem-se no máximo os últimos 5 minutos de contagem. Uma carga que terminou pouco antes do corte pode faltar na lista, ou mostrar um pouco menos de energia.
- **Qualquer pessoa na sua rede doméstica pode ler a lista**, sem palavra-passe.
- **Só uma reposição de fábrica a apaga.** Repor o contador de energia a zero não a apaga.

## Escolher o idioma

A página está em inglês. Pode acrescentar francês, espanhol, alemão, checo, neerlandês, italiano, português, húngaro, chinês (simplificado), japonês ou coreano.

**No topo da página.** Se o seu telemóvel estiver num destes idiomas e o carregador ainda não o tiver, aparecem dois botões no topo, por exemplo **Português** e **English**. Toque em **Português**: o carregador transfere o português, e depois a página muda. Toque em **English** para continuar em inglês: os botões não voltam a aparecer neste navegador.

**Nas Definições.** Abra **Definições** e escolha em **Idioma**. Para remover um idioma, toque em **Remover** com o nome dele, logo abaixo, por exemplo **Remover Deutsch**.

- Uma única transferência basta para a casa inteira. Cada telemóvel ou computador mantém a sua própria escolha.
- Se a placa Wi-Fi tiver 4 MB de memória, o carregador guarda **três** idiomas acrescentados. Para acrescentar um quarto, remova primeiro um. Com 16 MB, guarda **todos**.
- Não é preciso palavra-passe: qualquer pessoa na sua Wi-Fi pode acrescentar ou remover um idioma.
- O carregador precisa da Internet e da hora, que obtém pela Internet. Sem Internet, fica em inglês por enquanto.
- **Com o MQTT ativo**, acrescente um idioma entre duas cargas, não durante uma. O MQTT é interrompido durante 30 segundos, no máximo, e volta sozinho.
- Os seus idiomas são mantidos após uma atualização. A primeira página aberta num idioma atualiza-o, quando nenhuma carga está em curso. Até lá, os textos novos ficam em inglês.

**A sua página estava em francês e agora está em inglês?** Uma versão de desenvolvimento anterior tinha o francês incorporado. Toque uma vez em **Français** no topo.

As janelas de ajuda «?» e estes guias existem em todos estes idiomas. As imagens mostram a página em inglês. Problema? Veja [Um idioma não chega](troubleshooting.md#um-idioma-não-chega).

## Atualizar o Nova

O seu carregador pode obter sozinho uma versão publicada do Nova: é a **Atualização online**. O carregador e o seu telemóvel ou computador precisam ambos de Internet. (A **Atualização manual**, logo abaixo na página, serve para [enviar pessoalmente um ficheiro](installation.md#atualizar-o-firmware).)

1. Abra **Definições** > **Firmware** e desbloqueie a página se for pedido.
2. Em **Atualização online**, em **Versões**, mantenha o canal indicado, ou [escolha outro](#qual-canal).
3. Toque em **Procurar atualizações**. A página mostra **Versão** com a ligação **Novidades**, ou diz **Não há outra versão neste canal.**
4. Toque em **Instalar** (o botão mostra a versão). Uma janela pede confirmação, com a palavra-passe do instalador outra vez, a menos que a página esteja aberta.

A transferência demora alguns minutos. **A carga espera durante a atualização**, por isso planeie-a quando o carro puder esperar. Se o carro estiver a carregar, toque primeiro em **Pausar**.

Pode fechar a página: o carregador continua sozinho. Abra-a outra vez para ver o progresso. No fim, o carregador reinicia e mostra a nova versão em **Versão em uso**. As suas definições são mantidas e, se a nova versão não arrancar bem, a anterior volta.

### Qual canal?

| Canal | O que recebe | Para quem |
|---|---|---|
| **Estável** | As versões terminadas, por exemplo `v1.2.0` | Todos. **Em caso de dúvida, escolha este** |
| **Beta** | A próxima versão antes de estar terminada, por exemplo `v1.3.0-beta.2` | Para quem quer experimentar cedo e comunicar problemas |
| **De desenvolvimento** | As últimas alterações, identificadas por 7 caracteres, por exemplo `1a2b3c4`. Pode mudar todos os dias | Para quem ajuda a testar uma correção, por exemplo |

**Beta** e **De desenvolvimento** são **versões de teste**, pouco ou nunca experimentadas num carregador real: a página avisa. Uma versão de desenvolvimento pode nem ter passado em todos os testes automáticos. Um canal pode ainda não ter nada: a página diz então **Não há outra versão neste canal.**

A página não guarda a sua escolha: começa no canal da versão em uso. Depois de instalar uma versão estável, volta a ficar em **Estável**, por isso escolha **Beta** outra vez para a beta seguinte.

### Antes de instalar uma versão anterior

A página diz **Esta versão pode ser mais antiga** quando não consegue saber se a versão é mais recente. É sempre o caso de uma versão de desenvolvimento.

1. **Transfira primeiro as definições**: **Definições** > **Firmware**, **Ficheiro das definições**, [Transferir as definições](installation.md#guardar-e-restaurar-as-definições). Uma versão anterior pode recusar este ficheiro: só tem a certeza de o poder usar depois de voltar à versão mais recente.
2. Depois da instalação, **verifique os seus limites e proteções**. Uma versão anterior ignora, sem o dizer, as definições que não conhece.
3. **Se o Nova ficar em Desligado ou recusar a sua palavra-passe**, desligue e volte a ligar o carregador no disjuntor: a versão mais recente regressa. Regressa com o seu próprio modo, por exemplo **Normal**, e pode começar a carregar. Para ficar parado, toque outra vez em **Desligado** antes de desligar o carregador, ou desconecte o carro. Se a versão mais recente não regressar, instale-a outra vez a partir desta página. Nunca use para isso o [botão de reposição da placa Wi-Fi](installation.md#o-botão-da-placa-wi-fi): apaga as suas definições.

**Sem Internet, ou com uma ligação lenta?** Use a **Atualização manual**: pode sempre [enviar o ficheiro de atualização](installation.md#atualizar-o-firmware) a partir do telemóvel ou do computador. As versões publicadas estão na [página de Releases](https://github.com/KipK/openevse-nova/releases) do projeto. Por exemplo, transfira o ficheiro em casa e depois envie-o pela Wi-Fi própria do carregador.

## Se algo estiver errado

[Encontre a sua mensagem e o que fazer a seguir](troubleshooting.md).
