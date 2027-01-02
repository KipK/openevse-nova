[English](../en/install-usb.md) · [Todas las guías](README.md)

# Instalar Nova por USB

Para una placa nueva, o para un cargador que ya no responde. Si tu cargador muestra su página web, no necesitas USB: [actualízalo desde la página](user-guide.md#actualizar-nova), o [cambia desde el firmware original](switch-to-nova.md#instalar-nova).

> **Peligro: tensión de red.** La placa Wi-Fi está dentro del cargador. Un electricista cualificado debe apagar el interruptor automático y después sacar la placa, **antes** de conectarla a un ordenador.

Esta página es para la placa **OpenEVSE WiFi V1**: sin pantalla en color y sin toma de red. Nova no funciona en las demás.

## Dos formas de instalar

| | Instalación nueva | Actualización |
|---|---|---|
| Para | Una placa nueva, otro firmware, una placa que no arranca | Una placa que ya tiene Nova |
| Tus ajustes | **Todos borrados**, incluido el Wi-Fi | Se conservan |
| Archivo que tomar | Termina en `usb-4mb.bin` o `usb-16mb.bin` | El que no tiene `usb` en su nombre |

Si no estás seguro, prueba primero la actualización: no borra ningún ajuste. Si Nova sigue sin arrancar, haz una instalación nueva.

## Conectar la placa

Necesitas un ordenador y un adaptador USB a serie. **Pon el adaptador a 3,3 V.** El pin de alimentación de la placa también acepta 5 V, si tu adaptador solo da esa tensión.

1. Conecta el adaptador a la placa: TX con RX, RX con TX, masa (GND) con masa, y la alimentación.
2. Pon la placa en modo de instalación: **mantén pulsado el botón `GPIO0`**, pulsa y suelta `RESET`, y después suelta `GPIO0`.

Si el ordenador no recibe respuesta, repite el paso 2. Puede que haga falta antes de cada comando.

## Con el navegador

La forma más fácil, sin instalar nada: abre la **[página de instalación de Nova](https://kipk.github.io/openevse-nova/install/)** en Chrome, Edge u Opera, en un ordenador. Reconoce la memoria de la placa, elige los archivos correctos y te ofrece las dos formas.

1. Marca la casilla de seguridad, pulsa **Elige el puerto y conecta** y elige el puerto de tu adaptador.
2. Elige **Actualizar, conservar mis ajustes** o **Instalación nueva**.
3. Espera a **Hecho** sin desconectar nada: unos cuatro minutos como máximo.

Para conectarte de nuevo, pon antes la placa otra vez en modo de instalación.

## Con comandos

### 1. Instala esptool

[esptool](https://github.com/espressif/esptool) es la herramienta del fabricante del chip. Usa la versión 5 o posterior:

- **Windows, Mac, Linux**: descárgala desde la [página de versiones de esptool](https://github.com/espressif/esptool/releases), descomprímela y abre una terminal en su carpeta;
- **o con Python**: `pip install esptool`.

Si la descargaste, escribe `.\esptool` en lugar de `esptool` en Windows, y `./esptool` en Mac y Linux.

### 2. Mira la placa

```bash
esptool flash-id
```

Lee la línea **Detected flash size**: `4MB` o `16MB`. Si esptool elige un puerto equivocado, añade el tuyo: `esptool --port COM5 flash-id` en Windows, `esptool --port /dev/ttyUSB0 flash-id` en Linux.

### 3. Instala

Descarga el archivo de la [página de versiones de Nova](https://github.com/KipK/openevse-nova/releases) y, en los comandos de abajo, sustituye el nombre del archivo por el del tuyo.

**Instalación nueva: se borra todo lo que hay en la placa.**

Para una placa de 4 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

Para una placa de 16 MB:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Actualización: tus ajustes se conservan.** Los mismos dos comandos para ambas placas, en este orden:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

El primero escribe Nova. El segundo indica a la placa que arranque esta versión, y no la que tenía antes.

Comprueba las direcciones antes de pulsar Intro: un archivo en el lugar equivocado impide que la placa arranque. En ese caso, siempre puedes hacer una instalación nueva.

## Volver a colocar la placa

1. Desenchufa el adaptador.
2. Con el interruptor automático todavía apagado, el electricista vuelve a colocar la placa, cierra el cargador y después conecta la corriente.
3. Tras una instalación nueva, haz la [primera configuración](installation.md#primera-configuración). Tras una actualización, abre Nova como de costumbre.

## Si algo sale mal

| Lo que ves | Qué hacer |
|---|---|
| `Failed to connect`, o ninguna respuesta | Vuelve a poner la placa en modo de instalación. Comprueba que TX y RX estén cruzados |
| El puerto está ocupado o no se encuentra | Cierra los otros programas que lo usan. Prueba otro cable USB: algunos solo transportan corriente |
| El cable se desconectó durante la escritura | Empieza de nuevo la misma instalación. Nada queda estropeado para siempre |
| El archivo de 16 MB es rechazado | La placa tiene 4 MB: toma el archivo `usb-4mb.bin` |
| Una placa de 16 MB conserva solo tres idiomas añadidos | Tiene el archivo de 4 MB. Solo una instalación nueva con el archivo `usb-16mb.bin` lo cambia |
