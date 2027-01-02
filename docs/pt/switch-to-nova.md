[English](../en/switch-to-nova.md) · [Todos os guias](README.md)

# Passar para o Nova

O seu carregador OpenEVSE já tem uma página web? Pode instalar o Nova nele a partir do navegador. Não é preciso abrir nem desmontar nada, e pode [voltar atrás](#voltar-ao-firmware-original).

**As suas definições atuais não são transferidas.** Anote-as antes de começar.

[Vai funcionar no meu carregador?](#vai-funcionar-no-meu-carregador) · [O que muda](#o-que-muda) · [Instalar o Nova](#instalar-o-nova) · [Voltar atrás](#voltar-ao-firmware-original) · [Por USB](#instalar-o-nova-por-usb)

## Vai funcionar no meu carregador?

Abra a página atual do carregador e depois **Settings** (Definições) > **Firmware**. Veja duas linhas:

| Linha | É preciso |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` ou `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 ou mais recente** |

Os nomes podem diferir um pouco de uma versão para outra.

- **Outro nome na primeira linha?** O Nova não é compatível. É o caso dos carregadores com um grande ecrã tátil a cores ou uma tomada de rede (Ethernet).
- **Um número mais baixo na segunda?** Mande primeiro atualizar o controlador do carregador. [Veja porquê](installation.md#antes-de-instalar-o-nova).

## O que muda

Encontra de novo as principais funções, por vezes com outro nome:

| Antes | No Nova |
|---|---|
| Eco mode, Solar Divert | [Modo **Solar**](solar-charging.md) |
| Current Shaper | [**Limitação de consumo**](load-shedding.md) |
| Charge Manager, timer rules | [Modo **Programado**](scheduled-charging.md) |
| Session limit | [Limite em tempo, energia, bateria ou autonomia](user-guide.md#parar-esta-carga-após-um-tempo-ou-uma-energia) |
| RFID badges | [Cartões](badges.md), a adicionar outra vez |
| OpenEVSE integration of Home Assistant | [Descoberta por MQTT](home-assistant.md), com um cartão próprio para o painel |

**O Nova não oferece** OCPP, Emoncms, a ligação direta a uma conta Tesla, a partilha de corrente entre vários carregadores, nem HTTPS integrado. Se não puder prescindir de alguma delas, mantenha o firmware original.

**As suas automações têm de ser feitas de novo.** A antiga integração do Home Assistant, os tópicos MQTT e a API não funcionam com o Nova.

## Instalar o Nova

### 1. Anote as suas definições

Bastam capturas de ecrã:

- a corrente máxima, e se o carregador é monofásico ou trifásico;
- o nome e a palavra-passe da sua Wi-Fi;
- o endereço e o nome de utilizador do seu broker MQTT, e os tópicos do contador;
- as suas horas de carga.

O histórico das suas cargas não é transferido. Transfira-o primeiro se quiser guardá-lo.

### 2. Transfira o Nova

Na [página de Releases do Nova](https://github.com/KipK/openevse-nova/releases), escolha o ficheiro `.bin` **sem** `usb` no nome. O mesmo serve para todos os carregadores suportados.

### 3. Instale-o

1. **Desconecte o carro.**
2. Na página atual do carregador, abra **Settings** (Definições) > **Firmware**.
3. Em **Firmware update** (atualização do firmware), escolha o ficheiro e depois toque em **Instalar firmware**.
4. Espere dois minutos **sem cortar a alimentação**. A página antiga deixa de responder: é normal.

### 4. Configure o carregador

Aparece uma nova rede Wi-Fi, `nova-` seguido de seis caracteres. A palavra-passe é `openevse`. Ligue-se a ela e siga a [primeira configuração](installation.md#primeira-configuração).

> **Defina a corrente máxima do circuito correta**, a que anotou. Pergunte ao eletricista se tiver dúvidas.

Depois, volte a configurar o que usava: [contador](home-meter.md), [limitação de consumo](load-shedding.md#configuração-rápida), [solar](solar-charging.md#configuração-rápida), [programação](scheduled-charging.md), [cartões](badges.md#adicionar-um-cartão).

Para manter o seu total de energia, abra **Definições** > **Contador de energia** e toque em **Importar o total do controlador**.

### 5. Experimente

Conecte o carro e inicie uma carga. Verifique no ecrã **Carga** se o **Máximo permitido** é o que espera.

### Nenhuma rede `nova-`?

| O que vê | O que aconteceu | O que fazer |
|---|---|---|
| A página antiga continua a responder | O ficheiro não foi instalado | Verifique o ficheiro e tente outra vez |
| Volta uma rede `OpenEVSE_` | O Nova não arrancou, e o carregador repôs o firmware antigo | Ligue-se a essa rede, com a palavra-passe `openevse`, e introduza outra vez as suas definições. Pode depois tentar de novo |
| Nada ao fim de 5 minutos | O carregador pode não ter reiniciado | Desligue o disjuntor do carregador durante um minuto e volte a ligá-lo. Se nada voltar, ainda resta o [USB](#instalar-o-nova-por-usb) |

## Voltar ao firmware original

As definições do Nova perdem-se: [guarde-as num ficheiro](installation.md#guardar-e-restaurar-as-definições) se pensa que poderá voltar ao Nova.

1. Transfira o firmware original na [página de Releases do projeto original](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Escolha o que tinha: `openevse_wifi_v1.bin`, ou `openevse_wifi_v1_16mb.bin`.
2. **Desconecte o carro.** O Nova recusa a instalação enquanto estiver conectado.
3. No Nova, abra **Definições** > **Firmware** e escolha este ficheiro.
4. Toque em **Rever a instalação**. O Nova avisa que este firmware vem de outro projeto: confirme.
5. Espere pela rede `OpenEVSE_`, com a palavra-passe `openevse`, e configure o carregador outra vez.

O firmware original tem proteções e limites próprios: verifique a corrente máxima antes de carregar.

## Instalar o Nova por USB

Só é útil para uma placa nova, ou se o carregador deixar de responder.

> **Perigo: tensão da rede.** A placa Wi-Fi está dentro do carregador. Um eletricista qualificado tem de desligar o disjuntor e depois retirar a placa, **antes** de esta ser ligada a um computador.

Precisa de um adaptador USB para série de **3,3 V** e do programa [esptool](https://github.com/espressif/esptool).

**1. Descubra que placa tem.** Tem 4 MB ou 16 MB de memória:

```bash
esptool flash_id
```

Procure a linha **Detected flash size** (tamanho da memória detetado).

**2. Escolha o ficheiro certo** na [página de Releases do Nova](https://github.com/KipK/openevse-nova/releases):

| Detected flash size | Ficheiro cujo nome termina em |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Instale-o.** Substitua o nome do ficheiro pelo seu:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Tudo na placa é apagado**, incluindo as definições. Volte a colocar a placa, ligue a alimentação e depois faça a [primeira configuração](installation.md#primeira-configuração).

**Colocou o ficheiro de 4 MB numa placa de 16 MB?** O Nova funciona, mas guarda três idiomas acrescentados em vez de todos. Só uma nova instalação por USB muda isso: uma atualização a partir da página nunca altera a divisão da memória. O ficheiro de 16 MB não cabe numa placa de 4 MB: o esptool recusa-o.
