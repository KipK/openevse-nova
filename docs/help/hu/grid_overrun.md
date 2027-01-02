# Korláttúllépés jelzése

Nem kötelező. A mérője vagy az okosotthon-rendszere **ON** értéket küld, ha a szerződött teljesítményt túllépik, egyébként **OFF**-ot. Csak csökkenteni tudja az áramot.

Ha a késleltetés alatt nem érkezik a korlát fölötti mérőérték, a töltés 6 A-re csökken. Egy 7,4 kW-os autó legfeljebb 23 másodperc múlva áll 6 A-re, késve érkező értéknél 38 másodperc múlva. Hagyja 15 másodpercen. 6 kVA-nál a 10 nagyobb tartalékot ad (18, illetve 28 másodperc).

6 A-en a jelzés csak akkor szünetelteti a töltést, ha nincsenek friss mérőértékek. Utána addig marad a szünet, amíg a jelzés ki nem kapcsol, akkor is, ha a mérő azonnal újra jelentkezik.

A jelzésnél és Novában ugyanazt a korlátot használja.

Minden mérőüzenettel küldje el a jelzést, az ON-t és az OFF-ot egyaránt, és soha ne időzítő ismételje az utolsó állapotot. Az ismét el nem küldött ON legfeljebb 15 percig marad érvényben.

[Teljes útmutató](../../hu/load-shedding.md#a-korláttúllépés-jelzése)
