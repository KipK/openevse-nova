[English](../en/scheduled-charging.md) · [Minden útmutató](README.md)

# Töltés az olcsó órákban

Állítson be legfeljebb hat idősávot jelszó nélkül.

## Olcsó éjszakai órák

1. Nyissa meg a **Beállítások** > **Ütemterv** oldalt, és jelölje be az **Ütemezett töltés** opciót.
2. Jelölje ki azokat a napokat, amelyeken a töltésnek el kell indulnia. Péntek estétől szombat reggelig: válassza a pénteket, állítsa a **Kezdet** értéket 22:00-ra, a **Vége** értéket pedig 06:00-ra.
3. Ellenőrizze az **Időzóna** beállítást, koppintson a **Mentés** gombra, és nézze meg a töltő kijelzett idejét.
4. A **Töltés** képernyőn válassza az **Ütemezett** lehetőséget.

![Az Ütemterv oldal: minden este 22:00-tól 06:00-ig, véletlen kezdéssel és 20 kWh-s céllal](../images/en/schedule.png)

Csatlakoztassa az autót, amikor csak szeretné. A képernyő a következő kezdési időpontot mutatja. A töltés a megjelenített időponttól számított egy percen belül indul, és az idősáv végén áll le. Ha a vége megegyezik a kezdéssel, vagy korábbi annál, az idősáv másnap ér véget.

## Ne mindenki ugyanabban a percben

A **Véletlen késleltetés (perc)** minden idősáv kezdetét néhány, véletlenszerűen választott perccel késlelteti, hogy a töltők ne induljanak egyszerre, amikor az olcsó díjszabás kezdődik. Adja meg a legnagyobb késleltetést, legfeljebb 60-at, majd nyomja meg a **Mentés** gombot. A 0 kikapcsolja.

Példa: 30-as értéknél, 22:00-s kezdésű idősávval a töltés az egyik éjszaka 22:17-kor, a másikon 22:04-kor indulhat. A **Töltés** képernyő a valós időt mutatja. A **Boost** továbbra is azonnal indul.

Az idősáv ettől még ugyanakkor ér véget. Így rövid idősávnál kevesebb idő marad, és előfordulhat, hogy a cél nem érhető el.

## Nappal a nap, éjjel a kiegészítés

Ha a [napelemes töltés](solar-charging.md) be van kapcsolva, jelölje be a **Napelemes töltés az idősávokon kívül** opciót. A **Töltés** képernyőn maradjon kiválasztva az **Ütemezett** mód.

## Fontos fogalmak

A **Leállás a célnál** az ütemezett idősávok alatt leadott energiát korlátozza. 20 kWh-s cél esetén, ha az autó a csatlakoztatás óta már 8 kWh-t kapott, az ütemezett töltés további 12 kWh-t adhat hozzá.

A cél a következő töltésekre is érvényben marad. A napelemes töltés és a Boost beleszámít az összegbe. A cél elérése után a napelemes töltés, a **Normál** mód és a **Boost** tovább mehet.

Csak erre a töltésre korlátozáshoz használja az [**Ez a töltés**](user-guide.md#az-adott-töltés-leállítása-idő-vagy-energia-után) lehetőséget.

## Most kell az autó

A **Napelem** vagy **Ütemezett** módban koppintson a **Boost** gombra, válasszon időtartamot (alapértelmezés szerint 2 óra), vagy a **Kihúzásig** lehetőséget, majd koppintson az **Indítás** gombra.

A Boost tiszteletben tartja az áramkorlátot és a terheléskorlátozást. Feloldhat egy szünetet, és törli az már elért töltési korlátot. A **Boost leállítása** az előző módba viszi vissza, de a szünetet nem állítja vissza. Áramkimaradás megszakítja a Boostot.

## Idő és időzóna

Áramkimaradás után az ütemezett töltés addig vár, amíg az óra szinkronizálódik az internetről vagy a **Hálózat** oldalon beállított helyi időszerverről. A napelemes töltés és a Boost továbbra is működik. Ha a kijelzett idő téves, javítsa az időzónát, és mentsen.

[Áramkimaradás után](troubleshooting.md#ütemezés-áramszünet-után)
