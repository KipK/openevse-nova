# Controller too old

The **controller** is the board of the charger that handles the electrical safety. Nova needs its **version 8.2.3 or later**. With an older one:

- **Charging can stay blocked** (usually up to 8.2.0). This controller cannot watch its link with Nova. To stay safe, Nova does not start the charge.
- **Charging can start too early** (up to 8.2.1). After a power cut, a car that is plugged in can charge without waiting for Nova: without a badge, outside the schedule, or at the controller's own maximum current.
- **Other functions may not work well**: Nova is not tested with these versions.

Have the controller updated. Nova cannot do it.

[Full guide](../../en/installation.md#before-you-install-nova)
