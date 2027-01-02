[English](../en/switch-to-nova.md) · [Todas las guías](README.md)

# Cambiar a Nova

¿Tu cargador OpenEVSE ya tiene una página web? Puedes instalar Nova en él desde tu navegador. No hay nada que abrir ni desmontar, y puedes [volver atrás](#volver-al-firmware-original).

**Tus ajustes actuales no se conservan.** Anótalos antes de empezar.

[¿Funcionará con mi cargador?](#funcionará-con-mi-cargador) · [Qué cambia](#qué-cambia) · [Instalar Nova](#instalar-nova) · [Volver atrás](#volver-al-firmware-original) · [Por USB](#instalar-nova-por-usb)

## ¿Funcionará con mi cargador?

Abre la página actual del cargador y luego **Settings** (Ajustes) > **Firmware**. Mira dos líneas:

| Línea | Necesitas |
|---|---|
| **Device Build Environment** | `openevse_wifi_v1` o `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 o posterior** |

Los nombres pueden variar un poco de una versión a otra.

- **¿Otro nombre en la primera línea?** Nova no es compatible. Es el caso de los cargadores con una gran pantalla táctil de color o con una toma de red (Ethernet).
- **¿Un número menor en la segunda?** Primero hay que actualizar el controlador del cargador. [Te explicamos por qué](installation.md#antes-de-instalar-nova).

## Qué cambia

Encontrarás las cosas principales, a veces con otro nombre:

| Antes | En Nova |
|---|---|
| Eco mode (modo Eco), Solar Divert (desvío solar) | [Modo **Solar**](solar-charging.md) |
| Current Shaper (limitador de corriente) | [**Límite de la casa**](load-shedding.md) |
| Charge Manager (gestor de carga), timer rules (reglas horarias) | [Modo **Programado**](scheduled-charging.md) |
| Session limit (límite de sesión) | [Límite en tiempo, energía, batería o autonomía](user-guide.md#parar-esta-carga-tras-un-tiempo-o-una-energía) |
| RFID badges (tarjetas RFID) | [Tarjetas](badges.md), que hay que añadir de nuevo |
| OpenEVSE integration of Home Assistant (integración OpenEVSE de Home Assistant) | [Descubrimiento por MQTT](home-assistant.md), con su propia tarjeta para el panel |

**Nova no ofrece** OCPP, Emoncms, la conexión directa con una cuenta de Tesla, el reparto de corriente entre varios cargadores, ni HTTPS integrado. Si no puedes prescindir de alguno de ellos, conserva el firmware original.

**Tendrás que volver a crear tus automatizaciones.** La integración de Home Assistant, los topics MQTT y la API anteriores no funcionan con Nova.

## Instalar Nova

### 1. Anota tus ajustes

Las capturas de pantalla bastan:

- la intensidad máxima, y si el cargador es monofásico o trifásico;
- el nombre y la contraseña de tu Wi-Fi;
- la dirección y el nombre de usuario de tu broker MQTT, y los topics del contador;
- tus horas de carga.

El historial de tus cargas no se conserva. Descárgalo primero si quieres guardarlo.

### 2. Descarga Nova

En la [página de versiones de Nova](https://github.com/KipK/openevse-nova/releases), toma el archivo `.bin` **sin** `usb` en su nombre. El mismo sirve para todos los cargadores compatibles.

### 3. Instálalo

1. **Desenchufa el coche.**
2. En la página actual del cargador, abre **Settings** (Ajustes) > **Firmware**.
3. En **Firmware update** (actualización del firmware), elige el archivo y pulsa **Install firmware** (Instalar firmware).
4. Espera dos minutos **sin cortar la corriente**. La página antigua deja de responder: es normal.

### 4. Configura el cargador

Aparece una red Wi-Fi nueva, `nova-` seguido de seis caracteres. Su contraseña es `openevse`. Únete a ella y sigue la [primera configuración](installation.md#primera-configuración).

> **Fija la intensidad máxima correcta del circuito**, la que anotaste. Pregunta a tu electricista si no estás seguro.

Luego vuelve a poner lo que usabas: [contador](home-meter.md), [límite de la casa](load-shedding.md#configuración-rápida), [solar](solar-charging.md#configuración-rápida), [programación](scheduled-charging.md), [tarjetas](badges.md#añadir-una-tarjeta).

Para conservar tu total de energía, abre **Ajustes** > **Contador de energía** y pulsa **Importar el total del controlador**.

### 5. Pruébalo

Enchufa el coche e inicia una carga. En la pantalla **Carga**, comprueba que el **Máximo permitido** es el que esperas.

### ¿No aparece la red `nova-`?

| Lo que ves | Qué ha pasado | Qué hacer |
|---|---|---|
| La página antigua sigue respondiendo | El archivo no se instaló | Comprueba el archivo y vuelve a intentarlo |
| Vuelve una red `OpenEVSE_` | Nova no arrancó, y el cargador restauró el firmware antiguo | Únete a esa red, con la contraseña `openevse`, e introduce de nuevo tus ajustes. Después puedes volver a intentarlo |
| Nada en absoluto tras 5 minutos | Quizá el cargador no se haya reiniciado | Apaga su interruptor automático un minuto y vuelve a encenderlo. Si no vuelve nada, aún queda la [instalación por USB](#instalar-nova-por-usb) |

## Volver al firmware original

Los ajustes de Nova se pierden: [guárdalos en un archivo](installation.md#guardar-y-restaurar-los-ajustes) si piensas volver a Nova más adelante.

1. Descarga el firmware original desde [su página de versiones](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Toma el que tenías: `openevse_wifi_v1.bin`, o `openevse_wifi_v1_16mb.bin`.
2. **Desenchufa el coche.** Nova rechaza la instalación mientras está enchufado.
3. En Nova, abre **Ajustes** > **Firmware** y elige este archivo.
4. Pulsa **Revisar la instalación**. Nova te avisa de que este firmware viene de otro proyecto: confirma.
5. Espera a la red `OpenEVSE_`, con la contraseña `openevse`, y configura el cargador de nuevo.

El firmware original tiene sus propias protecciones y límites: comprueba la intensidad máxima antes de cargar.

## Instalar Nova por USB

Solo es útil para una placa nueva, o si el cargador ya no responde.

> **Peligro: tensión de red.** La placa Wi-Fi está dentro del cargador. Un electricista cualificado debe apagar primero el interruptor automático y después sacar la placa, **antes** de que se conecte a un ordenador.

Necesitas un adaptador USB a serie de **3,3 V** y el programa [esptool](https://github.com/espressif/esptool).

**1. Averigua qué placa tienes.** Tiene 4 MB o 16 MB de memoria:

```bash
esptool flash_id
```

Mira la línea **Detected flash size**.

**2. Toma el archivo correspondiente** en la [página de versiones de Nova](https://github.com/KipK/openevse-nova/releases):

| Detected flash size (memoria detectada) | Archivo cuyo nombre termina en |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Instálalo.** Sustituye el nombre del archivo por el tuyo:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**Se borra todo lo que hay en la placa**, incluidos los ajustes. Vuelve a colocar la placa, enciende la corriente y haz la [primera configuración](installation.md#primera-configuración).

**¿Pusiste el archivo de 4 MB en una placa de 16 MB?** Nova funciona, pero conserva tres idiomas añadidos en lugar de todos. Solo una instalación nueva por USB cambia eso: una actualización desde la página nunca cambia cómo se reparte la memoria. El archivo de 16 MB no cabe en una placa de 4 MB: esptool lo rechaza.
