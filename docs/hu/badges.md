[English](../en/badges.md) · [Minden útmutató](README.md)

# Töltés kártyával

Ha a töltőnek van kártyaolvasója, a töltést a kártyával rendelkező személyeknek tarthatja fenn: csak ők tölthetnek. Kezdetben szabadon használhatja bárki a töltőt: senkinek nincs szüksége kártyára.

A kártya önmagában elég a töltés indításához, leállításához és folytatásához, Wi-Fi nélkül is.

## Hétköznapi használat

| Mit szeretnék… | Mit kell tenni |
|---|---|
| Tölteni | Tartsa oda a kártyát, majd egy percen belül csatlakoztassa az autót. Vagy előbb csatlakoztassa az autót, majd tartsa oda a kártyát |
| Leállítani | Tartsa oda ugyanazt a kártyát |
| Folytatni | Tartsa újra oda |

Tartsa a kártyát körülbelül egy másodpercig az olvasóhoz. Két érintés között legalább három másodpercig vegye el a kártyát. Az olvasón hagyott kártya csak egyszer számít.

Példa: Anna este, **Ütemezett** módban csatlakoztatja az autóját, és odatartja a kártyáját. A töltés 22:00-kor magától indul. Ha 21:00-kor meggondolja magát, újra odatartja a kártyáját, és semmi nem indul el.

- A kiválasztott mód érvényes: **Napelem** vagy **Ütemezett** módban az autó a napsütésre vagy a megtervezett időpontra vár. **Ki** módban a kártya semmit nem indít.
- Leállítás után a töltő 30 másodpercet vár, mielőtt újra indulna. Nem kell újra odatartania a kártyát.
- Ha a ház túl sok teljesítményt használ, a [terheléskorlátozás](load-shedding.md) miatt az autó várakozik. Utána magától indul.
- Amíg Anna autója tölt, Marc kártyája nem tesz semmit.
- Ha egy [töltési korlát](user-guide.md#az-adott-töltés-leállítása-idő-vagy-energia-után) leállította az autót, a kártya odatartása törli a korlátot, és újra elindítja a töltést.

**Újra oda kell tartania a kártyát**, miután az autót kihúzták, illetve áramkimaradás, frissítés vagy a töltő újraindítása után. Így éjszakai áramkimaradás után az autó a kártyájára vár. A töltés [**Indítás**](user-guide.md#minden-töltést-ön-indítson-el) gombbal való elindítása más: áramkimaradás után nem kell megismételni.

## Kártya hozzáadása

1. Nyissa meg a **Beállítások** > **Hozzáférés** oldalt, és írja be a [telepítői jelszót](installation.md#a-telepítői-jelszó).
2. A **Kártyák** alatt írjon be egy nevet, például „Anna”-t, majd nyomja meg a **Kártya hozzáadása** gombot.
3. A töltő kijelzőjén ez jelenik meg: `Uj kartyat ide`. Egy percen belül tartsa oda a kártyát az olvasóhoz: ott a `Kartya felveve` szöveg jelenik meg, az oldalon pedig a **Kártya hozzáadva.** üzenet.
4. Jelölje be a **Töltés csak kártyával** opciót.

Legfeljebb 16 kártyát tárolhat. Törléshez nyomja meg a **Törlés** gombot. Ha ez a kártya indította a mostani töltést, a töltés leáll. Amíg a kártya kötelező, legalább egynek maradnia kell.

**A jelölőnégyzet bejelölése leállítja a jelenlegi töltést.** Utána tartson oda egy kártyát a folytatáshoz.

Telefon általában nem lehet kártya: minden alkalommal más számot ad.

## Indítás kártya nélkül

Elfelejtette a kártyáját? Ha bekapcsolja a **Kártya nélküli indítás engedélyezése a weboldalról vagy MQTT-n** opciót, a **Töltés** képernyő csatlakoztatott autó esetén az **Indítás kártya nélkül** gombot kínálja. Az opció kezdetben ki van kapcsolva.

**Ekkor bárki a hálózatán indíthat töltést**, a töltő saját Wi-Fi-hálózatáról is. A Home Assistant is indíthat, ha bejelölte a [**Parancsok fogadása**](home-assistant.md#parancsok-fogadása) opciót: ekkor a [műszerfal-kártya](home-assistant.md#a-műszerfal-kártya) ugyanazt a gombot mutatja.

Ez az engedély a most csatlakoztatott autóra szól. A következő töltéshez kártya vagy újabb **Indítás kártya nélkül** kell. Bármelyik tárolt kártya leállíthatja ezt a töltést.

E nélkül az opció nélkül is bárki szüneteltetheti a töltést az oldalról, és folytathat olyan töltést, amelyet egy kártya már engedélyezett.

## Mit mond a töltő

| Töltés képernyő | A töltő kijelzője | Mit tegyen |
|---|---|---|
| **A töltéshez tartsa oda a kártyát.** | `Kartyat ide` | Tartsa oda a kártyáját |
| **Ismeretlen kártya.** | `Idegen kartya` | Ez a kártya nincs tárolva: adja hozzá |
| **A kártyaolvasó nem válaszol.** | `RFID hiba` | Lásd lentebb |

Kártya hozzáadásakor a töltő kijelzője a `Mar felveve` szöveget is mutathatja (ez a kártya már szerepel a listán), vagy a `Nem lett felveve` szöveget (adja hozzá újra).

A töltő kijelzője csak akkor mutatja ezeket a szövegeket, ha [Nova ír rá](user-guide.md#a-töltő-kijelzője).

## Ha az olvasó nem válaszol

A mostani töltés folytatódik. Új töltés nem indulhat, még az **Indítás kártya nélkül** gombbal sem.

Amíg meg nem javítják, vegye ki a pipát a **Töltés csak kártyával** opció mellől a **Beállítások** > **Hozzáférés** oldalon. A kártyái tárolva maradnak.

Ha az oldal szerint a kártyabeállítások sérültek, nyomja meg a **Védelem kikapcsolása** gombot, majd adja hozzá újra a kártyáit.

## Jó tudni

- **A kártyát le lehet másolni.** Megakadályozza, hogy az arra járók használják a töltőt, de nem nagy biztonságú zár.
- Nova soha nem mutatja és nem küldi el a kártya számát. A nevek csak a **Hozzáférés** oldalon láthatók.
