[English](../en/installation.md) · [Todos os guias](README.md)

# Configurar e manter o carregador

[Antes de instalar](#antes-de-instalar-o-nova) · [Primeira configuração](#primeira-configuração) · [Atualizações](#atualizar-o-firmware) · [Palavra-passe perdida](#perdeu-a-palavra-passe-do-instalador) · [Botão da placa Wi-Fi](#o-botão-da-placa-wi-fi)

> A instalação elétrica é feita por um eletricista qualificado. A **corrente máxima** definida no Nova tem de corresponder ao circuito: se for demasiado alta, pode sobreaquecer os cabos.

## Antes de instalar o Nova

O seu carregador ainda tem o firmware original? Siga [Passar para o Nova](switch-to-nova.md).

Uma placa nova, ou um carregador que já não responde? Siga [Instalar o Nova por USB](install-usb.md): uma página do site do Nova instala-o a partir do seu navegador, sem ficheiros para transferir.

O seu carregador tem dois programas: o Nova, e o do **controlador**, a placa que trata da segurança elétrica. O Nova precisa de um controlador na **versão 8.2.3 ou mais recente**. Se o seu for mais antigo, mande atualizá-lo primeiro: o Nova não o pode fazer. Depois de o Nova estar a funcionar, a versão aparece em **Versão do controlador**, em **Definições** > **Estado do carregador**, com um aviso se for demasiado antiga.

Com uma versão mais antiga, a carga pode ficar bloqueada. Ou, depois de uma falha de energia, pode arrancar antes de o Nova aplicar as suas definições: cartão, programação, limite de corrente.

Se um carregador mais antigo começar a carregar sozinho por causa de um temporizador definido no seu próprio ecrã, desligue esse temporizador. Use antes a [programação](scheduled-charging.md) do Nova.

## Primeira configuração

É preciso o carregador ligado à corrente, um telemóvel ou computador, e o nome e a palavra-passe do Wi-Fi de casa.

Num carregador novo, a configuração está em inglês. Os passos abaixo indicam as palavras que aparecem, com o seu significado entre parênteses. Depois de o carregador estar no Wi-Fi de casa, a primeira página que abrir aí propõe-lhe [o seu idioma](user-guide.md#escolher-o-idioma).

1. Na lista de redes Wi-Fi do seu telemóvel, escolha a rede chamada `nova-` seguida de seis caracteres, por exemplo `nova-a1b2c3`. A sua palavra-passe é `openevse`. É o Wi-Fi próprio do carregador, chamado **ponto de acesso**.
2. Muitas vezes, uma página abre sozinha. Toque em **Open in browser** (abrir no navegador) ou em **Continue here** (continuar aqui). Se nada abrir, escreva `http://192.168.4.1` no seu navegador.
3. Toque em **Start setup** (iniciar configuração).
4. **Create the installer password** (criar a palavra-passe do instalador): de 6 a 32 caracteres, sem acentos. Anote-a: [uma palavra-passe perdida é difícil de recuperar](#perdeu-a-palavra-passe-do-instalador).
5. **Access-point password** (palavra-passe do ponto de acesso): para substituir `openevse`, introduza a sua própria palavra-passe de pelo menos 8 caracteres e toque em **Confirm password change** (confirmar alteração da palavra-passe). Ou toque em **Skip this step** (saltar este passo).
6. **Installer maximum** (máximo do instalador): defina a **Maximum current of the circuit** (corrente máxima do circuito), por exemplo 16 A. Em **Phase count** (número de fases), escolha **Single-phase** (monofásico) ou **Three-phase** (trifásico). Se tiver dúvidas, pergunte ao eletricista. Marque **I confirm commissioning.** (confirmo a colocação em funcionamento) e toque em **Save** (guardar).

   Se houver um carro conectado, a carga pode começar cerca de 60 segundos depois.

7. **Connect to Wi-Fi** (ligar o Nova ao Wi-Fi): toque em **Scan** (procurar redes), escolha a rede de casa, introduza a sua palavra-passe e toque em **Connect** (ligar). Para usar o carregador sem o Wi-Fi de casa, toque em **Skip this step** (saltar este passo): depois só lhe acede pelo seu próprio Wi-Fi.
8. Anote os dois endereços mostrados. Depois toque em **Finish: switch off the setup network and open Nova on my network** (concluir: desligar a rede de configuração e abrir o Nova na rede).
9. Se a página não voltar sozinha, ligue o telemóvel ao Wi-Fi de casa e abra um dos dois endereços.

![O passo de configuração em que define a corrente máxima e escolhe o número de fases](../images/en/setup.png)

## A palavra-passe do instalador

Protege as definições. Introduza-a e toque em **Desbloquear**. Recarregar a página mantém-no desbloqueado; um novo separador volta a pedi-la. As páginas bloqueiam sozinhas após 10 minutos sem uso, e ao fim de uma hora em qualquer caso. Toque no cadeado no topo da página (**Bloquear**) quando terminar, sobretudo num dispositivo partilhado. Após 5 palavras-passe erradas, tem de esperar, cada vez mais tempo.

## Escolher as páginas que pedem a palavra-passe

No início, todas as páginas de definições pedem a palavra-passe, exceto a **Programação**. Para o alterar, abra **Definições** > **Acesso**, desmarque a página em **Páginas protegidas**, introduza a palavra-passe do instalador e toque em **Guardar**. O **Acesso**, a **Instalação elétrica** e a **Segurança** pedem sempre.

Por exemplo, deixe a **Solar** aberta para que todos em casa possam ativar a carga solar e alterar as suas definições sem palavra-passe. Escolher o modo **Solar** no ecrã **Carga** nunca precisa dela.

**Qualquer pessoa pode usar uma página aberta**: todos os dispositivos do Wi-Fi de casa ou do Wi-Fi próprio do carregador, e qualquer pessoa na Internet se tiver tornado o Nova acessível a partir daí. Antes de abrir uma página:

- **Limitação de consumo**, **Solar**, **Medições**, **MQTT**: valores errados podem impedir a limitação de consumo de proteger o disjuntor geral.
- **Contador de energia**: qualquer pessoa pode pôr o total a zero, de forma definitiva, ou alterar a [calibração da corrente](charger-settings.md#calibração-da-corrente), e valores errados podem impedir a limitação de consumo e a verificação de sobrecorrente de proteger.
- **Rede**: alguém pode ligar o carregador a outra rede. Uma máquina aí que tenha o endereço do seu broker MQTT recebe então a sua palavra-passe.
- **Firmware**: qualquer pessoa pode [reiniciar o controlador](charger-settings.md#reiniciar-o-controlador), e pode ser instalado qualquer firmware. Este pode alterar tudo, incluindo os limites elétricos e as verificações de segurança, ler as suas palavras-passe do Wi-Fi e do MQTT, e manter-se mesmo que volte a proteger a página.
- **O Wi-Fi próprio do carregador também conta.** Arranca sozinho quando o Wi-Fi de casa se perde, e qualquer pessoa pode descobrir a sua palavra-passe de fábrica, `openevse`. Altere-a primeiro, em **Rede**.

Uma reposição de fábrica a partir da página pede sempre a palavra-passe.

Um contador ou uma automação da casa que envie valores por HTTP não precisa de palavra-passe, mas precisa de um [token](home-meter.md#o-token), criado em **Definições** > **Acesso**.

## Atualizar o firmware

O firmware é o próprio Nova. A forma mais simples é deixar [o carregador transferi-lo](user-guide.md#atualizar-o-nova) (**Atualização online**). Para o enviar pessoalmente (**Atualização manual**), precisa do **ficheiro de atualização** da placa Wi-Fi do carregador. As versões publicadas estão na [página de Releases](https://github.com/KipK/openevse-nova/releases) do projeto: use `nova-esp32-vX.Y.Z.bin`, em que `vX.Y.Z` é a versão. É o mesmo ficheiro para todas as placas. Os ficheiros com `usb` no nome não servem para esta página. **Instale apenas ficheiros do Nova, de uma fonte em que confie.** O Nova verifica o ficheiro, mas não verifica a assinatura do editor. Outro firmware pode ignorar a sua corrente máxima.

1. Se o carro estiver a carregar, toque em **Pausar**.
2. Abra **Definições** > **Firmware**. Desbloqueie a página se estiver protegida.
3. Em **Atualização manual**, escolha o ficheiro em **Imagem do firmware**.
4. Toque em **Rever a instalação**. Na janela que abre, introduza outra vez a palavra-passe do instalador se a página estiver protegida, e depois toque em **Instalar firmware**.
5. Espere que o Nova reinicie. Não corte a alimentação.

As suas definições são mantidas. Se a nova versão não arrancar bem, o carregador volta à anterior e indica **A atualização falhou. Versão anterior em uso.**

Para repor o firmware original do carregador, veja [Voltar ao firmware original](switch-to-nova.md#voltar-ao-firmware-original).

## Guardar e restaurar as definições

Em **Definições** > **Firmware**, **Ficheiro das definições**, pode guardar as suas definições num ficheiro no telemóvel ou no computador, por exemplo antes de substituir a placa Wi-Fi.

**No ficheiro**: a programação, a limitação de consumo, a solar, as medições, o veículo, a luz, o texto do ecrã, as opções de arranque e o seu limite de corrente. **Não está lá**: as palavras-passe, o token, a rede, o broker MQTT, os cartões, as páginas abertas sem palavra-passe, as definições do controlador, o total de energia e o histórico. Guarde o ficheiro só para si, mesmo assim: descreve a sua casa.

**Para guardar**, toque em **Transferir as definições**.

**Para restaurar**:

1. Numa placa nova, faça primeiro [a primeira configuração](#primeira-configuração), com a mesma corrente máxima, fases e tensão. Se alterou a tensão, reinicie o Nova. Se usar MQTT, configure também o broker.
2. Escolha **Desligado** no ecrã **Carga**.
3. Em **Definições** > **Firmware**, escolha o ficheiro. Ainda não se altera nada: a página lista o que vai mudar, por exemplo `power_limit_w: 9000 → 6000`. Se não houver diferenças, a página diz isso e não há botão **Restaurar**.
4. Leia a lista, sobretudo a limitação de consumo e as medições, e depois toque em **Restaurar**. Fique na página até indicar que as definições foram restauradas.
5. Se o seu contador enviar os valores por HTTP, crie um token em **Definições** > **Acesso** e entregue-o ao remetente. Veja **Definições** > **Medições**: os valores têm de chegar e estar certos. Se usar um [limite de potência recebido](home-meter.md#limite-de-potência-recebido), envie-o de novo: até lá, só se aplica o seu próprio limite. O **Limite de potência aplicado**, em **Limitação de consumo**, mostra-o.
6. Escolha outra vez o modo no ecrã **Carga**.

**Se a restauração parar a meio**, a página indica em que definição. O que foi enviado antes mantém-se, e o resto fica como estava. Verifique que o carregador continua em **Desligado**, corrija o que a mensagem indica, e depois escolha o ficheiro outra vez: só é enviado o que falta.

## Recomeçar do zero

Se souber a palavra-passe, a opção **Repor de fábrica**, na página **Firmware**, em **Reinício e reposição**, apaga todas as definições, palavras-passe, cartões, total de energia e o [histórico](user-guide.md#histórico). É-lhe pedida a palavra-passe e que escreva `factory-reset`. Os idiomas acrescentados mantêm-se. Depois, faça outra vez [a primeira configuração](#primeira-configuração). Se o ecrã **Carga** mostrar então uma pausa, toque em **Retomar**.

## Perdeu a palavra-passe do instalador

Não há forma de a ler nem de a alterar a partir da página, e as páginas abertas não ajudam: o **Acesso** continua a pedir a palavra-passe. Tem de apagar o carregador com [o botão da sua placa Wi-Fi](#o-botão-da-placa-wi-fi), e depois fazer outra vez [a primeira configuração](#primeira-configuração). Todas as definições se perdem.

O mesmo botão ajuda se o Nova disser que as credenciais do instalador são ilegíveis. Mas se o Nova também mostrar **Armazenamento só de leitura**, não abra o carregador por isso: o botão não consegue apagar nada. Nesse caso, ou se o botão não funcionar, a placa Wi-Fi tem de ser ligada a um computador por USB, apagada, e [o Nova instalado de novo](install-usb.md).

## O botão da placa Wi-Fi

A placa Wi-Fi tem um botão pequeno próprio, muitas vezes marcado `BOOT` ou `GPIO0`. Não é o botão da frente do carregador.

> **Perigo: tensão da rede.** Este botão está dentro do carregador, que tem de ser aberto: deixe-o a um eletricista qualificado. Só funciona com o carregador ligado à corrente, por isso as partes com tensão ficam ao alcance.

A luz da placa pisca para o guiar. Se o [Nova escrever no ecrã do carregador](user-guide.md#o-ecrã-do-carregador), também indica o que fazer.

### Ligar o Wi-Fi próprio do carregador

Por exemplo, mudou de router e o carregador já não está na sua rede.

1. Mantenha o botão premido durante cerca de 3 segundos: a luz dá **um pisco** a cada 2 segundos.
2. Solte-o. A rede `nova-` aparece em alguns segundos e fica 5 minutos. O Wi-Fi de casa pode cair por um momento.
3. Ligue-se a ela, abra `http://192.168.4.1` e depois **Definições** > **Rede**.

Nada é apagado, e as palavras-passe mantêm-se. Durante estes 5 minutos, qualquer pessoa próxima que conheça a palavra-passe deste Wi-Fi pode usar as [páginas abertas](#escolher-as-páginas-que-pedem-a-palavra-passe).

### Apagar tudo

Isto apaga todas as definições, palavras-passe, cartões, total de energia e o histórico, de forma definitiva. Para isto, o carregador não precisa da sua palavra-passe. Também funciona numa placa retirada do carregador, alimentada sem o seu controlador.

1. Desconecte o carro.
2. Mantenha o botão premido durante cerca de 12 segundos, até a luz dar **dois piscos** a cada 2 segundos, e solte-o. Ainda não se apaga nada.
3. A luz dá **três piscos**. Em 10 segundos, mantenha o botão premido outra vez durante 3 segundos, e depois solte-o. Para cancelar, não faça nada.
4. Não toque outra vez no botão até o carregador ter reiniciado.
5. Faça [a primeira configuração](#primeira-configuração) **logo**: até lá, o Wi-Fi do carregador tem a palavra-passe de fábrica, `openevse`, e qualquer pessoa próxima pode escolher a palavra-passe do instalador.
6. Se o ecrã **Carga** mostrar então uma pausa, toque em **Retomar** antes da primeira carga.

Se o carregador não tiver reiniciado ao fim de 2 minutos, desligue-o e volte a ligá-lo no disjuntor. Se então pedir a primeira configuração, foi apagado. Se não, recusou: havia um carro conectado, foi mostrada uma falha, uma atualização estava em curso, o armazenamento era só de leitura, ou o controlador do carregador não respondeu. Pode então estar em **Desligado**: escolha o modo outra vez, e recomece sem carro. Se continuar a recusar, resta apenas o método por USB acima.

## Se algo estiver errado

| O que vê | Causa provável | O que fazer |
|---|---|---|
| A rede Wi-Fi `nova-` voltou | O carregador não consegue chegar ao Wi-Fi de casa há mais de um minuto | Verifique o router. Para mudar de rede, ligue-se a `nova-`, abra `http://192.168.4.1` e depois **Definições** > **Rede** |
| O carregador não está na sua rede e a `nova-` não aparece | O carregador está noutra rede, ou não é encontrado | Ligue o Wi-Fi próprio com [o botão da placa Wi-Fi](#ligar-o-wi-fi-próprio-do-carregador) |
| Apenas um erro com `origin_rejected` | Usa um nome que o Nova não conhece | Abra o Nova pelo seu endereço IP, depois acrescente o nome em **Definições** > **Rede** > **Nomes de anfitrião extra** e reinicie |
| **Definições do instalador ilegíveis** | As definições guardadas estão danificadas | Defina outra vez a corrente máxima do circuito |

Para os problemas do dia a dia, veja o [guia de resolução de problemas](troubleshooting.md).

## Definições

![O ecrã Definições](../images/en/settings.png)

| No ecrã Definições | O que encontra lá | Pede a palavra-passe |
|---|---|---|
| **Estado do carregador** | energia total, temperatura, [estado de saúde do carregador](troubleshooting.md#o-estado-de-saúde-do-carregador), rede, versões, avisos | não |
| **Preferências** (no próprio ecrã) | **Idioma** ([acrescentar ou remover um](user-guide.md#escolher-o-idioma)) e **Tema**: **Automático**, **Claro** ou **Escuro** | não |
| **Carga** > **Programação** | [carregar às horas que escolher](scheduled-charging.md) | não, no início |
| **Carga** > **Solar** | [carregar com o excedente solar](solar-charging.md) | sim, no início |
| **Carga** > **Limitação de consumo** | [proteger o disjuntor geral](load-shedding.md) | sim, no início |
| **Carga** > **Veículo** | [a bateria e a autonomia do seu carro](vehicle.md) | sim, no início |
| **Ligações** > **Rede** | Wi-Fi de casa, palavra-passe do ponto de acesso, nome do carregador (**Nome de anfitrião**), **Servidor de hora**; **Nomes de anfitrião extra** | sim, no início; sempre para os nomes extra |
| **Ligações** > **MQTT** e **Medições** | [o contador da sua casa](home-meter.md) | sim, no início |
| **Carregador** > **Instalação elétrica** | [as três correntes máximas, nível de tensão, deteção do cabo](charger-settings.md), **Número de fases**, **Tensão por fase** (230 V na Europa, 240 V nos EUA) | sempre |
| **Carregador** > **Segurança** | [as verificações de segurança do carregador e os contadores de falhas](charger-settings.md#segurança) | sempre |
| **Carregador** > **Contador de energia** | energia total; **Importar o total do controlador** assume o que o carregador tinha contado antes; **Repor o contador a zero** põe-no a zero, de forma definitiva; [calibração da corrente](charger-settings.md#calibração-da-corrente) | sim, no início |
| **Carregador** > **Luz e ecrã** | [brilho da luz do carregador](user-guide.md#a-luz-do-carregador) e o seu repouso, [texto do ecrã](user-guide.md#o-ecrã-do-carregador) e [o seu tipo](charger-settings.md#tipo-de-ecrã) | sim, no início |
| **Carregador** > **Firmware** | versões, [atualização](#atualizar-o-firmware), [reiniciar o controlador](charger-settings.md#reiniciar-o-controlador), **Reiniciar o Nova**, **Repor de fábrica**, [ficheiro das definições](#guardar-e-restaurar-as-definições) (pede sempre a palavra-passe) | sim, no início |
| **Carregador** > **Acesso** | palavra-passe do instalador, [que páginas a pedem](#escolher-as-páginas-que-pedem-a-palavra-passe) | sempre |

A tensão, os nomes e o servidor de hora só se aplicam depois de um reinício: o **Reiniciar o Nova** está na mesma página.

O **Programador** não é necessário para usar o carregador. A palavra-passe é a [palavra-passe do instalador](#a-palavra-passe-do-instalador).
