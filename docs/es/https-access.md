[English](../en/https-access.md) · [Todas las guías](README.md)

# Añadir Nova a tu teléfono

Para acceder rápido, [abre Nova](user-guide.md#volver-a-encontrar-tu-cargador) y guarda la página en favoritos.

Para instalar la app con su propio icono, necesitas una dirección **https://**. Si tu dirección empieza por **http://**, sigue usando tu favorito, o pide a quien gestione tu red que [configure HTTPS](#lo-que-necesitas).

## Instalar Nova en tu teléfono

Abre primero tu dirección `https://`.

**Android, con Chrome** (no en una pestaña de incógnito):

1. Abre **Ajustes** en Nova.
2. Pulsa **Instalar en mi teléfono** y confirma.

¿No aparece el botón? Abre el menú de Chrome, elige **Añadir a la pantalla de inicio** y luego **Instalar**. El botón tampoco aparece si Nova ya está instalado. Para crear la app, Chrome envía la dirección de la página a Google.

**iPhone o iPad, con Safari**

1. Toca el botón **Compartir**.
2. Toca **Añadir a la pantalla de inicio**.

Si antes habías añadido Nova a tu pantalla de inicio por `http://`, quita ese icono y vuelve a instalarlo.

---

## Configurar HTTPS en tu red

Nova usa HTTP. Para tener una dirección HTTPS, pon en marcha un **proxy inverso** en un servidor o en el router, que reenvíe las peticiones a Nova. Sustituye `nova.example.org` por tu propio nombre de dominio en los ejemplos.

### Lo que necesitas

- Un certificado válido para el nombre: el navegador no debe mostrar ningún aviso.
- Un nombre usado solo para Nova: `https://nova.example.org/` sirve, `https://example.org/nova/` no.

**Piénsalo bien antes de abrirlo a internet.** Cualquiera que llegue a Nova puede iniciar y parar una carga, y usar todas las páginas que [no piden la contraseña](installation.md#elegir-qué-páginas-piden-la-contraseña): si **Firmware** no pide contraseña, puede tomar el control del cargador. Un proxy abierto a internet debe pedir su propio inicio de sesión.

### Configurar Nova

Hazlo desde la dirección habitual `http://` de tu cargador.

1. Abre **Ajustes** > **Red** y desbloquea con la contraseña de instalador.
2. En **Nombres de host adicionales**, escribe solo el nombre, por ejemplo `nova.example.org`.
3. Pulsa **Guardar** y luego **Reiniciar Nova**.

Añade solo nombres que controles.

### Configurar el proxy

Para quien gestione el proxy. Debe:

- mantener las cabeceras `Host` y `Origin` tal como las envió el navegador: Nova las usa para rechazar otros sitios web;
- no añadir cabeceras CORS (`Access-Control-…`) ni responder él mismo a las peticiones `OPTIONS`: reenvíaselas a Nova. Si no, otro sitio web podría cambiar, desde tu navegador, los ajustes de una página sin contraseña;
- reenviar las conexiones WebSocket, para los valores en directo;
- aceptar peticiones de al menos 2 MB, para las actualizaciones del firmware;
- si pide inicio de sesión, usar una **página de inicio de sesión**, no la ventana de contraseña del navegador (HTTP Basic);
- no reenviar cookies a Nova, que tiene muy poco espacio para ellas;
- pedir inicio de sesión si se puede llegar desde internet.

Un ejemplo de nginx para adaptar: nombre, archivos del certificado y dirección de tu cargador. **No tiene inicio de sesión**: añade el tuyo antes de abrirlo a internet.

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

#### Cuando algo no parece bien

| Lo que ves | Por qué | Qué hacer |
|---|---|---|
| Solo un error con `origin_rejected` | Nova no conoce el nombre, o el proxy cambia `Host` | Añade el nombre en **Nombres de host adicionales** y reinicia. Comprueba que el proxy conserva `Host` |
| **Conexión con el cargador perdida**, **El cargador ha rechazado la conexión en directo** o **Resultado desconocido**, con **Recargar la página** | Tu inicio de sesión en el proxy puede haber caducado, o el cargador está apagado | Pulsa **Recargar la página** e inicia sesión. Si aparece una página de error, el proxy no llega al cargador |
| La página se abre pero nunca muestra valores en directo | El proxy no reenvía WebSocket | Revisa las líneas `Upgrade` y `Connection` |
| Una actualización del firmware se queda en 100 % hasta un minuto | El proxy recibe primero el archivo completo | Espera |
| Una actualización del firmware falla con `Connection reset or unexpected reply` | El proxy rechaza las peticiones grandes | Permite al menos 2 MB, o actualiza desde la dirección `http://` |
| Algunos guardados fallan, o la página muestra `Unexpected EOF while reading request` | La cookie de inicio de sesión llega a Nova | Quita las cookies en el proxy (`proxy_set_header Cookie "";`) |
| El navegador pide la contraseña una y otra vez | El proxy usa la ventana de contraseña del navegador | Usa una página de inicio de sesión |
