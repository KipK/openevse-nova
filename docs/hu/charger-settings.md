[English](../en/charger-settings.md) · [Minden útmutató](README.md)

# A vezérlő beállításai

A **vezérlő** a töltő azon része, amely a töltést és a biztonsági ellenőrzéseket futtatja; Nova vezérli. Ez az útmutató a beállításait ismerteti. Telepítőnek vagy annak szól, aki ismeri a telepítői jelszót.

[Maximális áramok](#a-három-maximális-áram) · [Feszültség](#feszültségszint) · [Kábel](#kábelérzékelés) · [Biztonság](#biztonság) · [Kalibrálás](#árammérés-kalibrálása) · [Újraindítás](#a-vezérlő-újraindítása)

Minden beállítás magától mentődik, majd az oldal a töltőtől visszaolvasott értéket mutatja. Mielőtt módosítja a vezérlő valamelyik beállítását, húzza ki az autót: csatlakoztatott autónál ezek szürkén jelennek meg. **Ezen a töltőn nem elérhető** vagy **Ezen a töltőn ez a beállítás nem módosítható.**: a töltője nem kínálja.

## A három maximális áram

Ezek a **Beállítások** > **Elektromos bekötés** alatt vannak: az első a **Nova beállításai** alatt, a másik kettő a **Vezérlő beállításai (EVSE-modul)** alatt. Példa: 20 A-es áramkör és 32 A-es töltő.

| Beállítás | Mit véd | A példában |
|---|---|---|
| **Az áramkör maximális árama** | a vezetékeket és a kismegszakítót: Nova soha nem kér többet. Ezt kell módosítani, ha megváltozik az áramkör | 20 |
| **Vezérlő maximuma** | az áramkört folyamatosan, akkor is, ha Nova nem vezérli a töltőt, például közvetlenül újraindítás után | 20 vagy kevesebb |
| **Hardveres maximum** | magát a töltőt | 32 |

- Az áramkör csúszkája a hardveres maximumnál áll meg: a töltő nem tud többet adni. A vezérlő csúszkája a kettő közül az alacsonyabbnál áll meg. Emeléséhez előbb az áramkör értékét emelje, ha a vezetékek és a kismegszakító ezt engedik.
- A vezérlő maximuma ne legyen magasabb, mint az áramköré. Ha alacsonyabb, a töltést is korlátozza. Ha magasabb, az oldal figyelmeztet.
- A hardveres maximum a töltőn feltüntetett névleges érték, **nem az áramkörét**. **Csak egyszer** állítható be, és csak ha még soha nem volt beállítva: különben az oldal megmutatja, de nem engedi módosítani. A **Mentés** csak akkor működik, ha mozgatta a csúszkát, akár ugyanarra az értékre is. Egy túl alacsony értéket soha nem lehet javítani.

## Feszültségszint

**120 V** vagy **208–240 V** (Európában ez a jellemző). A módosításhoz előbb válassza a **Ki** módot a **Töltés** képernyőn. Mielőtt kilép a **Ki** módból, ellenőrizze a vezérlő maximumát.

## Kábelérzékelés

Ekkor a töltő beolvassa, mekkora áramot bír el a töltőkábel.

- **Kapcsolja be** levehető kábeles aljzathoz.
- **Hagyja kikapcsolva**, ha a kábel a töltőhöz van rögzítve: különben a töltő megtagadhatja a töltést, ezzel a hibával: **A kábel terhelhetősége nem ismerhető fel**. Ilyenkor húzza ki az autót, és kapcsolja ki.

Ha a kábel kevesebbet bír el, mint a többi korlát, a Töltés képernyőn ez látszik: **A kábel erre korlátozza a töltést: …**. A legalacsonyabb korlát mindig érvényesül ([az üzenetek](troubleshooting.md#miért-korlátozott-vagy-szünetel-a-töltés)).

## Biztonság

A **Beállítások** > **Biztonság** mindig jelszót kér. Hagyja bekapcsolva az összes ellenőrzést. **Ha egy ellenőrzés újra és újra hibát jelez, akkor villanyszerelőt kell hívni, és nem szabad kikapcsolni.**

| Ellenőrzés | Mit csinál | Nélküle |
|---|---|---|
| **ÁVK-önteszt** | ellenőrzi, hogy a töltő áramszivárgás elleni védelme működik-e | azt a védelmet már nem ellenőrzik |
| **Diódaellenőrzés** | megbizonyosodik arról, hogy a kábel végén valódi jármű van | a töltő ezt már nem teszi meg |
| **Szellőzés ellenőrzése** | nem tölti azt a járművet, amely szellőztetett helyiséget igényel | azt is tölti |
| **Földelés ellenőrzése** | ellenőrzi a földelést | a töltő földelés nélkül is tölthet |
| **Beragadt relé ellenőrzése** | ellenőrzi, hogy a töltő belső kapcsolója nyit-e | a csatlakozó jármű nélkül is feszültség alatt maradhat, és semmi nem jelzi |
| **Hőmérséklet-ellenőrzés** | csökkenti vagy leállítja a töltést, ha a töltő túl forró | ezt már nem teszi |
| **Túláram-ellenőrzés** | leállítja a megengedettnél többet felvevő járművet | azt már nem állítja le |
| **Indítási zár** | újraindítás után a töltő megvárja Novát, mielőtt tölt | a töltő magától is indíthat töltést, akár a **Ki** módban vagy szünetben is, a saját maximumán, amíg Nova át nem veszi |

Egy ellenőrzés kikapcsolásához olvassa el a megjelenő mondatot, majd nyomja meg a **Kikapcsolás** gombot. A töltő ezután a figyelmeztetést mutatja: **Egy biztonsági ellenőrzés ki van kapcsolva**, kivéve az ÁVK-önteszt esetén. Az **Indítási zár** kikapcsolásához az oldal kérheti, hogy előbb a **Ki** módot válassza.

- **ÁVK-önteszt**: csak akkor kapcsolja ki, ha az áramkörnek saját áramvédő kapcsolója van. Ezután a következő töltés előtt [indítsa újra a vezérlőt](#a-vezérlő-újraindítása).
- **Beragadt relé**: ha a relé beragadt, a csatlakozó most is feszültség alatt lehet. Kapcsolja le az áramkört a kismegszakítóval, és ellenőriztesse a relét.
- **Hőmérséklet és túláram**: egyes vezérlőkön ez a két ellenőrzés egyetlen beállítás. Ha az egyiket kikapcsolja vagy bekapcsolja, a másik is ugyanígy változik, és az oldal mindkettőt mutatja. Ha a túláram-ellenőrzés nem kapcsol vissza, előbb kapcsolja be a hőmérséklet-ellenőrzést.
- Ha a töltő egy ellenőrzés kikapcsolása után is hibát jelez, az oldal kéri a vezérlő újraindítását.

**Hibaszámlálók**: ha egy szám nő, az hibát jelez, hívjon villanyszerelőt ([mit számolnak](troubleshooting.md#töltődiagnosztika)). A **Nullázás** a vezérlő saját energiaösszegét is törli; Nova összege megmarad.

## Árammérés kalibrálása

A **Beállítások** > **Energiaszámláló** oldalon. A számolt energia, a terheléskorlátozás és a túláram-ellenőrzés erre a mérésre támaszkodik: csak akkor módosítsa, ha egy lakatfogó eltérést mutat.

- **Szorzótényező**: minél nagyobb, annál nagyobb a mért áram.
- **Eltolás (mA)**: fix korrekció milliamperben, amelyet a mért áramból kivonnak. A legtöbbször hagyja a megjelenő értéken.

A lakatfogó egyetlen vezetéket mér, egy elosztóban vagy burkolatban: ezt hagyja villanyszerelőre.

1. **Írja fel a megjelenő két értéket**, például 220-at és 0-t.
2. Indítson töltést. Hasonlítsa össze a **Mért áram** értéket (Töltés képernyő, **Részletek**) a lakatfogóval: például Nova 15 A, a lakatfogó 16 A.
3. Húzza ki az autót. Itt Nova túl alacsonyat mér: emelje a szorzótényezőt kicsit, például 230-ra. Ha Nova túl magasat mért, csökkentse. Nyomja meg a **Mentés** gombot.
4. Csatlakoztassa újra, hasonlítsa össze újra, és állítsa úgy, hogy a két érték közel legyen.

**Visszaállításhoz** írja be a felírt értékeket, és mentsen. Egyes régebbi vezérlők rosszul tárolják a negatív eltolást: ilyenkor a mentés után megjelenő érték nem az, amelyet beírt. Az eltolásnak írjon be 0-t, és mentsen.

## Kijelző típusa

A **Beállítások** > **Fény és kijelző** oldalon, a **Kijelző típusa** mezőben válassza a **Színes** vagy az **Egyszínű** lehetőséget, a töltő kijelzőjének megfelelően.

## A vezérlő újraindítása

A **Beállítások** > **Firmware** oldalon nyomja meg a **Vezérlő újraindítása** gombot, majd az **Újraindítás megerősítése** gombot. Legfeljebb 25 másodpercet várjon.

Hasznos lehet sikertelen ÁVK-önteszt után, vagy egy ellenőrzés kikapcsolása után. Nem indítja újra Novát, nem változtat beállítást, és nem javít semmit: ha az ok még fennáll, a hiba visszatér. A szüneteltetett töltés szünetelve marad.

| Üzenet | Mit tegyen |
|---|---|
| **Előbb szüneteltesse a töltést.** | A **Töltés** képernyőn nyomja meg a **Szünet** gombot |
| **Előbb húzza ki az autót.** | Húzza ki. Beragadt relé hibánál kapcsolja le az áramkört a kismegszakítóval, mielőtt a csatlakozóhoz nyúl |
| **Várjon egy percet, majd próbálja újra.** | Várjon |
| **Kapcsolja le az áramkört a kismegszakítóval, és ellenőriztesse a relét.** | Tegye ezt, és ne próbálja újra |
| **Kapcsolja le és vissza a töltőt a kismegszakítóval.** | Tegye ezt. Ez törli a szünetet |
| **A válasz elveszett.** | Lehet, hogy az újraindítás megtörtént. Próba előtt nézze meg a Töltés képernyőt |
| **Hibát jelez: …** | A vezérlő újraindult, de hiba maradt: lásd a [hibaelhárítást](troubleshooting.md#ha-valami-nem-stimmel) |
