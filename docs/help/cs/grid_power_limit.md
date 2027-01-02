# Přijatý limit výkonu

Volitelné. Aby se ve špičce snížil dostupný výkon, domácí automatizace posílá limit ve W nebo VA.

Nova použije nižší ze dvou limitů. **0 pozastaví nabíjení.**

- **MQTT**: pošlete s **retain: true**.
- **HTTP**: pošlete jednou při každé změně.

Dokud nepřijde hodnota, také po restartu nebo uložení MQTT či Měření, platí výkonový limit **Omezení odběru**.

[Celý návod](../../cs/home-meter.md#přijatý-limit-výkonu)
