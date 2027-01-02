[English](../en/https-access.md) · [Todos os guias](README.md)

# Adicionar o Nova ao telemóvel

Para um acesso rápido, [abra o Nova](user-guide.md#encontrar-o-carregador-outra-vez) e guarde a página nos marcadores.

Para instalar a aplicação com o seu próprio ícone, precisa de um endereço **https://**. Se o seu endereço começar por **http://**, continue a usar o marcador, ou peça a quem gere a sua rede para [configurar o HTTPS](#o-que-precisa).

## Instalar o Nova no telemóvel

Abra primeiro o seu endereço `https://`.

**Android, com Chrome** (não num separador de navegação anónima):

1. Abra **Definições** no Nova.
2. Toque em **Instalar no telemóvel** e confirme.

Sem botão? Abra o menu do Chrome e escolha **Adicionar ao ecrã principal**, depois **Instalar**. O botão também não aparece quando o Nova já está instalado. Para criar a aplicação, o Chrome envia o endereço da página para a Google.

**iPhone ou iPad, com Safari**

1. Toque no botão **Partilhar**.
2. Toque em **Adicionar ao ecrã principal**.

Se tiver adicionado o Nova ao ecrã principal antes, por `http://`, remova esse ícone e instale-o de novo.

---

## Configurar o HTTPS na sua rede

O Nova usa HTTP. Para ter um endereço HTTPS, execute um **proxy inverso** num servidor ou router que reenvie os pedidos para o Nova. Nos exemplos, substitua `nova.example.org` pelo seu próprio nome de domínio.

### O que precisa

- Um certificado válido para o nome: o navegador não pode mostrar nenhum aviso.
- Um nome usado só para o Nova: `https://nova.example.org/` funciona, `https://example.org/nova/` não.

**Pense antes de o abrir à Internet.** Quem chegar ao Nova pode iniciar e parar uma carga, e usar todas as páginas que [não pedem a palavra-passe](installation.md#escolher-as-páginas-que-pedem-a-palavra-passe): com a **Firmware** aberta, pode tomar o controlo do carregador. Um proxy aberto à Internet tem de pedir o seu próprio início de sessão.

### Configurar o Nova

Faça isto a partir do endereço `http://` habitual do seu carregador.

1. Abra **Definições** > **Rede** e desbloqueie com a palavra-passe do instalador.
2. Em **Nomes de anfitrião extra**, escreva apenas o nome, por exemplo `nova.example.org`.
3. Toque em **Guardar** e depois em **Reiniciar o Nova**.

Acrescente apenas nomes que controla.

### Configurar o proxy

Para quem gere o proxy. Tem de:

- manter os cabeçalhos `Host` e `Origin` tal como o navegador os enviou: o Nova usa-os para recusar outros sites;
- não acrescentar cabeçalhos CORS (`Access-Control-…`) nem responder ele próprio aos pedidos `OPTIONS`: encaminhe-os para o Nova. Caso contrário, outro site poderia alterar uma página aberta no seu navegador;
- deixar passar as ligações WebSocket, para os valores em direto;
- aceitar pedidos de pelo menos 2 MB, para as atualizações do firmware;
- se pedir um início de sessão, usar uma **página de início de sessão**, e não a janela de palavra-passe do navegador (HTTP Basic);
- não enviar cookies para o Nova, que tem muito pouco espaço para eles;
- pedir um início de sessão se puder ser acedido a partir da Internet.

Um exemplo nginx para adaptar: o nome, os ficheiros do certificado e o endereço do seu carregador. Não tem **início de sessão**: acrescente o seu antes de o abrir à Internet.

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name nova.example.org;

    ssl_certificate     /etc/nginx/certs/nova.example.org.pem;
    ssl_certificate_key /etc/nginx/certs/nova.example.org.key;

    # Firmware updates are larger than the 1 MB that nginx allows by default.
    client_max_body_size 2m;

    location / {
        proxy_pass http://192.168.1.50;    # the address of your charger
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Cookie "";
    }
}
```

#### Quando algo parece errado

| O que vê | Porquê | O que fazer |
|---|---|---|
| Apenas um erro com `origin_rejected` | O Nova não conhece o nome, ou o proxy altera `Host` | Acrescente o nome em **Nomes de anfitrião extra** e reinicie. Verifique se o proxy mantém `Host` |
| **Sem ligação ao carregador**, **O carregador recusou a ligação em direto** ou **Resultado desconhecido**, com **Recarregar a página** | O início de sessão no proxy pode ter expirado, ou o carregador está desligado | Toque em **Recarregar a página** e inicie sessão. Uma página de erro significa que o proxy não consegue chegar ao carregador |
| A página abre, mas nunca mostra valores em direto | O proxy não deixa passar o WebSocket | Verifique as linhas `Upgrade` e `Connection` |
| Uma atualização do firmware fica em 100 % durante até um minuto | O proxy recebe primeiro o ficheiro inteiro | Espere |
| Uma atualização do firmware falha com `Connection reset or unexpected reply` | O proxy recusa pedidos grandes | Permita pelo menos 2 MB, ou atualize a partir do endereço `http://` |
| Algumas gravações falham, ou a página mostra `Unexpected EOF while reading request` | O cookie de início de sessão chega ao Nova | Remova os cookies no proxy (`proxy_set_header Cookie "";`) |
| O navegador pede a palavra-passe repetidamente | O proxy usa a janela de palavra-passe do navegador | Use uma página de início de sessão |
