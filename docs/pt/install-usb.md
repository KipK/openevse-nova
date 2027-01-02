[English](../en/install-usb.md) · [Todos os guias](README.md)

# Instalar o Nova por USB

Para uma placa nova, ou para um carregador que deixou de responder. Se o seu carregador mostra a página web, não precisa de USB: [atualize-o a partir da página](user-guide.md#atualizar-o-nova), ou [passe para o Nova a partir do firmware original](switch-to-nova.md#instalar-o-nova).

> **Perigo: tensão da rede.** A placa Wi-Fi está dentro do carregador. Um eletricista qualificado tem de desligar o disjuntor e depois retirar a placa, **antes** de a ligar a um computador.

Esta página é para a placa **OpenEVSE WiFi V1**: sem ecrã a cores e sem tomada de rede. O Nova não funciona nas outras.

## Duas formas de instalar

| | Instalação nova | Atualização |
|---|---|---|
| Para | Uma placa nova, outro firmware, uma placa que não arranca | Uma placa que já tem o Nova |
| As suas definições | **Todas apagadas**, incluindo o Wi-Fi | Mantidas |
| Ficheiro a usar | Termina em `usb-4mb.bin` ou `usb-16mb.bin` | O que não tem `usb` no nome |

Na dúvida, experimente primeiro a atualização: não apaga nenhuma definição. Se o Nova continuar sem arrancar, faça uma instalação nova.

## Ligar a placa

Precisa de um computador e de um adaptador USB para série. **Coloque o adaptador em 3,3 V.** O pino de alimentação da placa também aceita 5 V, se o seu adaptador só der essa tensão.

1. Ligue o adaptador à placa: TX a RX, RX a TX, massa (GND) a massa, e a alimentação.
2. Coloque a placa em modo de instalação: **mantenha premido o botão `GPIO0`**, prima e solte `RESET`, e depois solte `GPIO0`.

Se o computador não obtiver resposta, repita o passo 2. Pode ser preciso antes de cada comando.

## Com o navegador

A forma mais simples, sem instalar nada: abra a **[página de instalação do Nova](https://kipk.github.io/openevse-nova/install/)** no Chrome, Edge ou Opera, num computador. Reconhece a memória da placa, escolhe os ficheiros certos e oferece as duas formas.

1. Assinale a caixa de segurança, depois prima **Escolha a porta e ligue** e escolha a porta do seu adaptador.
2. Escolha **Atualizar, manter as minhas definições** ou **Instalação nova**.
3. Espere por **Concluído** sem desligar nada: cerca de quatro minutos no máximo.

Para ligar de novo, ponha primeiro a placa outra vez em modo de instalação.

## Com comandos

### 1. Instalar o esptool

[esptool](https://github.com/espressif/esptool) é a ferramenta do fabricante do chip. Use a versão 5 ou posterior:

- **Windows, Mac, Linux**: descarregue-o da [página de versões do esptool](https://github.com/espressif/esptool/releases), descomprima-o e abra um terminal na sua pasta;
- **ou com Python**: `pip install esptool`.

Se o descarregou, escreva `.\esptool` em vez de `esptool` no Windows, e `./esptool` no Mac e no Linux.

### 2. Ver a placa

```bash
esptool flash-id
```

Leia a linha **Detected flash size**: `4MB` ou `16MB`. Se o esptool escolher a porta errada, acrescente a sua: `esptool --port COM5 flash-id` no Windows, `esptool --port /dev/ttyUSB0 flash-id` no Linux.

### 3. Instalar

Descarregue o ficheiro da [página de versões do Nova](https://github.com/KipK/openevse-nova/releases) e, nos comandos abaixo, substitua o nome do ficheiro pelo do seu.

**Instalação nova: tudo o que está na placa é apagado.**

Para uma placa de 4 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Para uma placa de 16 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Atualização: as suas definições são mantidas.** Os mesmos dois comandos para as duas placas, por esta ordem:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

O primeiro escreve o Nova. O segundo indica à placa para arrancar esta versão, e não a que tinha antes.

Verifique os endereços antes de premir Enter: um ficheiro no sítio errado impede a placa de arrancar. Nesse caso, pode sempre fazer uma instalação nova.

## Voltar a colocar a placa

1. Desligue o adaptador.
2. Com o disjuntor ainda desligado, o eletricista volta a colocar a placa, fecha o carregador e só depois liga a corrente.
3. Após uma instalação nova, faça a [primeira configuração](installation.md#primeira-configuração). Após uma atualização, abra o Nova como habitualmente.

## Se algo correr mal

| O que vê | O que fazer |
|---|---|
| `Failed to connect`, ou nenhuma resposta | Volte a colocar a placa em modo de instalação. Confirme que TX e RX estão cruzados |
| A porta está ocupada ou não é encontrada | Feche os outros programas que a usam. Experimente outro cabo USB: alguns só transportam corrente |
| O cabo saiu durante a escrita | Recomece a mesma instalação. Nada fica avariado para sempre |
| O ficheiro de 16 MB é recusado | A placa tem 4 MB: use o ficheiro `usb-4mb.bin` |
| Uma placa de 16 MB mantém só três idiomas acrescentados | Tem o ficheiro de 4 MB. Só uma instalação nova com o ficheiro `usb-16mb.bin` muda isso |
