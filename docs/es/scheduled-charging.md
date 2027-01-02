[English](../en/scheduled-charging.md) · [Todas las guías](README.md)

# Cargar en horas valle

Programa hasta seis franjas horarias, sin contraseña.

## Horas nocturnas baratas

1. Abre **Ajustes** > **Programación** y marca **Programar la carga**.
2. Selecciona los días en que la carga debe empezar. Para la noche del viernes al sábado, elige el viernes, pon **Inicio** a las 22:00 y **Fin** a las 06:00.
3. Comprueba la **Zona horaria**, pulsa **Guardar** y revisa la hora del cargador que aparece.
4. En la pantalla **Carga**, elige **Programado**.

![La página Programación: cada noche de 22:00 a 06:00, con inicio aleatorio y un objetivo de 20 kWh](../images/en/schedule.png)

Enchufa cuando quieras. La pantalla muestra la próxima hora de inicio. La carga empieza dentro del minuto de la hora indicada y se para al final de la franja. Una hora de fin igual o anterior a la de inicio significa que la franja termina al día siguiente.

## No todos a la misma hora

**Inicio aleatorio (min)** retrasa el inicio de cada franja unos minutos, elegidos al azar, para que no todos los cargadores empiecen a la vez cuando empiece la tarifa valle. Escribe el retraso máximo, hasta 60, y luego pulsa **Guardar**; 0 lo desactiva.

Ejemplo: con 30 y una franja desde las 22:00, la carga puede empezar a las 22:17 una noche y a las 22:04 la siguiente. La pantalla **Carga** muestra la hora real. **Boost** sigue empezando de inmediato.

La franja sigue terminando a la misma hora. Una franja corta deja entonces menos tiempo, y puede que no se llegue al objetivo.

## Sol de día, completar de noche

Con la [carga solar](solar-charging.md) activada, marca **Cargar con sol fuera de las franjas**. Deja **Programado** seleccionado en la pantalla **Carga**.

## Palabras que conviene conocer

**Parar al llegar a un objetivo** limita la energía entregada durante las franjas programadas. Con un objetivo de 20 kWh, si el coche ya ha recibido 8 kWh desde que se enchufó, la carga programada puede añadir otros 12 kWh.

El objetivo queda fijado para las cargas futuras. Solar y Boost suman al total. La carga solar puede seguir por encima del objetivo, igual que **Normal** y **Boost**.

Para limitar solo esta carga, usa [**Esta carga**](user-guide.md#parar-esta-carga-tras-un-tiempo-o-una-energía).

## Necesito el coche ya

En modo **Solar** o **Programado**, pulsa **Boost**, elige una duración (2 horas por defecto) o **Hasta desenchufar**, y luego pulsa **Iniciar**.

Boost respeta el límite de intensidad y el límite de la casa. Puede quitar una pausa y borra un límite de esta carga que ya se haya alcanzado. **Parar Boost** vuelve al modo anterior sin restablecer la pausa. Un corte de corriente cancela Boost.

## Hora y zona horaria

Tras un corte de corriente, la carga programada espera a que el reloj se sincronice por internet o con el servidor de hora local configurado en la página **Red**. La carga solar y Boost siguen funcionando. Si la hora mostrada es incorrecta, corrige la zona horaria y guarda.

[Tras un corte de corriente](troubleshooting.md#programación-tras-un-corte-de-luz)
