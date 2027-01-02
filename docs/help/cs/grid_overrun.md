# Signál překročení limitu

Volitelné. Elektroměr nebo domácí automatizace hlásí **ON**, když je překročen sjednaný výkon, jinak **OFF**. Může jen snížit proud.

Pokud během prodlevy nepřijde žádná hodnota elektroměru nad limitem, nabíjení klesne na 6 A. Auto s výkonem 7,4 kW se na 6 A dostane nejpozději za 23 sekund, s opožděnou hodnotou za 38 sekund. Nechte 15 sekund. Hodnota 10 dává na 6 kVA větší rezervu (18 a 28 sekund).

Na 6 A signál pozastaví nabíjení jen tehdy, když nejsou žádné čerstvé hodnoty elektroměru, a pak až do vypnutí signálu, i kdyby se elektroměr hned vrátil.

Použijte stejný limit pro signál i v Nově.

Signál posílejte s každou zprávou elektroměru, ať je ON, nebo OFF, nikdy časovačem, který opakuje poslední stav. Signál ON, který se znovu neodešle, vydrží nejvýše 15 minut.

[Celý návod](../../cs/load-shedding.md#signál-překročení-limitu)
