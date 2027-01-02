[English](../en/scheduled-charging.md) · [Všechny návody](README.md)

# Nabíjení v levném tarifu

Nastavte až šest časových úseků bez hesla.

## Levné noční hodiny

1. Otevřete **Nastavení** > **Plán** a zaškrtněte **Plánovat nabíjení**.
2. Vyberte dny, kdy má nabíjení začít. Pro pátek večer až sobotní ráno vyberte pátek, nastavte **Začátek** na 22:00 a **Konec** na 06:00.
3. Zkontrolujte **Časové pásmo**, klepněte na **Uložit** a zkontrolujte zobrazený čas nabíjecí stanice.
4. Na obrazovce **Nabíjení** zvolte **Plán**.

![Stránka Plán: každou noc od 22:00 do 06:00, s náhodným začátkem a cílem 20 kWh](../images/en/schedule.png)

Zapojte auto, kdykoli chcete. Obrazovka ukáže další čas začátku. Nabíjení se spustí do minuty od ukázaného času a skončí na konci úseku. Je-li čas konce stejný jako čas začátku nebo dřívější, úsek končí až příští den.

## Ne všichni ve stejnou minutu

**Náhodný začátek (min)** posune začátek každého úseku o několik minut, vybraných náhodně, aby všechny nabíjecí stanice nezačaly najednou, když začne levný tarif. Zadejte nejdelší zpoždění, nejvýše 60, a potom **Uložit**; 0 to vypne.

Příklad: při hodnotě 30 a úseku od 22:00 se nabíjení může jednu noc spustit ve 22:17 a druhou ve 22:04. Obrazovka **Nabíjení** ukazuje skutečný čas. **Boost** se spustí hned.

Konec úseku se nemění. V krátkém úseku pak zbývá méně času a cíle se nemusí podařit dosáhnout.

## Slunce přes den, doplnění v noci

Je-li zapnuté [solární nabíjení](solar-charging.md), zaškrtněte **Nabíjet na slunce mimo časová okna**. Na obrazovce **Nabíjení** nechte zvolený **Plán**.

## Co znamenají pojmy

**Zastavit po dosažení cíle** omezuje energii dodanou během naplánovaných úseků. Při cíli 20 kWh, když auto od připojení už přijalo 8 kWh, může plánované nabíjení přidat dalších 12 kWh.

Cíl zůstává nastavený i pro další nabíjení. Solární nabíjení a Boost se počítají do celkového množství. Za cílem mohou pokračovat solární nabíjení, režim **Normální** i **Boost**.

Chcete-li omezit jen toto nabíjení, použijte [**Toto nabíjení**](user-guide.md#ukončení-tohoto-nabíjení-po-čase-nebo-energii).

## Potřebuji auto hned

V režimu **Solár** nebo **Plán** klepněte na **Boost**, zvolte dobu (výchozí 2 hodiny) nebo **Do odpojení**, potom klepněte na **Spustit**.

Boost respektuje proudový limit i omezení odběru. Může zrušit pozastavení a zruší už dosažený limit tohoto nabíjení. **Zastavit Boost** vrátí předchozí režim, ale pozastavení neobnoví. Výpadek napájení Boost zruší.

## Čas a časové pásmo

Po výpadku napájení počká plánované nabíjení, až se hodiny synchronizují přes internet nebo s místním časovým serverem nastaveným na stránce **Síť**. Solární nabíjení a Boost fungují dál. Pokud je zobrazený čas špatný, opravte časové pásmo a uložte.

[Po výpadku napájení](troubleshooting.md#plánování-po-výpadku-napájení)
