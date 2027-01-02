[English](../en/install-usb.md) · [Minden útmutató](README.md)

# A Nova telepítése USB-n

Új panelhez, vagy olyan töltőhöz, amely már nem válaszol. Ha a töltője megjeleníti a weboldalát, nincs szükség USB-re: [frissítse az oldalról](user-guide.md#a-nova-frissítése), vagy [térjen át az eredeti firmware-ből](switch-to-nova.md#a-nova-telepítése).

> **Veszély: hálózati feszültség.** A Wi-Fi-panel a töltőn belül van. Villanyszerelőnek ki kell kapcsolnia a kismegszakítót, majd ki kell vennie a panelt, **mielőtt** számítógéphez csatlakoztatják.

Ez az oldal az **OpenEVSE WiFi V1** panelre vonatkozik: nincs színes kijelző és nincs Ethernet-csatlakozó. A Nova a többin nem működik.

## Kétféle telepítés

| | Új telepítés | Frissítés |
|---|---|---|
| Mikor | Új panel, másik firmware, olyan panel, amely nem indul el | Olyan panel, amelyen már van Nova |
| A beállításai | **Mind törlődik**, a Wi-Fi is | Megmaradnak |
| Fájl, amelyet használjon | `usb-4mb.bin` vagy `usb-16mb.bin` végű | Az, amelynek a nevében nincs `usb` |

Ha nem biztos benne, előbb próbálja a frissítést: nem törli a beállításokat. Ha a Nova ezután sem indul el, végezzen új telepítést.

## A panel csatlakoztatása

Szükség van egy számítógépre és egy USB-soros adapterre. **Állítsa az adaptert 3,3 V-ra.** A panel tápcsatlakozója 5 V-ot is elfogad, ha az adapter csak ezt adja.

1. Csatlakoztassa az adaptert a panelhez: TX az RX-hez, RX a TX-hez, föld (GND) a földhöz, és a tápellátás.
2. Tegye a panelt telepítési módba: **tartsa lenyomva a `GPIO0` gombot**, nyomja meg és engedje fel a `RESET` gombot, majd engedje fel a `GPIO0` gombot.

Ha a számítógép nem kap választ, ismételje meg a 2. lépést. Előfordulhat, hogy minden parancs előtt szükség lesz rá.

## Böngészőből

A legkönnyebb mód, telepítés nélkül: nyissa meg a **[Nova telepítési oldalát](https://kipk.github.io/openevse-nova/install/)** Chrome, Edge vagy Opera böngészőben számítógépen. Felismeri a panel memóriáját, kiválasztja a megfelelő fájlokat, és mindkét módot felkínálja.

1. Jelölje be a biztonsági négyzetet, majd nyomja meg ezt: **Válassza ki a portot, és csatlakozzon**, és válassza ki az adaptere portját.
2. Válasszon: **Frissítés, a beállításaim megtartása** vagy **Új telepítés**.
3. Várja meg, amíg megjelenik: **Kész**. Addig ne húzzon ki semmit: ez legfeljebb körülbelül négy perc.

Az újbóli csatlakozáshoz előbb tegye a panelt ismét telepítési módba.

## Parancsokkal

### 1. Az esptool telepítése

Az [esptool](https://github.com/espressif/esptool) a chip gyártójának eszköze. Az 5-ös vagy újabb verziót használja:

- **Windows, Mac, Linux**: töltse le az [esptool kiadásainak oldaláról](https://github.com/espressif/esptool/releases), csomagolja ki, és nyisson terminált a mappájában;
- **vagy Pythonnal**: `pip install esptool`.

Ha letöltötte, Windows alatt `.\esptool`, Mac és Linux alatt `./esptool` alakot írjon az `esptool` helyett.

### 2. A panel megvizsgálása

```bash
esptool flash-id
```

Olvassa el a **Detected flash size** (észlelt flash-méret) sort: `4MB` vagy `16MB`. Ha az esptool rossz portot választ, adja meg a sajátját: `esptool --port COM5 flash-id` Windows alatt, `esptool --port /dev/ttyUSB0 flash-id` Linuxon.

### 3. Telepítés

Vegye a fájlt a [Nova kiadások oldaláról](https://github.com/KipK/openevse-nova/releases), és az alábbi parancsokban a fájlnevet cserélje le az Ön fájljának nevére.

**Új telepítés: a panelen minden törlődik.**

4 MB-os panelhez:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-4mb.bin
```

16 MB-os panelhez:

```bash
esptool write-flash --erase-all 0x0 nova-esp32-v1.0.0-usb-16mb.bin
```

**Frissítés: a beállításai megmaradnak.** Ugyanez a két parancs mindkét panelhez, ebben a sorrendben:

```bash
esptool write-flash 0x10000 nova-esp32-v1.0.0.bin
esptool erase-region 0xe000 0x2000
```

Az első felírja a Novát. A második azt mondja a panelnek, hogy ezt a verziót indítsa el, nem a korábbit.

Ellenőrizze a címeket, mielőtt Enter-t nyom: a rossz helyre írt fájl miatt a panel nem indul el. Ilyenkor mindig végezhet új telepítést.

## A panel visszahelyezése

1. Húzza ki az adaptert.
2. A villanyszerelő még kikapcsolt kismegszakító mellett visszateszi a panelt, lezárja a töltőt, majd bekapcsolja az áramot.
3. Új telepítés után végezze el az [első beállítást](installation.md#első-beállítás). Frissítés után nyissa meg a Novát a szokásos módon.

## Ha valami nem sikerül

| Amit lát | Teendő |
|---|---|
| `Failed to connect`, vagy nincs válasz | Tegye a panelt újra telepítési módba. Ellenőrizze, hogy a TX és az RX keresztbe van-e kötve |
| A port foglalt vagy nem található | Zárja be a többi programot, amely használja. Próbáljon másik USB-kábelt: egyesek csak tápellátást adnak át |
| A kábel kihúzódott írás közben | Indítsa újra ugyanazt a telepítést. Semmi nem romlik el véglegesen |
| Az esptool elutasítja a 16 MB-os fájlt | A panelen 4 MB van: vegye a `usb-4mb.bin` fájlt |
| A 16 MB-os panel csak három hozzáadott nyelvet tart meg | A 4 MB-os fájl van rajta. Csak a `usb-16mb.bin` fájllal végzett új telepítés változtat ezen |
