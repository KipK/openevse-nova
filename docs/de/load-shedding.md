[English](../en/load-shedding.md) · [Alle Anleitungen](README.md)

# Warum wird das Laden zu Hause langsamer?

Wird das Laden langsamer, wenn Sie den Backofen einschalten? Das ist das **Lastmanagement**. Ist es aktiviert, passt Nova das Laden an, sobald Ihr Haushalt mehr oder weniger Strom verbraucht. So bleiben Sie innerhalb Ihrer Stromgrenze.

Bleibt zu wenig Leistung übrig, pausiert das Laden. **Sie müssen es nicht neu starten.** Sobald wieder genug Leistung frei ist, kann es etwa 30 Sekunden dauern, bis das Auto weiterlädt.

Das Lastmanagement braucht Zeit, um zu reagieren. **Es ersetzt nicht Ihre Hauptsicherung.**

[Eine Zählermeldung verstehen](#wenn-etwas-nicht-stimmt) · [Lastmanagement einrichten](#schnelleinrichtung)

## Ein Beispiel

Eine Phase, ein Vertrag mit 6 kVA (Grenze 6000, 230 V, eine Wallbox mit 32 A).

| Das Haus ohne das Auto | Das Auto bekommt |
|---|---|
| verbraucht 1200 W | 20 A |
| plus einen Backofen (2000 W) | 12 A |
| plus einen Wasserkocher (2000 W) | eine Pause: weniger als 6 A bleiben übrig |
| der Wasserkocher schaltet ab | 12 A |

---

## Lastmanagement einrichten für Installateure

### Schnelleinrichtung

Arbeiten Sie die Schritte in dieser Reihenfolge ab. Wenn Sie das Lastmanagement speichern, bevor die Zählerwerte ankommen, pausiert das Laden oder fällt auf 6 A, bis sie ankommen. Diese Seiten fragen nach dem Installateur-Passwort, außer Sie haben sie [offen gelassen](installation.md#wählen-sie-welche-seiten-nach-dem-passwort-fragen).

1. [Verbinden Sie den Zähler](home-meter.md), über MQTT oder [über HTTP](home-meter.md#werte-über-http-senden). Schalten Sie einen Wasserkocher mit 2000 W ein und prüfen Sie, ob **Netzleistung** um etwa 2000 W steigt. Ohne Solarmodule sollten Sie nie `Das Haus speist ins Netz ein` sehen. Schlägt eine der beiden Prüfungen fehl, lassen Sie die Einrichtung prüfen, bevor Sie weitermachen.
2. **Prüfen Sie die Grenzen der Wallbox.** Prüfen Sie unter **Einstellungen** > **Elektroinstallation** **Maximaler Strom des Stromkreises** und **Anzahl der Phasen** und drücken Sie dann **Speichern**. Diese Werte beschreiben die Wallbox, nicht das Haus: Sie müssen zu dem passen, was der Elektriker installiert hat. Vorher kann Nova das Lastmanagement nicht speichern. Meldet Nova, dass die gespeicherten Grenzen nicht gelesen werden können, stellen Sie den maximalen Strom erneut ein, prüfen die Anzahl der Phasen und setzen die Haken bei **Ich bestätige die Anzahl der Phasen.** und **Ich bestätige die Inbetriebnahme.**
3. Öffnen Sie **Einstellungen** > **Lastmanagement** und schalten Sie **Lastmanagement aktivieren** ein.
4. Tragen Sie bei **Leistungsgrenze (W oder VA)** die Leistung Ihres Stromvertrags ein:

   | Ihr Vertrag | Eintragen |
   |---|---|
   | 6 kVA | 6000 |
   | 9 kVA | 9000 |
   | 12 kVA | 12000 |

   Nova fügt keinen eigenen Sicherheitsabstand hinzu. Wenn Sie einen möchten, tragen Sie eine niedrigere Zahl ein.

5. **Drei Phasen?** Gibt Ihr Zähler die Ampere jeder Phase an, tragen Sie auch **Strombegrenzung je Phase (A)** ein. Eine Phase kann überlastet sein, während die Summe unauffällig wirkt.
6. Drücken Sie **Speichern**. Die anderen Einstellungen lassen Sie unverändert.

Bei einer Phase und einem Vertrag mit 9 kVA tragen Sie nur eine Zahl ein: 9000.

![Die Seite Lastmanagement mit einer Leistungsgrenze von 9000](../images/en/load-shedding.png)

### Wenn der Zähler ausfällt

Nova wartet standardmäßig 90 Sekunden und tut dann, was Sie unter **Wenn keine Zählerwerte mehr ankommen** gewählt haben:

- **Laden pausieren**: die sichere Wahl und die übliche.
- **Mit 6 A laden**: etwa 1400 W auf einer Phase oder 4100 W auf drei Phasen. Nova sieht dann Ihr Haus nicht mehr. Wählen Sie diese Option nur, wenn Haus und Auto zusammen bei dieser Leistung niemals Ihre Grenze überschreiten können. Ließen die letzten Werte keinen Platz für das Auto, bleibt das Laden pausiert. Nach einem Neustart hat Nova sie aber vergessen: Das Auto kann dann mit 6 A laden, auch wenn das Haus zu viel verbraucht.

Kommt der Zähler wieder, kehrt das Laden von selbst zum normalen Betrieb zurück.

### Die anderen Einstellungen

**Strombegrenzung je Phase (A).** Bei einer Phase und einem Zähler, der die Leistung angibt, lassen Sie das Feld leer. Füllen Sie es aus, wenn:

- Sie eine Phase haben und Ihr Zähler Ampere, aber keine Leistung angibt. Beispiel: eine Hauptsicherung mit 45 A, tragen Sie `45` ein;
- Sie drei Phasen haben. Beispiel: eine Hauptsicherung mit 3 × 25 A, tragen Sie `25` ein.

Nehmen Sie die **Hauptsicherung** des Hauses, nicht die der Wallbox. Eine Angabe wie 15/45 ist ein Bereich: Schauen Sie, auf welchen Wert die Sicherung eingestellt ist. Liegt Ihr Vertrag unter der Sicherung, tragen Sie die Ampere des Vertrags ein (9 kVA auf einer Phase: 45. 12 kVA auf drei Phasen: 20).

Der Wert zählt alles auf der Phase mit, das Auto eingeschlossen. Er braucht den Strom jeder Phase, die die Wallbox nutzt, unter **Messwerte**. Sind beide Grenzen gesetzt, gilt die strengere. Sendet Ihr Zähler seine Ampere verspätet, verwenden Sie nur die Leistungsgrenze ([so prüfen Sie es](home-meter.md#verspätete-werte)).

**Zählerwert ist zu alt nach (Sekunden).** Etwa das Dreifache des Abstands zwischen zwei Werten Ihres Zählers: `90` bei einem Wert alle 30 Sekunden. Bei einem längeren Wert merkt Nova erst später, dass der Zähler keine Werte mehr sendet.

**Wartezeit vor Erhöhung des Stroms (Sekunden).** Lassen Sie `60`. Nova erhöht den Strom erst, wenn die Leistung so lange frei war. Eine kürzere Wartezeit kann dazu führen, dass das Haus die Grenze überschreitet. Das Verlangsamen wird nie verzögert.

**Eine Grenze, die sich im Laufe des Tages ändert.** Ihre Hausautomatisierung kann die Leistungsgrenze senken, zum Beispiel in Spitzenzeiten: siehe [Empfangene Leistungsgrenze](home-meter.md#empfangene-leistungsgrenze). Senden Sie sie über MQTT als Retained-Nachricht; über HTTP einmal pro Änderung. Nach einem Neustart oder dem Speichern der Einstellungen gilt Ihre eingestellte Grenze, bis die gesendete Grenze ankommt.

**W oder VA.** Manche Zähler geben VA statt W an. Nova zählt 1 VA als 1 W. Rechnen Sie nichts um.

### Das Signal Grenzüberschreitung

Optional. Manche Zähler senden ihre Leistung verspätet, können aber sofort melden, dass Ihre vertragliche Leistung überschritten ist. Mit diesem Ein/Aus-Signal reagiert Nova früher. Zur Einrichtung siehe [Das Signal Grenzüberschreitung senden](home-meter.md#das-signal-grenzüberschreitung-senden).

Das Signal kann den Strom nur senken. **Es ersetzt den Zähler nicht**: Die Leistungsgrenze und die Zählerwerte werden weiterhin gebraucht. **Es garantiert auch nicht, dass Ihre Stromversorgung nicht abschaltet.**

Solange das Signal eingeschaltet ist:

- Ein Zählerwert über der Grenze senkt den Strom wie üblich um den passenden Betrag.
- Kommt innerhalb der **Verzögerung vor 6 A** (15 Sekunden) kein Wert an, fällt das Laden auf 6 A.
- Kommt einer an, beginnt die Verzögerung einmal neu. Ist das Signal am Ende immer noch eingeschaltet, fällt das Laden auf 6 A.
- Bei 6 A läuft das Laden weiter, solange der Zähler aktuelle Werte innerhalb der Grenze sendet. Ist das Signal nach derselben Verzögerung noch immer eingeschaltet und gibt es keinen aktuellen Wert, pausiert das Laden, bis das Signal ausgeschaltet ist, selbst wenn der Zähler sofort wieder antwortet.
- Der Strom steigt nie.

Ist das Signal ausgeschaltet, gelten die üblichen Regeln. Eine vom Signal pausierte Ladung wartet zuerst die **Wartezeit vor Erhöhung des Stroms** (60 Sekunden) ab. Danach startet sie mit 6 A, bleibt mindestens noch einmal so lange dabei und wird dann schneller.

Ein `ON` gilt höchstens 15 Minuten, außer es wird erneut gesendet.

**Welche Verzögerung?** Lassen Sie 15 Sekunden. Beispiel mit einem Auto mit 7,4 kW:

| Auto spätestens auf 6 A, bei einer Verzögerung von | 15 Sekunden | 10 Sekunden |
|---|---|---|
| kein Zählerwert über der Grenze | nach 23 Sekunden | nach 18 Sekunden |
| ein Wert kommt verspätet, knapp über der Grenze | nach 38 Sekunden | nach 28 Sekunden |

Bei einem Vertrag mit 6 kVA, der schon voll ausgelastet ist, kann der Zähler nach etwa 24 Sekunden den Strom abschalten (berechnet). Dort bieten 10 Sekunden mehr Spielraum, dafür fällt das Laden einige Male auf 6 A, obwohl es nicht nötig gewesen wäre.

**Gleiche Grenze für beide.** Geben Sie Nova dieselbe **Leistungsgrenze** wie die, vor der das Signal warnt, meist also Ihren Vertrag. Ist Novas Grenze höher, kann die Überschreitung weitergehen, während das Auto mit 6 A lädt.

### Wenn Nova neu startet

Hat Nova das Laden pausiert, merkt sich Nova das und setzt das Laden von selbst fort, sobald Platz ist. Das gilt auch nach einem Stromausfall.

Ein Stromausfall hebt aber eine Pause auf, die Sie mit **Pause** gesetzt haben. Um die Wallbox angehalten zu lassen, wählen Sie den Modus **Aus**.

Manchmal ist Nova nicht sicher, die Ladung selbst pausiert zu haben. Dann erscheint `Pausiert. Drücken Sie „Fortsetzen“, um zu laden.`, und Nova wartet auf **Fortsetzen**. Das kann passieren, wenn Sie vor dem Neustart **Pause** gedrückt haben, nach zwei Neustarts kurz hintereinander oder nach einem fehlgeschlagenen Update.

### Wie schnell Nova reagiert

- **Verlangsamen**: sofort, beim nächsten Zählerwert. Wird ein einzelnes Gerät eingeschaltet, geschieht das innerhalb von etwa 15 bis 45 Sekunden, je nachdem, wie oft Ihr Zähler sendet. Mehrere Änderungen kurz hintereinander können bis zu etwa 2 Minuten dauern.
- **Beschleunigen**: etwa 60 bis 90 Sekunden, nachdem die Leistung frei geworden ist, manchmal länger.
- **Wieder starten nach einer Pause**: etwa 30 Sekunden, nachdem wieder Platz ist.

Damit der Zähler gut arbeitet, muss er in festem Abstand einen Wert senden, auch wenn sich nichts ändert, und jeder Wert muss Nova innerhalb von 10 Sekunden erreichen. Er darf keinen Mittelwert über mehrere Minuten senden.

### Wenn etwas nicht stimmt

Diese Meldungen erscheinen auf dem Bildschirm **Laden**. Für die anderen, etwa `Pausiert. Drücken Sie „Fortsetzen“, um zu laden.`, lesen Sie die [Bedienungsanleitung](user-guide.md#wenn-etwas-nicht-stimmt). Haben Sie **Mit 6 A laden** gewählt, können die Meldungen mit `Laden mit 6 A:` oder `Begrenzt auf 6 A:` beginnen.

| Was Sie sehen | Warum | Was zu tun ist |
|---|---|---|
| `Pausiert: der Zähler hat keinen aktuellen Wert gesendet. Lädt von selbst weiter.` | Der Zähler ist aus oder sendet zu selten | Prüfen Sie unter **Was Nova sieht**, wie alt jeder Wert ist. Kommt kein neuer Wert: Prüfen Sie den Zähler. Kommen die Werte langsam an: Erhöhen Sie **Zählerwert ist zu alt nach (Sekunden)** |
| `Pausiert: Nova wartet auf eine zweite Zählermessung. Lädt von selbst weiter.` | Nova wurde gerade neu gestartet, oder die Zählereinstellungen wurden gespeichert | Warten Sie bis zu eineinhalb Minuten |
| `Pausiert: Das Haus verbraucht zu viel. Lädt von selbst weiter.` | Ein Auto kann nicht unter 6 A laden | Schalten Sie etwas aus oder warten Sie |
| `Pausiert: das Signal Grenzüberschreitung. Lädt von selbst weiter.` oder `Laden mit 6 A: das Signal Grenzüberschreitung.` | Ihr Zähler oder Ihre Hausautomatisierung meldet, dass Ihre Vertragsgrenze überschritten ist | Schalten Sie etwas aus oder warten Sie. Bleibt es so, prüfen Sie den Wert von **Signal Grenzüberschreitung** unter **Messwerte** |
| Das Laden stoppt und startet oft neu | Was übrig bleibt, liegt nahe bei 6 A | Nutzen Sie weniger Geräte, während das Auto lädt |
| `Pausiert: ein Zählerwert ist nicht eingerichtet.` oder `kein Zählerwert eingerichtet` | Eine Grenze ist gesetzt, aber ihr Wert fehlt | Die Seite **Lastmanagement** sagt, welcher. Tragen Sie dessen Topic unter **Messwerte** ein oder leeren Sie diese Grenze |
| `Pausiert: der Zähler hat einen Wert gesendet, den Nova nicht lesen kann. Lädt von selbst weiter.` | Der Zähler sendete ein Wort wie „nicht verfügbar“ oder eine unmögliche Zahl | Prüfen Sie den Zähler in Ihrer Hausautomatisierung |
| Das Haus überschreitet die Grenze eine Zeit lang | Werte kommen verspätet an, oder die Spannung ist falsch | Siehe [Verspätete Werte](home-meter.md#verspätete-werte) und [Spannung](home-meter.md#spannung) |
| **MQTT-Einstellungen nicht lesbar** | Die gespeicherten Zählereinstellungen sind beschädigt | [Geben Sie sie erneut ein](home-meter.md#wenn-die-einstellungen-verloren-gegangen-sind) |
| `Pausiert: die Einstellungen des Lastmanagements sind verloren gegangen.` | Die gespeicherten Einstellungen sind beschädigt | Prüfen und speichern Sie **Maximaler Strom des Stromkreises**, füllen Sie dann **Lastmanagement** erneut aus und speichern Sie |
