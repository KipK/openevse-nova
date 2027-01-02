# Kapott teljesítménykorlát

Nem kötelező. A csúcsidőszakban az okosotthon-rendszer W-ban vagy VA-ben küldi a korlátot, hogy csökkentse az elérhető teljesítményt.

Nova a két korlát közül az alacsonyabbat alkalmazza. **A 0 érték szünetelteti a töltést.**

- **MQTT**: küldje **retain: true** beállítással.
- **HTTP**: változásonként egyszer küldje.

Amíg nem érkezik érték – újraindítás után, illetve az MQTT vagy a Mérések mentése után is –, a **Terheléskorlátozás** teljesítménykorlátja érvényes.

[Teljes útmutató](../../hu/home-meter.md#kapott-teljesítménykorlát)
