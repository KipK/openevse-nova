[English](../en/troubleshooting.md) · [Todos os guias](README.md)

# Resolução de problemas

No ecrã **Carga**, toque num aviso ou abra **Detalhes** para ver o que está a travar a carga.

- [A página não abre, ou o carregador mostra uma falha](#se-algo-estiver-errado)
- [A carga abranda ou fica em pausa](#porque-é-que-a-carga-está-limitada-ou-em-pausa)
- [O carregador está quente](#o-carregador-está-quente) ou [uma verificação de segurança está desligada](#o-estado-de-saúde-do-carregador)
- [Os valores enviados por HTTP são recusados ou faltam](#valores-enviados-por-http)
- [Uma atualização não funciona](#uma-atualização-não-funciona)
- [Um idioma não chega](#um-idioma-não-chega)
- [O meu carro está à espera de sol](solar-charging.md#mensagens-no-ecrã-carga) ou [de um período programado](scheduled-charging.md#hora-e-fuso-horário)
- [O carregador está a aguardar leituras do contador](load-shedding.md#quando-algo-parece-errado)
- [O carro seguinte não carrega](#limites-de-carga-e-cortes-de-energia)
- [A bateria do meu carro está em falta ou a carga não para](vehicle.md#quando-um-limite-não-para-a-carga-ou-para-tarde)
- [Esqueci-me da palavra-passe do instalador](installation.md#perdeu-a-palavra-passe-do-instalador)

## Se algo estiver errado

| O que vê | Causa provável | O que fazer |
|---|---|---|
| A página não abre | Telemóvel noutra rede, ou o endereço IP do carregador mudou | Ligue-se à sua Wi-Fi de casa. Procure o endereço IP do carregador na lista de dispositivos do router. Verifique se o carregador tem alimentação |
| **Ligação ao carregador perdida. A ligar de novo…** | A Wi-Fi está fraca, ou o carregador está desligado | Aproxime-se do router e verifique a alimentação |
| **O carregador recusou a ligação em tempo real.** | Há demasiadas páginas ou dispositivos abertos | Feche as outras páginas |
| **Carga desligada** | O modo é **Desligado** | Toque em **Voltar ao modo Normal** |
| **Em pausa. Toque em Retomar para carregar.** | Alguém pôs a carga em pausa, ou o carregador já estava parado quando o Nova reiniciou | Toque em **Retomar** |
| **Toque em Iniciar para carregar.** | Escolheu [iniciar cada carga por si](user-guide.md#iniciar-cada-carga-por-si) | Toque em **Iniciar**. Não há botão? Verifique se o carro está conectado |
| A carga não começa à hora programada | O carro pode ter entrado em repouso enquanto esperava | Verifique o [relógio do carregador e os dias programados](scheduled-charging.md). Se estiverem corretos, veja se o carro está a dormir |
| **Defina primeiro o relógio do carregador.** | O carregador não conhece a hora | Verifique se a sua Wi-Fi chega à Internet |
| **O controlador de carga não responde** | As duas partes do carregador já não comunicam | Desligue o disjuntor do carregador durante um minuto e volte a ligá-lo. Isto cancela uma pausa. Se continuar, chame o seu instalador |
| **Falha do carregador** | O carregador detetou um problema elétrico | Veja abaixo |

**Falha do carregador.** Abra **Detalhes** e anote o nome e o código da falha. Desligue o disjuntor do carregador e depois desconecte o carro. Não toque num cabo danificado. Se nada parecer queimado, volte a ligar o disjuntor uma vez. Se a falha voltar, deixe-o desligado e chame um eletricista.

Para qualquer outra situação (outra rede Wi-Fi, uma palavra-passe perdida, uma atualização), veja o [guia de configuração](installation.md).

## Valores enviados por HTTP

O carregador responde a cada mensagem. `{"accepted":true}` quer dizer que recebeu os valores. Caso contrário:

| Resposta | O que fazer |
|---|---|
| `401` | O token está errado, foi substituído ou revogado. Verifique a linha `Bearer`, ou [crie um token novo](home-meter.md#o-token) |
| `403` | Use o endereço IP do carregador no endereço do remetente |
| `409` `inputs_changed` | Guardaram-se definições enquanto a mensagem chegava. Envie-a outra vez com um valor atual |
| `400` | A mensagem não é uma lista simples de campos e números: sem unidade, sem aspas à volta de um número, sem hora |
| `422` com o nome de um campo | Esse valor não está definido como **HTTP** na página, está fora do intervalo (mA em vez de A, por exemplo), ou a autonomia está na outra unidade |
| `503` | O carregador está ocupado, por exemplo durante uma reposição. A mensagem seguinte resolve |

**A linha diz «O remetente não indicou nenhum valor»:** o remetente enviou `null`. Veja o sensor dele. **«Ainda não chegou nada do remetente.»:** nada chegou desde o último arranque ou desde que guardou. Teste com o exemplo de [`curl`](home-meter.md#enviar-os-valores-por-http).

## Porque é que a carga está limitada ou em pausa?

Vence sempre o limite mais baixo. A mensagem no ecrã Carga indica qual é.

| Mensagem | O que significa |
|---|---|
| **Parada após …, como pedido.** | [O limite desta carga](user-guide.md#parar-esta-carga-após-um-tempo-ou-uma-energia) foi atingido |
| **Parada em …, como pedido.** | [O nível de bateria ou a autonomia que escolheu](vehicle.md#parar-num-nível-de-bateria-ou-de-autonomia) foi atingido |
| **A aguardar um novo valor do carro.** | [O Nova para no próximo valor novo do carro](vehicle.md#quando-um-limite-não-para-a-carga-ou-para-tarde) |
| **O limite definido fixa o máximo.** | Definiu este limite. Aumente-o se quiser |
| **Limite da instalação** | O máximo definido pelo instalador |
| **O cabo limita a carga** | O seu cabo de carga não aguenta mais: [deteção do cabo](charger-settings.md#deteção-do-cabo) |
| **Carregador quente: corrente reduzida para …** | [O carregador protege-se do calor](#o-carregador-está-quente) |
| **Limite do controlador** | O [máximo do controlador](charger-settings.md#as-três-correntes-máximas) |
| **Limite por falta de comunicação com o controlador** | Um limite de segurança quando o Nova perde o contacto com o controlador |
| **Aproxime o cartão para carregar.** | O carregador [pede um cartão](badges.md) |
| Uma mensagem sobre o **sol** | Modo **Solar**: veja [Carga solar](solar-charging.md#mensagens-no-ecrã-carga) |
| Uma mensagem sobre a **programação**, um período ou um **objetivo** | Modo **Programado**: veja [Carga programada](scheduled-charging.md) |
| Uma mensagem sobre a **casa** ou o **contador** | A [limitação de consumo](load-shedding.md) está a proteger o seu disjuntor geral |
| **Falha do carregador** | O carregador parou por segurança. Veja [a tabela acima](#se-algo-estiver-errado) |

Uma etiqueta **Avisos** no topo do ecrã Carga indica que algo precisa da sua atenção. Toque nela para ler mais.

## Uma atualização não funciona

Abra **Definições** > **Firmware**. A versão em uso só muda se a atualização tiver sido bem-sucedida.

| O que a página diz | O que fazer |
|---|---|
| **Não é possível procurar atualizações** | Verifique se o telemóvel ou computador tem Internet. Ou envie o ficheiro de atualização |
| **O carregador não consegue chegar ao GitHub, ou a ligação é lenta demais** | Verifique se o router tem Internet e se a Wi-Fi chega bem ao carregador. Ou envie o ficheiro de atualização |
| **Esta versão ainda não está pronta** | Espere dez minutos e verifique outra vez |
| **Uma carga está em curso** | Toque em **Pausar** no ecrã Carga e tente outra vez |
| **Nenhuma atualização está em curso** | O pedido não chegou ao carregador. Tente outra vez |
| **A atualização não terminou** ou **A transferência falhou** | Tente mais tarde, ou envie o ficheiro de atualização |

[Como atualizar](user-guide.md#atualizar-o-nova) · [Enviar um ficheiro](installation.md#atualizar-o-firmware)

## Um idioma não chega

[Como funcionam os idiomas](user-guide.md#escolher-o-idioma)

| O que vê | O que fazer |
|---|---|
| Nenhum botão de idioma no topo | Os botões só aparecem quando o carregador está na sua Wi-Fi de casa e a rede própria `nova-` está desligada. Se já tiver tocado em **English**, escolha em **Definições** > **Idioma** |
| **O carregador não consegue aceder à Internet.** | Confirme que o router tem Internet. Logo após o arranque do carregador, espere um minuto. Sem Internet, fica em inglês |
| **Tente novamente depois da carga.** | O MQTT está ligado e o carro está a carregar. Espere pelo fim, ou toque em **Pausar** e escolha o idioma outra vez |
| **Remova primeiro um idioma.** | Uma placa Wi-Fi com 4 MB de memória guarda três idiomas. Remova um em **Definições** |
| **Demasiadas tentativas. Tente mais tarde.** | Espere até uma hora |
| **O carregador está ocupado. Tente novamente.** ou **A transferência falhou.** | Espere alguns minutos e, se houver uma atualização em curso, pelo fim dela. Depois tente outra vez |
| Alguns textos estão em inglês depois de uma atualização | Abra a página quando nenhuma carga estiver em curso, e com o carregador ligado à Internet |

## O carregador está quente

Acima de cerca de 65 °C no interior, o carregador reduz sozinho a corrente, até 6 A se for preciso. A carga continua, mais devagar. A corrente normal volta quando arrefecer para cerca de 60 °C. Se aquecer ainda mais, a carga para com uma falha.

- Em pleno sol ou numa caixa fechada, dê-lhe sombra e ar.
- Escolher um [limite de corrente](user-guide.md#definir-um-limite-de-carga) mais baixo também reduz o calor.
- Se acontecer com tempo fresco, ou se sentir cheiro a queimado ou vir uma marca no cabo ou na ficha, desligue o disjuntor e chame um eletricista. Um fio mal apertado aquece.

## O estado de saúde do carregador

**Definições** > **Estado do carregador** mostra **Saúde do carregador**: quantas falhas o carregador contou desde que foi fabricado, e que verificações de segurança estão ligadas.

| Contador | O que conta |
|---|---|
| **Fugas de corrente detetadas** | A eletricidade escapou por outro caminho que não o carro, e o carregador cortou a alimentação |
| **Falhas de terra** | O carregador não encontrou a ligação à terra da casa |
| **Falhas de relé colado** | O interruptor dentro do carregador não abriu quando devia |

Estes contadores nunca descem sozinhos, e param em cerca de 250. Um número antigo não é um problema em si: em alguns carregadores, um simples corte de energia acrescenta uma falha de terra. Observe se um número **aumenta**. Se aumentar, chame um eletricista. Para um relé colado, desligue primeiro o disjuntor do carregador.

**Uma verificação de segurança está desligada.** Uma das proteções do carregador foi desligada nas definições. Pergunte ao seu instalador porquê, e peça que a volte a ligar ([o que faz cada verificação](charger-settings.md#segurança)). O autoteste do DDR pode estar desligado sem aviso: não é preciso quando o circuito já tem um DDR próprio.

**Não comunicado** quer dizer que o carregador não tem esta verificação, ou que o Nova não consegue saber.

## Limites de carga e cortes de energia

**Para continuar a carregar**, espere 30 segundos e depois toque em **Retomar sem limite** ou prima brevemente o botão do carregador. Pode também definir um novo limite. A carga retoma então, a menos que a tenha pausado.

Desconectar o carro, ou escolher **Limite de carga** > **Esta carga** > **Remover o limite**, remove o limite. Remover um limite já atingido pode reiniciar a carga. **Retomar**, **Boost** ou sair de **Desligado** também remove um limite atingido.

Uma pausa, uma mudança de modo ou uma falha deixa um limite ativo até ser atingido.

**Depois de um corte de energia ou de um reinício**

- O limite continua lá. Um limite já atingido fica guardado de imediato, e a carga continua parada.
- Um limite ainda não atingido pode voltar a contar até 5 minutos de carga: o carro recebe então um pouco mais.
- Um limite definido ou removido nos 30 segundos antes do corte pode perder-se, ou voltar.
- Se trocou de carro durante o corte, o carregador nem sempre consegue distinguir.

**Quando o carro seguinte não carrega.** Normalmente, basta desconectar. Depois de um corte de energia ou de um reinício, o carregador pode não ter visto o carro sair, por exemplo quando há um temporizador de atraso definido no próprio carregador. Toque em **Retomar sem limite** ou em **Retomar**.

## Programação depois de um corte de energia

A carga pode ultrapassar o objetivo em até cinco minutos de carga. Se trocou de carro durante o corte e a carga ficou retida, o Nova pode continuar a contar a energia do carro anterior. Verifique o objetivo antes de o aumentar ou de iniciar um **Boost**.
