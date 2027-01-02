[English](../en/switch-to-nova.md) · [Minden útmutató](README.md)

# Váltás Novára

Van már webes oldala az OpenEVSE töltőjének? A böngészőjéből telepítheti rá a Novát. Nincs mit kinyitni vagy szétszedni, és [visszatérhet](#visszatérés-az-eredeti-firmware-hez).

**A jelenlegi beállításai nem kerülnek át.** Jegyezze fel őket, mielőtt elkezdi.

[Működik a töltőmön?](#működik-a-töltőmön) · [Mi változik](#mi-változik) · [A Nova telepítése](#a-nova-telepítése) · [Visszatérés](#visszatérés-az-eredeti-firmware-hez) · [USB-n](#a-nova-telepítése-usb-n)

## Működik a töltőmön?

Nyissa meg a töltő jelenlegi oldalát, majd a **Settings** (beállítások) > **Firmware** menüpontot. Két sort nézzen meg:

| Sor | Ez kell |
|---|---|
| **Device Build Environment** (eszközfelépítési környezet) | `openevse_wifi_v1` vagy `openevse_wifi_v1_16mb` |
| **OpenEVSE firmware** | **8.2.3 vagy újabb** |

A nevek verziónként kissé eltérhetnek.

- **Más név van az első sorban?** A Nova nem illik rá. Ez a helyzet a nagy színes érintőképernyős töltőknél, vagy a hálózati (Ethernet) csatlakozóval rendelkezőknél.
- **A második sorban kisebb szám áll?** Előbb frissíttesse a töltő vezérlőjét. [Ez az oka](installation.md#mielőtt-telepíti-novát).

## Mi változik

A főbb dolgokat újra megtalálja, néha más néven:

| Korábban | A Novában |
|---|---|
| Eco mode, Solar Divert | [**Napelem** mód](solar-charging.md) |
| Current Shaper | [**Terheléskorlátozás**](load-shedding.md) |
| Charge Manager, időzítési szabályok | [**Ütemezett** mód](scheduled-charging.md) |
| Session limit | [Korlát időre, energiára, akkumulátorra vagy hatótávra](user-guide.md#az-adott-töltés-leállítása-idő-vagy-energia-után) |
| RFID badges | [Kártyák](badges.md), újra hozzá kell adni |
| OpenEVSE integráció a Home Assistantben | [Felfedezés MQTT-n](home-assistant.md), saját kártyával |

**A Nova nem kínálja** az OCPP-t, az Emoncmst, a közvetlen kapcsolatot a Tesla-fiókkal, az áram megosztását több töltő között, és a beépített HTTPS-t. Ha valamelyikük nélkül nem tud élni, maradjon az eredeti firmware-nél.

**Az automatizálásait újra el kell készíteni.** A korábbi Home Assistant-integráció, az MQTT-topicok és az API nem működnek a Novával.

## A Nova telepítése

### 1. Jegyezze fel a beállításait

Képernyőképek is elegendők:

- a maximális áramot, és hogy a töltő egyfázisú-e vagy háromfázisú;
- a Wi-Fi-hálózata nevét és jelszavát;
- az MQTT-broker címét és felhasználónevét, valamint a mérő topicjait;
- a töltési idősávjait.

A töltési előzmények nem kerülnek át. Ha meg szeretné őrizni, előbb töltse le.

### 2. Töltse le a Novát

A [Nova kiadási oldalán](https://github.com/KipK/openevse-nova/releases) vegye a `.bin` fájlt, amelynek nevében **nincs** `usb`. Ugyanez a fájl való minden támogatott töltőre.

### 3. Telepítse

1. **Húzza ki az autót.**
2. A töltő jelenlegi oldalán nyissa meg a **Settings** (beállítások) > **Firmware** menüpontot.
3. A **Firmware update** (firmware-frissítés) alatt válassza ki a fájlt, majd nyomja meg az **Install firmware** (Firmware telepítése) gombot.
4. Várjon két percet, **ne szakítsa meg az áramellátást**. A régi oldal nem válaszol többé: ez normális.

### 4. Állítsa be a töltőt

Megjelenik egy új Wi-Fi-hálózat, a `nova-` és hat karakter. A jelszava `openevse`. Csatlakozzon hozzá, és kövesse az [első beállítást](installation.md#első-beállítás).

> **Állítsa be az áramkör megfelelő maximális áramát**, azt, amelyet feljegyzett. Ha nem biztos benne, kérdezze meg a villanyszerelőt.

Utána állítsa vissza, amit használt: a [mérőt](home-meter.md), a [terheléskorlátozást](load-shedding.md#gyors-beállítás), a [napelemet](solar-charging.md#gyors-beállítás), az [ütemezést](scheduled-charging.md), a [kártyákat](badges.md#kártya-hozzáadása).

Az energia-összesítés megtartásához nyissa meg a **Beállítások** > **Energiaszámláló** oldalt, és nyomja meg a **Vezérlő összegének importálása** gombot.

### 5. Próbálja ki

Dugja be az autót, és indítson el egy töltést. A **Töltés** képernyőn ellenőrizze, hogy a **Megengedett maximum** az, amit vár.

### Nincs `nova-` hálózat?

| Amit lát | Mi történt | Mit tegyen |
|---|---|---|
| A régi oldal még válaszol | A fájl nem települt | Ellenőrizze a fájlt, és próbálja újra |
| Visszatért egy `OpenEVSE_` hálózat | A Nova nem indult el, a töltő visszaállította a régi firmware-t | Csatlakozzon ahhoz a hálózathoz, jelszava `openevse`, és adja meg újra a beállításait. Ezután újra megpróbálhatja |
| Semmi 5 perc után sem | Lehet, hogy a töltő nem indult újra | Kapcsolja ki a megszakítóját egy percre, majd be újra. Ha semmi nem jön vissza, még mindig ott van az [USB](#a-nova-telepítése-usb-n) |

## Visszatérés az eredeti firmware-hez

A Nova beállításai elvesznek: [mentse őket fájlba](installation.md#beállítások-mentése-és-visszaállítása), ha esetleg visszatérne.

1. Töltse le az eredeti firmware-t [a kiadási oldaláról](https://github.com/OpenEVSE/openevse_esp32_firmware/releases). Azt vegye, amelyik volt: `openevse_wifi_v1.bin`, vagy `openevse_wifi_v1_16mb.bin`.
2. **Húzza ki az autót.** A Nova nem engedi a telepítést, amíg az autó be van dugva.
3. A Novában nyissa meg a **Beállítások** > **Firmware** oldalt, és válassza ki ezt a fájlt.
4. Nyomja meg a **Telepítés áttekintése** gombot. A Nova figyelmeztet, hogy ez a firmware másik projekttől származik: erősítse meg.
5. Várja meg az `OpenEVSE_` hálózatot, jelszava `openevse`, és állítsa be újra a töltőt.

Az eredeti firmware-nek saját védelmei és korlátai vannak: töltés előtt ellenőrizze a maximális áramot.

## A Nova telepítése USB-n

Csak új panelnél hasznos, vagy ha a töltő már nem válaszol.

> **Veszély: hálózati feszültség.** A Wi-Fi-panel a töltőn belül van. Egy képzett villanyszerelőnek ki kell kapcsolnia a megszakítót, majd ki kell vennie a panelt, **mielőtt** azt számítógéphez csatlakoztatnák.

Szükséges egy **3,3 V**-os USB–soros adapter és az [esptool](https://github.com/espressif/esptool) program.

**1. Állapítsa meg, milyen panelje van.** 4 MB vagy 16 MB memóriája van:

```bash
esptool flash_id
```

Nézze meg a **Detected flash size** sort.

**2. Vegye a megfelelő fájlt** a [Nova kiadási oldalán](https://github.com/KipK/openevse-nova/releases):

| Detected flash size | Fájl, amelynek neve ezzel végződik |
|---|---|
| **4MB** | `usb-4mb.bin` |
| **16MB** | `usb-16mb.bin` |

**3. Telepítse.** A fájlnevet cserélje le a sajátjára:

```bash
esptool erase_flash
esptool write_flash 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

**A panelen minden törlődik**, a beállításokkal együtt. Tegye vissza a panelt, kapcsolja be az áramot, majd végezze el az [első beállítást](installation.md#első-beállítás).

**4 MB-os fájlt tett 16 MB-os panelre?** A Nova működik, de három hozzáadott nyelvet tart meg az összes helyett. Ezen csak egy új USB-s telepítés változtat: az oldalról végzett frissítés soha nem változtatja meg a memória felosztását. A 16 MB-os fájl nem fér el 4 MB-os panelen: az esptool visszautasítja.
