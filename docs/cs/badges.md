[English](../en/badges.md) · [Všechny návody](README.md)

# Nabíjení s kartou

Má-li vaše nabíjecí stanice čtečku karet, můžete nabíjení vyhradit lidem, kteří mají kartu. Zpočátku je přístup volný: kartu nepotřebuje nikdo.

Samotná karta stačí ke spuštění, zastavení i obnovení nabíjení, i bez Wi-Fi.

## Každý den

| Chci… | Co udělat |
|---|---|
| Nabíjet | Přiložte kartu a pak do minuty zapojte auto. Nebo nejdřív zapojte auto a potom přiložte kartu |
| Zastavit | Přiložte stejnou kartu |
| Pokračovat | Přiložte ji znovu |

Držte kartu u čtečky asi jednu sekundu. Mezi dvěma přiloženími ji odneste aspoň na tři sekundy. Karta ponechaná na čtečce se počítá jen jednou.

Příklad: večer Anna zapojí auto v režimu **Plán** a přiloží kartu. Nabíjení se samo spustí ve 22:00. Pokud si to v 21:00 rozmyslí, kartu přiloží znovu a nic se nespustí.

- Zvolený režim se respektuje: v režimu **Solár** nebo **Plán** auto čeká na slunce nebo na naplánovaný čas. V režimu **Vypnuto** karta nic nespustí.
- Po zastavení nabíjecí stanice čeká 30 sekund, než nabíjení znovu spustí. Kartu znovu přikládat nemusíte.
- Pokud dům spotřebovává příliš mnoho výkonu, [omezení odběru](load-shedding.md) nechá auto čekat. Potom se nabíjení samo spustí.
- Zatímco se auto Anny nabíjí, Markova karta nic nedělá.
- Pokud auto zastavil [limit tohoto nabíjení](user-guide.md#ukončení-tohoto-nabíjení-po-čase-nebo-energii), přiložení karty limit zruší a nabíjení znovu spustí.

**Kartu musíte přiložit znovu**, jakmile bylo auto odpojeno, a po výpadku napájení, aktualizaci nebo restartu nabíjecí stanice. Po výpadku v noci tedy auto čeká na vaši kartu. U tlačítka [**Spustit**](user-guide.md#každé-nabíjení-spouštět-sami) je to jinak: po výpadku napájení ho není třeba stisknout znovu.

## Přidání karty

1. Otevřete **Nastavení** > **Přístup** a zadejte [instalatérské heslo](installation.md#instalatérské-heslo).
2. V části **Karty** zadejte název, například „Anna“, a potom stiskněte **Přidat kartu**.
3. Na displeji nabíjecí stanice se objeví `Pridat kartu`. Přiložte kartu ke čtečce do minuty: tam se objeví `Karta pridana` a na stránce **Karta přidána.**
4. Zaškrtněte **Pro nabíjení vyžadovat kartu**.

Můžete uložit až 16 karet. Kartu odeberete tlačítkem **Odebrat**. Pokud tato karta spustila aktuální nabíjení, nabíjení se zastaví. Dokud je vyžadována karta, musí zůstat aspoň jedna.

**Zaškrtnutí políčka zastaví aktuální nabíjení.** Potom přiložte kartu, aby se nabíjení obnovilo.

Telefon obvykle nemůže sloužit jako karta: pokaždé vydá jiné číslo.

## Spuštění bez karty

Zapomněli jste kartu? Pokud zapnete **Povolit start bez karty z webové stránky nebo MQTT**, nabídne obrazovka **Nabíjení** tlačítko **Spustit bez karty**, když je připojené auto. Volba je zpočátku vypnutá.

**Kdokoli ve vaší síti pak může nabíjení spustit**, také z vlastní Wi-Fi nabíjecí stanice. Totéž může Home Assistant, pokud zaškrtnete [**Přijímat příkazy**](home-assistant.md#přijímat-příkazy): [kartička pro přehled](home-assistant.md#kartička-pro-přehled) pak zobrazí stejné tlačítko.

Toto povolení platí pro připojené auto. Další nabíjení vyžaduje kartu, nebo další **Spustit bez karty**. Kterákoli uložená karta může toto nabíjení zastavit.

Bez této volby může kdokoli dál nabíjení pozastavit z webové stránky a obnovit nabíjení, které už karta povolila.

## Co říká nabíjecí stanice

| Obrazovka | Displej nabíjecí stanice | Co udělat |
|---|---|---|
| **Přiložte kartu pro nabíjení.** | `Prilozte kartu` | Přiložte kartu |
| **Neznámá karta.** | `Neznama karta` | Karta není uložena: přidejte ji |
| **Čtečka karet neodpovídá.** | `Chyba RFID` | Viz níže |

Při přidávání karty může displej nabíjecí stanice ukázat také `Karta uz ulozena` (tato karta už je v seznamu) nebo `Karta nepridana` (přidejte ji znovu).

Displej nabíjecí stanice tyto texty ukazuje jen tehdy, když na něj [Nova zapisuje](user-guide.md#displej-nabíjecí-stanice).

## Když čtečka přestane odpovídat

Aktuální nabíjení pokračuje. Nové nabíjení nelze spustit, ani s **Spustit bez karty**.

Dokud se to nepodaří opravit, odškrtněte v **Nastavení** > **Přístup** volbu **Pro nabíjení vyžadovat kartu**. Vaše karty zůstanou uložené.

Pokud stránka hlásí, že nastavení karet je poškozené, stiskněte **Vypnout ochranu** a potom karty přidejte znovu.

## Dobré vědět

- **Kartu lze okopírovat.** Zabrání tomu, aby nabíjecí stanici použil kolemjdoucí, ale nejde o zámek pro vysoké zabezpečení.
- Nova nikdy nezobrazí ani neodešle číslo karty. Jména se objeví jen na stránce **Přístup**.
