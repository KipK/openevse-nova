# Spanning

Optioneel. Zonder meting gebruikt Nova de spanning die onder **Elektrische installatie** is ingesteld.

Stuur de **spanning per fase bij de laadpaal**, via een MQTT-topic zoals nova/meter/grid_voltage, of via HTTP. Bij een laadpaal van 230 V vermijd je de meting van 400 V tussen de fasen. Bij een laadpaal van 240 V vermijd je een meting van een stopcontact van 120 V.

Een te lage meting kan ertoe leiden dat de belastingbeperking meer vermogen toestaat dan de limiet van je aansluiting.

[Volledige handleiding](../../nl/home-meter.md#spanning)
