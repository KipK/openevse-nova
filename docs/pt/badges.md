[English](../en/badges.md) · [Todos os guias](README.md)

# Carregar com um cartão

Se o seu carregador tiver um leitor de cartões, pode reservar a carga às pessoas que têm um cartão. No início, o acesso está livre: ninguém precisa de cartão.

O cartão basta para iniciar, parar e retomar a carga, mesmo sem Wi-Fi.

## Todos os dias

| Quero… | O que fazer |
|---|---|
| Carregar | Aproxime o cartão e conecte o carro no espaço de um minuto. Ou conecte primeiro e depois aproxime o cartão |
| Parar | Aproxime o mesmo cartão |
| Retomar | Aproxime-o outra vez |

Mantenha o cartão junto do leitor durante cerca de um segundo. Entre duas aproximações, afaste-o pelo menos três segundos. Um cartão deixado no leitor conta apenas uma vez.

Exemplo: à noite, Anna conecta o seu carro no modo **Programado** e aproxima o seu cartão. A carga começa sozinha às 22:00. Se mudar de ideias às 21:00, aproxima o cartão outra vez e nada arranca.

- O modo escolhido é respeitado: em **Solar** ou **Programado**, o carro espera pelo sol ou pela hora planeada. Em **Desligado**, um cartão não inicia nada.
- Depois de uma paragem, o carregador espera 30 segundos antes de voltar a arrancar. Não é preciso aproximar o cartão outra vez.
- Se a casa consumir demasiada potência, a [limitação de consumo](load-shedding.md) faz o carro esperar. Depois, arranca sozinho.
- Enquanto o carro de Anna carrega, o cartão de Marc não faz nada.
- Se um [limite desta carga](user-guide.md#parar-esta-carga-após-um-tempo-ou-uma-energia) tiver parado o carro, aproximar o cartão remove o limite e volta a carregar.

**Tem de aproximar o cartão outra vez** depois de o carro ser desconectado e depois de uma falha de energia, de uma atualização ou de um reinício do carregador. Assim, depois de uma falha de energia à noite, o carro espera pelo seu cartão. O [**Iniciar**](user-guide.md#iniciar-cada-carga-por-si) de uma carga é diferente: não volta a ser pedido depois de uma falha de energia.

## Adicionar um cartão

1. Abra **Definições** > **Acesso** e introduza a [palavra-passe do instalador](installation.md#a-palavra-passe-do-instalador).
2. Em **Cartões RFID**, introduza um nome, por exemplo “Anna”, e toque em **Adicionar cartão**.
3. O ecrã do carregador mostra `Novo cartao`. Aproxime o cartão do leitor no espaço de um minuto: aparece ali `Cartao guardado`, e **Cartão adicionado.** na página.
4. Marque **Exigir cartão para carregar**.

Pode guardar até 16 cartões. Para apagar um, toque em **Eliminar**. Se este cartão tiver iniciado a carga atual, a carga para. Enquanto for exigido um cartão, tem de ficar pelo menos um.

**Ao marcar a caixa, a carga atual para.** Depois, aproxime um cartão para a retomar.

Um telemóvel normalmente não serve de cartão: dá um número diferente de cada vez.

## Iniciar sem cartão

Esqueceu o cartão? Com **Permitir arranque sem cartão pela página Web ou por MQTT**, o ecrã **Carga** oferece **Iniciar sem cartão** quando um carro está conectado. No início, a opção está desligada.

**Qualquer pessoa na sua rede pode então iniciar a carga**, também a partir do Wi-Fi do próprio carregador. O Home Assistant também pode, se tiver marcado [**Aceitar comandos**](home-assistant.md#aceitar-comandos): o [cartão](home-assistant.md#o-cartão-para-o-seu-painel) mostra então o mesmo botão.

Esta autorização vale para o carro conectado. A carga seguinte exige um cartão, ou outro **Iniciar sem cartão**. Qualquer cartão guardado pode parar esta carga.

Sem esta opção, qualquer pessoa pode, ainda assim, pôr a carga em pausa a partir da página e retomar uma carga que um cartão já tinha autorizado.

## O que diz o carregador

| Ecrã Carga | Ecrã do carregador | O que fazer |
|---|---|---|
| **Aproxime o cartão para carregar.** | `Aproxime cartao` | Aproxime o seu cartão |
| **Cartão desconhecido.** | `Cartao desconh` | Este cartão não está guardado: adicione-o |
| **O leitor de cartões não responde.** | `Erro RFID` | Ver abaixo |

Enquanto adiciona um cartão, o ecrã do carregador pode também mostrar `Cartao ja existe` (este cartão já está na lista) ou `Nao adicionado` (adicione-o outra vez).

O ecrã do carregador só mostra estes textos se o [Nova escrever nele](user-guide.md#o-ecrã-do-carregador).

## Se o leitor deixar de responder

A carga atual continua. Não pode começar nenhuma carga nova, nem mesmo com **Iniciar sem cartão**.

Até ser reparado, desmarque **Exigir cartão para carregar** em **Definições** > **Acesso**. Os cartões continuam guardados.

Se a página indicar que as definições dos cartões estão danificadas, toque em **Desligar a proteção** e depois adicione os cartões outra vez.

## Convém saber

- **Um cartão pode ser copiado.** Impede que um transeunte use o seu carregador, mas não é uma fechadura de alta segurança.
- O Nova nunca mostra nem envia o número de um cartão. Os nomes só aparecem na página **Acesso**.
