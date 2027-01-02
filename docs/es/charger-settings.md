[English](../en/charger-settings.md) · [Todas las guías](README.md)

# Los ajustes del controlador

El **controlador** es la parte del cargador que ejecuta la carga y las comprobaciones de seguridad; Nova lo dirige. Esta guía explica sus ajustes. Va dirigida al instalador, o a quien conozca la contraseña de instalador.

[Intensidades máximas](#las-tres-intensidades-máximas) · [Nivel de tensión](#nivel-de-tensión) · [Cable](#detección-del-cable) · [Seguridad](#seguridad) · [Calibrado](#calibrado-de-la-intensidad) · [Reinicio](#reiniciar-el-controlador)

Cada ajuste se guarda por separado, y la página muestra entonces el valor leído de vuelta del cargador. Desenchufa el coche antes de cambiar un ajuste del controlador: mientras está enchufado, los ajustes aparecen en gris. **No disponible en este cargador** o **Este cargador no permite cambiar este ajuste.**: tu cargador no lo ofrece.

## Las tres intensidades máximas

Están en **Ajustes** > **Instalación eléctrica**: la primera en **Ajustes de Nova**, las otras dos en **Ajustes del controlador (módulo EVSE)**. Ejemplo: un circuito de 20 A y un cargador de 32 A.

| Ajuste | Qué protege | En el ejemplo |
|---|---|---|
| **Intensidad máxima del circuito** | el cableado y el interruptor del circuito: Nova nunca pide más. Es el que hay que cambiar si cambia el circuito | 20 |
| **Máximo del controlador** | el circuito en todo momento, también mientras Nova no dirige el cargador, por ejemplo justo tras un reinicio | 20 o menos |
| **Máximo del hardware** | el propio cargador | 32 |

- El control deslizante del circuito se detiene en el máximo del hardware: el cargador no puede dar más. El del controlador se detiene en el menor de los dos. Para subirlo, sube antes el del circuito, si el cableado y el interruptor del circuito lo permiten.
- No pongas el máximo del controlador por encima del del circuito. Si es más bajo, también limita la carga. Si es más alto, la página te avisa.
- El máximo del hardware es la capacidad indicada en la placa del cargador, **no la del circuito**. Solo puede fijarse **una vez**, y solo si nunca se ha fijado antes: si no, la página lo muestra sin dejarte cambiarlo. **Guardar** funciona solo cuando has movido el control deslizante, aunque sea de vuelta al mismo valor. Un valor demasiado bajo no se puede corregir nunca.

## Nivel de tensión

**120 V** o **208–240 V** (el caso de Europa). Para cambiarlo, elige antes el modo **Apagado** en la pantalla **Carga**. Luego revisa el máximo del controlador antes de salir de **Apagado**.

## Detección del cable

El cargador lee entonces cuánta intensidad puede soportar el cable de carga.

- **Actívala** para una toma que admite un cable desmontable.
- **Déjala desactivada** si el cable está unido al cargador: puede negarse a cargar, con el fallo **No se ha detectado la capacidad del cable**. Entonces desenchufa el coche y desactívala.

Cuando el cable admite menos que los demás límites, la pantalla Carga muestra **El cable limita la carga a …**. Siempre gana el límite más bajo ([los mensajes](troubleshooting.md#por-qué-está-limitada-o-pausada-la-carga)).

## Seguridad

**Ajustes** > **Seguridad** pide siempre la contraseña. Deja activada cada comprobación. **Una comprobación que falla una y otra vez es motivo para llamar a un electricista, no para desactivarla.**

| Comprobación | Qué hace | Sin ella |
|---|---|---|
| **Autotest GFCI** | comprueba que la protección del cargador contra fugas de corriente funciona | esa protección ya no se comprueba |
| **Comprobación del diodo** | asegura que hay un vehículo real al otro extremo del cable | el cargador ya no lo hace |
| **Comprobación de ventilación** | se niega a cargar un vehículo que pide un local ventilado | lo carga igualmente |
| **Comprobación de tierra** | comprueba la conexión a tierra | el cargador puede cargar sin toma de tierra |
| **Comprobación del relé pegado** | comprueba que el interruptor interno del cargador se abre | el conector puede seguir con tensión sin vehículo, y nada te avisa |
| **Comprobación de temperatura** | reduce o para la carga cuando el cargador está demasiado caliente | ya no lo hace |
| **Comprobación de sobreintensidad** | para un vehículo que consume más de lo permitido | ya no lo para |
| **Bloqueo al arrancar** | tras un reinicio, el cargador espera a Nova antes de cargar | el cargador puede iniciar una carga por sí solo, incluso en **Apagado** o en pausa, a su máximo propio, hasta que Nova tome el control |

Para desactivar una comprobación, lee la frase que aparece y luego pulsa **Desactivar**. El cargador muestra entonces el aviso **Una protección está desactivada**, salvo en el autotest GFCI. Para desactivar el **Bloqueo al arrancar**, la página puede pedirte que elijas antes el modo **Apagado**.

- **Autotest GFCI**: desactívalo solo si el circuito tiene su propio GFCI. Después [reinicia el controlador](#reiniciar-el-controlador) antes de la próxima carga.
- **Relé pegado**: si el relé está pegado, el conector puede tener tensión ahora mismo. Corta el circuito en su interruptor automático y haz revisar el relé.
- **Temperatura y sobreintensidad**: en algunos controladores, estas dos comprobaciones son un único ajuste. Desactivar o activar una hace lo mismo con la otra, y la página muestra ambas. Si la comprobación de sobreintensidad no vuelve a activarse, activa primero la de temperatura.
- Si el cargador sigue señalando un fallo tras desactivar una comprobación, la página te pide reiniciar el controlador.

**Contadores de fallos**: un número que sube indica un problema: llama a un electricista ([qué cuentan](troubleshooting.md#la-salud-del-cargador)). **Poner a cero** borra también el total de energía del controlador; el de Nova se conserva.

## Calibrado de la intensidad

En **Ajustes** > **Contador de energía**. La energía contada, el límite de la casa y la comprobación de sobreintensidad dependen de esta medida: cámbiala solo si una pinza amperimétrica muestra una diferencia.

- **Factor de escala**: cuanto más alto, mayor la intensidad medida.
- **Desplazamiento (mA)**: una corrección fija en miliamperios, que se resta de la intensidad medida. La mayoría de las veces, deja el valor que se muestra.

Una pinza amperimétrica mide un solo cable, en un cuadro o una caja: déjaselo a un electricista.

1. **Anota los dos valores que se muestran**, por ejemplo 220 y 0.
2. Inicia una carga. Compara la **Intensidad medida** (pantalla Carga, **Detalles**) con la pinza: por ejemplo Nova 15 A, pinza 16 A.
3. Desenchufa el coche. Aquí Nova lee demasiado bajo: sube un poco el factor, por ejemplo a 230. Si Nova leía demasiado alto, bájalo. Pulsa **Guardar**.
4. Vuelve a enchufar, compara de nuevo y ajusta hasta que los dos valores estén cerca.

**Para volver atrás**, escribe los valores que anotaste y guarda. Algunos controladores antiguos guardan mal un desplazamiento negativo: el valor que se muestra tras guardar no es entonces el que escribiste. Escribe 0 como desplazamiento y guarda.

## Tipo de pantalla

En **Ajustes** > **Luz y pantalla**, **Tipo de pantalla**: elige **Color** o **Monocromo**, según la pantalla de tu cargador.

## Reiniciar el controlador

En **Ajustes** > **Firmware**, pulsa **Reiniciar el controlador**, y luego **Confirmar reinicio**. Espera hasta 25 segundos.

Sirve tras un autotest GFCI fallido, o tras desactivar una comprobación. No reinicia Nova, no cambia ningún ajuste y no repara nada: si la causa sigue ahí, el fallo vuelve. Una carga que estaba en pausa sigue en pausa.

| Mensaje | Qué hacer |
|---|---|
| **Pausa primero la carga.** | Pulsa **Pausar** en la pantalla Carga |
| **Desenchufa primero el coche.** | Desenchúfalo. Con un fallo de relé pegado, corta el circuito en su interruptor automático antes de tocar el conector |
| **Espera un minuto y vuelve a intentarlo.** | Espera |
| **Corta el circuito en su interruptor automático y haz revisar el relé.** | Hazlo, sin volver a intentarlo |
| **Apaga y enciende el cargador en su interruptor automático.** | Hazlo. Esto cancela una pausa |
| **Se ha perdido la respuesta.** | El reinicio puede haberse producido. Mira la pantalla Carga antes de volver a intentarlo |
| **Señala un fallo: …** | El controlador se ha reiniciado, pero queda un fallo: consulta [solución de problemas](troubleshooting.md#si-algo-va-mal) |
