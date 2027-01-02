# Controller zu alt

Der **Controller** ist die Platine der Wallbox, die die elektrische Sicherheit übernimmt. Nova braucht seine **Version 8.2.3 oder neuer**. Bei einer älteren Version gilt:

- **Das Laden kann blockiert bleiben** (meist bei Versionen bis einschließlich 8.2.0). Dieser Controller kann seine Verbindung zu Nova nicht überwachen. Aus Sicherheitsgründen startet Nova dann das Laden nicht.
- **Das Laden kann zu früh beginnen** (bei Versionen bis einschließlich 8.2.1). Nach einem Stromausfall kann ein eingestecktes Auto laden, ohne auf Nova zu warten: ohne Badge, außerhalb des Zeitplans oder mit dem eigenen Maximalstrom des Controllers.
- **Andere Funktionen arbeiten vielleicht nicht gut**: Nova ist mit diesen Versionen nicht getestet.

Lassen Sie den Controller aktualisieren. Nova kann das nicht.

[Vollständige Anleitung](../../de/installation.md#vor-der-installation-von-nova)
