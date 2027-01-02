[English](../en/badges.md) · [Todas las guías](README.md)

# Cargar con una tarjeta

Si tu cargador tiene lector de tarjetas, puedes seguir cargando para las personas que tengan una tarjeta. Al principio, nadie necesita una: el acceso es libre.

Basta con la tarjeta para iniciar, parar y reanudar la carga, incluso sin Wi-Fi.

## Cada día

| Quiero… | Qué hacer |
|---|---|
| Cargar | Acerca la tarjeta y enchufa el coche en menos de un minuto. O enchufa primero y luego acerca la tarjeta |
| Parar | Acerca la misma tarjeta |
| Reanudar | Acércala de nuevo |

Acerca la tarjeta al lector durante un segundo aproximadamente. Entre una vez y la siguiente, aléjala al menos tres segundos. Una tarjeta que se deja en el lector cuenta una sola vez.

Ejemplo: por la tarde, Anna enchufa su coche en modo **Programado** y acerca su tarjeta. La carga empieza sola a las 22:00. Si cambia de idea a las 21:00, vuelve a acercar su tarjeta y no empieza nada.

- Se respeta el modo elegido: en **Solar** o **Programado**, el coche espera al sol o a la hora programada. En **Apagado**, una tarjeta no inicia nada.
- Tras una parada, el cargador espera 30 segundos antes de volver a empezar. No necesitas acercar la tarjeta otra vez.
- Si la casa consume demasiada potencia, el [límite de la casa](load-shedding.md) hace esperar al coche. Luego vuelve a empezar solo.
- Mientras carga el coche de Anna, la tarjeta de Marc no hace nada.
- Si un [límite para esta carga](user-guide.md#parar-esta-carga-tras-un-tiempo-o-una-energía) ha parado el coche, acercar la tarjeta quita el límite y vuelve a cargar.

**Debes volver a acercar la tarjeta** una vez desenchufado el coche, y tras un corte de corriente, una actualización o un reinicio del cargador. Así, tras un corte de corriente por la noche, el coche espera tu tarjeta. Pulsar [**Iniciar**](user-guide.md#iniciar-cada-carga-tú-mismo) para empezar una carga es distinto: no se vuelve a pedir tras un corte de corriente.

## Añadir una tarjeta

1. Abre **Ajustes** > **Acceso** y escribe la [contraseña de instalador](installation.md#la-contraseña-de-instalador).
2. En **Tarjetas**, escribe un nombre, por ejemplo «Anna», y pulsa **Añadir tarjeta**.
3. La pantalla del cargador muestra `Nueva tarjeta`. Acerca la tarjeta al lector en menos de un minuto: allí aparece `Tarjeta guardada`, y **Tarjeta añadida.** en la página.
4. Marca **Exigir tarjeta para cargar**.

Puedes guardar hasta 16 tarjetas. Para borrar una, pulsa **Eliminar**. Si esta tarjeta inició la carga actual, la carga se para. Mientras se exija tarjeta, debe quedar al menos una.

**Marcar la casilla detiene la carga actual.** Después acerca una tarjeta para reanudarla.

Un teléfono normalmente no sirve como tarjeta: da un número distinto cada vez.

## Iniciar sin tarjeta

¿Olvidaste tu tarjeta? Con **Permitir iniciar sin tarjeta desde la página web o MQTT**, la pantalla **Carga** ofrece **Iniciar sin tarjeta** cuando hay un coche enchufado. Esta opción está desactivada al principio.

**Cualquiera de tu red puede entonces iniciar una carga**, también desde el Wi-Fi propio del cargador. Home Assistant también, si marcaste [**Aceptar comandos**](home-assistant.md#aceptar-comandos): [la tarjeta del panel](home-assistant.md#la-tarjeta-para-tu-panel) muestra entonces el mismo botón.

Este permiso vale para el coche enchufado. La siguiente carga necesita una tarjeta, u otro **Iniciar sin tarjeta**. Cualquier tarjeta guardada puede parar esta carga.

Sin esta opción, cualquiera puede seguir pausando desde la página, y reanudar una carga que ya autorizó una tarjeta.

## Lo que dice el cargador

| Pantalla Carga | Pantalla del cargador | Qué hacer |
|---|---|---|
| **Acerca tu tarjeta para cargar.** | `Acerca tarjeta` | Acerca tu tarjeta |
| **Tarjeta desconocida.** | `Tarj. desconoc.` | Esta tarjeta no está guardada: añádela |
| **El lector de tarjetas no responde.** | `Error RFID` | Consulta abajo |

Mientras añades una tarjeta, la pantalla del cargador puede mostrar también `Ya registrada` (esta tarjeta ya está en la lista) o `No guardada` (añádela de nuevo).

La pantalla del cargador muestra estos textos solo si [Nova escribe en ella](user-guide.md#la-pantalla-del-cargador).

## Si el lector deja de responder

La carga actual sigue. No puede empezar ninguna carga nueva, ni siquiera con **Iniciar sin tarjeta**.

Hasta que se repare, desmarca **Exigir tarjeta para cargar** en **Ajustes** > **Acceso**. Tus tarjetas siguen guardadas.

Si la página dice que los ajustes de las tarjetas están dañados, pulsa **Desactivar la protección** y luego añade tus tarjetas de nuevo.

## Conviene saber

- **Una tarjeta se puede copiar.** Evita que un transeúnte use tu cargador, pero no es una cerradura de alta seguridad.
- Nova nunca muestra ni envía el número de una tarjeta. Los nombres solo aparecen en la página **Acceso**.
