# Feszültség

Nem kötelező. Mérési érték nélkül Nova az **Elektromos bekötés** alatt beállított feszültséget használja.

Küldje a **fázisonkénti feszültséget a töltőnél**, MQTT-topicon keresztül, például nova/meter/grid_voltage, vagy HTTP-n. 230 V-os töltőnél kerülje a fázisok közötti 400 V-os értéket. 240 V-os töltőnél kerülje a 120 V-os konnektor értékét.

Túl alacsony érték esetén előfordulhat, hogy a terheléskorlátozás a szerződött korlátnál több teljesítményt enged.

[Teljes útmutató](../../hu/home-meter.md#feszültség)
