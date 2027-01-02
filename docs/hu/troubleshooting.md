[English](../en/troubleshooting.md) · [Minden útmutató](README.md)

# Hibaelhárítás

A **Töltés** képernyőn koppintson egy figyelmeztetésre, vagy nyissa meg a **Részletek** pontot, és nézze meg, mi akadályozza a töltést.

- [Nem nyílik meg az oldal, vagy a töltő hibát mutat](#ha-valami-nem-stimmel)
- [A töltés lelassul vagy szünetel](#miért-korlátozott-vagy-szünetel-a-töltés)
- [A töltő forró](#a-töltő-forró), vagy [egy biztonsági ellenőrzés ki van kapcsolva](#töltődiagnosztika)
- [A HTTP-n küldött értékeket elutasítják, vagy hiányoznak](#http-n-küldött-értékek)
- [A frissítés nem működik](#a-frissítés-nem-működik)
- [Nem érkezik meg a nyelv](#nem-érkezik-meg-a-nyelv)
- [Az autó napsütésre vár](solar-charging.md#üzenetek-a-töltés-képernyőn), vagy [egy ütemezett idősávra](scheduled-charging.md#idő-és-időzóna)
- [A töltő mérőállásokra vár](load-shedding.md#ha-valami-nem-stimmel)
- [A következő autó nem tölt](#munkamenet-korlátok-és-áramszünetek)
- [Nincs meg az autóm akkumulátorának értéke, vagy a töltés nem áll le](vehicle.md#amikor-a-korlát-nem-állítja-le-a-töltést-vagy-későn)
- [Elfelejtettem a telepítői jelszót](installation.md#elveszett-telepítői-jelszó)

## Ha valami nem stimmel

| Amit lát | Valószínű ok | Mit tegyen |
|---|---|---|
| Nem nyílik meg az oldal | A telefon másik hálózaton van, vagy a töltő IP-címe megváltozott | Csatlakozzon az otthoni Wi-Fi-hez. Keresse meg a töltő IP-címét az útválasztó eszközlistájában. Ellenőrizze, hogy a töltő kap-e áramot |
| **Nincs kapcsolat a töltővel. Újracsatlakozás…** | A Wi-Fi gyenge, vagy a töltő ki van kapcsolva | Menjen közelebb az útválasztóhoz, és ellenőrizze az áramellátást |
| **A töltő elutasította az élő kapcsolatot.** | Túl sok oldal vagy eszköz van megnyitva | Zárjon be más oldalakat |
| **Töltés kikapcsolva** | A mód **Ki** | Nyomja meg a **Vissza: Normál mód** gombot |
| **Szünetel. A töltéshez nyomja meg a Folytatás gombot.** | Valaki szüneteltette a töltést, vagy a töltő már le volt állva, amikor a Nova újraindult | Nyomja meg a **Folytatás** gombot |
| **A töltéshez nyomja meg az Indítás gombot.** | Úgy döntött, hogy [minden töltést maga indít el](user-guide.md#minden-töltést-ön-indítson-el) | Nyomja meg az **Indítás** gombot. Nincs gomb? Ellenőrizze, hogy az autó be van-e dugva |
| Nem indul a töltés az ütemezés szerint | Az autó a várakozás alatt elaludhatott | Ellenőrizze a [töltő óráját és az ütemezett napokat](scheduled-charging.md). Ha mindkettő helyes, nézze meg, alszik-e az autó |
| **Előbb állítsa be a töltő óráját.** | A töltő nem tudja az időt | Ellenőrizze, hogy a Wi-Fi eléri-e az internetet |
| **A töltésvezérlő nem válaszol** | A töltő két része már nem kommunikál | Kapcsolja ki a töltő megszakítóját egy percre, majd be újra. Ez megszünteti a szünetet. Ha így marad, hívja a telepítőt |
| **Töltőhiba** | A töltő elektromos problémát észlelt | Lásd lent |

**Töltőhiba.** Nyissa meg a **Részletek** pontot, és jegyezze fel a hiba nevét és kódját. Kapcsolja ki a töltő megszakítóját, majd húzza ki az autót. Ne érintsen meg sérült kábelt. Ha semmi nem látszik égettnek, egyszer kapcsolja vissza. Ha a hiba visszatér, hagyja kikapcsolva, és hívjon villanyszerelőt.

Minden másért (másik Wi-Fi-hálózat, elveszett jelszó, frissítés) lásd a [beállítási útmutatót](installation.md).

## HTTP-n küldött értékek

A töltő minden üzenetre válaszol. A `{"accepted":true}` azt jelenti, hogy megkapta az értékeket. Egyébként:

| Válasz | Mit tegyen |
|---|---|
| `401` | A token hibás, le lett cserélve vagy visszavonták. Ellenőrizze a `Bearer` sort, vagy [hozzon létre új tokent](home-meter.md#a-token) |
| `403` | A küldő címében a töltő IP-címét adja meg |
| `409` `inputs_changed` | A beállításokat mentették, miközben az üzenet megérkezett. Küldje el újra friss értékkel |
| `400` | Az üzenet nem egyszerű mezők és számok listája: nincs benne mértékegység, nincs idézőjel a szám körül, nincs idő |
| `422` mezőnévvel | Az értéket nem **HTTP**-re állították az oldalon, kívül esik a tartományon (például mA A helyett), vagy a tartomány a másik mértékegységben van |
| `503` | A töltő elfoglalt, például visszaállítás alatt. A következő üzenet már jó lesz |

**A sorban ez áll: „A küldő nem adott meg értéket”:** a küldő `null`-t küldött. Nézze meg az érzékelőjét. **„Még nem érkezett semmi a küldőtől.”:** az utolsó indítás vagy mentés óta nem érkezett semmi. Teszteljen a [`curl` példával](home-meter.md#értékek-küldése-http-n).

## Miért korlátozott vagy szünetel a töltés?

Mindig a legalacsonyabb korlát érvényesül. A Töltés képernyőn megjelenő üzenet megnevezi.

| Üzenet | Jelentése |
|---|---|
| **Leállítva …, ahogy kérte.** | Elérte [az adott töltés korlátját](user-guide.md#az-adott-töltés-leállítása-idő-vagy-energia-után) |
| **Leállítva …-nál, ahogy kérte.** | Elérte [a kiválasztott akkumulátorszintet vagy hatótávot](vehicle.md#leállás-akkumulátor-töltöttségnél-vagy-hatótávnál) |
| **Várakozás az autó új adatára.** | [A Nova az autó következő új értékénél áll le](vehicle.md#amikor-a-korlát-nem-állítja-le-a-töltést-vagy-későn) |
| **A saját korlátja a maximum.** | Ön állította be ezt a korlátot. Ha szeretné, emelje meg |
| **Telepítési korlát** | A telepítő által beállított maximum |
| **A kábel korlátozza a töltést** | A töltőkábel nem bír el többet: [kábelfelismerés](charger-settings.md#kábelérzékelés) |
| **A töltő forró: az áram …-ra csökkent** | [A töltő védi magát a hőtől](#a-töltő-forró) |
| **Vezérlő korlát** | A [vezérlő maximuma](charger-settings.md#a-három-maximális-áram) |
| **A vezérlővel való kommunikáció korlátja** | Biztonsági korlát, ha a Nova elveszíti a kapcsolatot a vezérlővel |
| **A töltéshez tartsa oda a kártyát.** | A töltő [kártyát kér](badges.md) |
| Üzenet a **napról** | **Napelem** mód: lásd [Napelemes töltés](solar-charging.md#üzenetek-a-töltés-képernyőn) |
| Üzenet az **ütemezésről**, egy idősávról vagy egy **célról** | **Ütemezett** mód: lásd [Ütemezett töltés](scheduled-charging.md) |
| Üzenet az **otthonáról** vagy a **mérőjéről** | A [terheléskorlátozás](load-shedding.md) védi a főkismegszakítót |
| **Töltőhiba** | A töltő biztonsági okból leállt. Lásd [a fenti táblázatot](#ha-valami-nem-stimmel) |

A Töltés képernyő tetején a **Figyelmeztetések** címke azt jelzi, hogy valamire figyelni kell. Nyomja meg, és olvassa el a részleteket.

## A frissítés nem működik

Nyissa meg a **Beállítások** > **Firmware** oldalt. A futó verzió csak akkor változik, ha a frissítés sikerült.

| Mit mond az oldal | Mit tegyen |
|---|---|
| **Nem lehet frissítést keresni** | Ellenőrizze, hogy a telefonjának vagy számítógépének van-e internete. Vagy küldje el a frissítőfájlt |
| **A töltő nem éri el a GitHubot, vagy a kapcsolata túl lassú** | Ellenőrizze, hogy az útválasztónak van-e internete, és a Wi-Fi jól eléri-e a töltőt. Vagy küldje el a frissítőfájlt |
| **Ez a verzió még nincs kész** | Várjon tíz percet, és nézze meg újra |
| **Töltés folyamatban van** | Koppintson a **Szünet** gombra a **Töltés** képernyőn, majd próbálja újra |
| **Nem fut frissítés** | A kérés nem jutott el a töltőhöz. Próbálja újra |
| **A frissítés nem fejeződött be** vagy **A letöltés nem sikerült** | Próbálja újra később, vagy küldje el a frissítőfájlt |

[Hogyan frissítsen](user-guide.md#a-nova-frissítése) · [Fájl küldése](installation.md#a-firmware-frissítése)

## Nem érkezik meg a nyelv

[Hogyan működnek a nyelvek](user-guide.md#válassza-ki-a-nyelvet)

| Amit lát | Mit tegyen |
|---|---|
| Nincs nyelvgomb felül | A gombok csak akkor jelennek meg, ha a töltő az otthoni Wi-Fi-n van, és a saját `nova-` hálózata ki van kapcsolva. Ha egyszer megnyomta az **English** gombot, a **Beállítások** > **Nyelv** alatt válasszon |
| **A töltő nem éri el az internetet.** | Ellenőrizze, hogy az útválasztónak van-e internete. Közvetlenül a töltő indítása után várjon egy percet. Internet nélkül angolban marad |
| **Próbálja újra a töltés után.** | Az MQTT be van kapcsolva, és az autó tölt. Várja meg a végét, vagy koppintson a **Szünet** gombra, majd válassza ki újra a nyelvet |
| **Előbb távolítson el egy nyelvet.** | A 4 MB memóriájú Wi-Fi-panel hármat tart meg. Távolítson el egyet a **Beállítások** alatt |
| **Túl sok próbálkozás. Próbálja később.** | Várjon legfeljebb egy órát |
| **A töltő elfoglalt. Próbálja újra.** vagy **A letöltés nem sikerült.** | Várjon néhány percet, és ha frissítés fut, annak a végét is. Utána próbálja újra |
| Frissítés után egyes szövegek angolul vannak | Nyissa meg az oldalt, amikor nem fut töltés, és a töltőnek legyen internete |

## A töltő forró

Kb. 65 °C-os belső hőmérséklet felett a töltő magától csökkenti az áramot, szükség esetén 6 A-ig. A töltés folytatódik, de lassabban. A normál áram akkor tér vissza, amikor kb. 60 °C-ra hűlt. Ha még tovább melegszik, a töltés hibával leáll.

- Teljes napon vagy zárt dobozban árnyékot és levegőt biztosítson neki.
- Alacsonyabb [áramkorlát](user-guide.md#töltési-korlát-beállítása) választása is csökkenti a hőt.
- Ha hűvös időben is előfordul, vagy ha égett szagot érez, vagy nyomot lát a kábelen vagy a dugón, kapcsolja ki a megszakítót, és hívjon villanyszerelőt. A laza vezeték felmelegszik.

## Töltődiagnosztika

A **Beállítások** > **Töltő állapota** oldalon a **Töltődiagnosztika** mutatja, hány hibát számolt a töltő a gyártása óta, és mely biztonsági ellenőrzések vannak bekapcsolva.

| Számláló | Mit számol |
|---|---|
| **Észlelt szivárgóáramok** | Az áram az autón kívül máshol szivárgott el, és a töltő megszakította az áramellátást |
| **Földelési hibák** | A töltő nem találta meg a ház földelését |
| **Reléberagadási hibák** | A töltőn belüli kapcsoló nem nyitott ki, amikor kellett volna |

Ezek a számlálók magától soha nem csökkennek, és kb. 250-nél megállnak. Egy régi szám önmagában nem probléma: egyes töltőknél egy egyszerű áramszünet is ad egy földelési hibát. Figyelje, hogy egy szám **nő-e**. Ha nő, hívjon villanyszerelőt. Beragadt relé esetén előbb kapcsolja ki a megszakítót.

**Egy biztonsági ellenőrzés ki van kapcsolva.** A töltő egyik védelmét kikapcsolták a beállításaiban. Kérdezze meg a telepítőt, miért, és kéresse, hogy kapcsolja vissza ([mit csinál az egyes ellenőrzés](charger-settings.md#biztonság)). Az ÁVK-önteszt figyelmeztetés nélkül is lehet kikapcsolva: nincs rá szükség, ha az áramkörnek már van saját áramvédő kapcsolója.

A **Nincs adat** azt jelenti, hogy a töltőnek nincs ez az ellenőrzése, vagy a Nova nem tudja megállapítani.

## Munkamenet-korlátok és áramszünetek

**A töltés folytatásához** várjon 30 másodpercet, majd koppintson a **Folytatás korlát nélkül** gombra, vagy röviden nyomja meg a töltő gombját. Új korlátot is beállíthat. Ekkor a töltés folytatódik, hacsak nem szüneteltette.

Az autó kihúzása, vagy a **Töltési korlát** > **Ez a töltés** > **Korlát törlése** választása törli a korlátot. Egy elért korlát törlése újraindíthatja a töltést. A **Folytatás**, a **Boost** vagy a **Ki** módból kilépés is törli az elért korlátot.

Szünet, módváltás vagy hiba esetén az aktív korlát addig marad érvényben, amíg a töltés el nem éri.

**Áramszünet vagy újraindítás után**

- A korlát megmarad. Az elért korlát azonnal mentésre kerül, és a töltés leállva marad.
- A még el nem ért korlát számlálásából legfeljebb 5 percnyi töltés elveszhet, és ezt újra kell tölteni: ilyenkor az autó kicsit többet kap.
- Az áramszünet előtti utolsó 30 másodpercben beállított vagy törölt korlát elveszhet, vagy visszajöhet.
- Ha az áramszünet alatt autót cserélt, a töltő nem mindig tudja megkülönböztetni.

**Ha a következő autó nem tölt.** Általában az autó kihúzása elég. Áramszünet vagy újraindítás után a töltő nem biztos, hogy látta az autó távozását, például ha a töltőn magán van beállítva késleltetett időzítő. Nyomja meg a **Folytatás korlát nélkül** vagy a **Folytatás** gombot.

## Ütemezés áramszünet után

A töltés legfeljebb öt perc töltésnyivel túllépheti a célt. Ha az áramszünet alatt autót cserélt, és a töltés várakozásban maradt, a Nova még az előző autó energiáját számolhatja. Mielőtt emelné a célt, vagy elindítaná a **Boost**ot, ellenőrizze a célt.
