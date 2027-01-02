# HTTP token

Titok, amely csak arra jogosít, hogy egy mérő vagy egy okosotthon-rendszer **értékeket küldjön** a töltőnek, mást nem.

- Minden küldő ugyanazt a tokent használja. Nem jár le.
- Csak egyszer látható: azonnal másolja ki.
- Ha lecseréli vagy visszavonja, a régi token azonnal érvényét veszti.

A HTTP nincs titkosítva: aki a helyi hálózatán van, elolvashatja a tokent, vagy hamis értékeket küldhet. Csak megbízható hálózaton használja.

[Teljes útmutató](../../hu/home-meter.md#a-token)
