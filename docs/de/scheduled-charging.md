[English](../en/scheduled-charging.md) · [Alle Anleitungen](README.md)

# Zu günstigen Nachttarifen laden

Richten Sie bis zu sechs Zeitfenster ein, ganz ohne Passwort.

## Günstige Nachtstunden

1. Öffnen Sie **Einstellungen** > **Zeitplan** und setzen Sie den Haken bei **Laden nach Zeitplan**.
2. Wählen Sie die Tage, an denen das Laden beginnen soll. Für die Nacht von Freitag auf Samstag wählen Sie Freitag, stellen **Beginn** auf 22:00 und **Ende** auf 06:00.
3. Prüfen Sie **Zeitzone**, tippen Sie auf **Speichern** und kontrollieren Sie die angezeigte Uhrzeit der Wallbox.
4. Wählen Sie auf dem Bildschirm **Laden** den Modus **Zeitplan**.

![Die Seite Zeitplan: jede Nacht von 22:00 bis 06:00, mit zufälligem Start und einem Ziel von 20 kWh](../images/en/schedule.png)

Stecken Sie das Auto ein, wann Sie möchten. Der Bildschirm zeigt den nächsten Startzeitpunkt. Das Laden beginnt innerhalb einer Minute nach der angezeigten Zeit und endet am Ende des Zeitfensters. Ist die Endzeit gleich der Startzeit oder früher, endet das Zeitfenster am nächsten Tag.

## Nicht alle zur selben Minute

**Zufälliger Start (Min.)** verschiebt den Start jedes Zeitfensters um einige zufällig gewählte Minuten. So starten nicht alle Wallboxen gleichzeitig, wenn der günstige Tarif beginnt. Geben Sie die längste Verzögerung ein, bis 60, dann drücken Sie **Speichern**. 0 schaltet sie aus.

Beispiel: Bei 30 und einem Zeitfenster ab 22:00 kann das Laden in einer Nacht um 22:17 und in der nächsten um 22:04 beginnen. Der Bildschirm **Laden** zeigt die tatsächliche Zeit. **Boost** startet weiterhin sofort.

Das Zeitfenster endet unverändert zur selben Zeit. Bei einem kurzen Zeitfenster bleibt dann weniger Zeit, und ein Ziel wird unter Umständen nicht erreicht.

## Tagsüber Sonne, nachts Nachladen

Wenn das [Solarladen](solar-charging.md) aktiviert ist, setzen Sie den Haken bei **Mit Sonne außerhalb der Zeitfenster laden**. Lassen Sie **Zeitplan** auf dem Bildschirm **Laden** gewählt.

## Wichtige Begriffe

**Am Ziel stoppen** begrenzt die Energie, die in den Zeitfenstern geliefert wird. Bei einem Ziel von 20 kWh kann der Zeitplan noch 12 kWh hinzufügen, wenn das Auto seit dem Einstecken bereits 8 kWh erhalten hat.

Das Ziel bleibt für künftige Ladungen eingestellt. Solar und Boost zählen zur Gesamtmenge mit. Das Solarladen kann über das Ziel hinaus weiterlaufen, ebenso **Normal** und **Boost**.

Um nur diese Ladung zu begrenzen, verwenden Sie [**Diese Ladung**](user-guide.md#diese-ladung-nach-zeit-oder-energie-beenden).

## Ich brauche das Auto jetzt

Tippen Sie im Modus **Solar** oder **Zeitplan** auf **Boost**, wählen Sie eine Dauer (standardmäßig 2 Stunden) oder **Bis zum Ausstecken** und tippen Sie dann auf **Start**.

Boost beachtet die Strombegrenzung und das Lastmanagement. Er kann eine Pause aufheben und eine bereits erreichte Grenze für diese Ladung löschen. **Boost beenden** kehrt zum vorherigen Modus zurück, ohne die Pause wiederherzustellen. Ein Stromausfall beendet Boost.

## Uhrzeit und Zeitzone

Nach einem Stromausfall wartet das Laden nach Zeitplan, bis die Uhr über das Internet oder den auf der Seite **Netzwerk** eingestellten lokalen Zeitserver synchronisiert ist. Solar und Boost funktionieren weiterhin. Ist die angezeigte Uhrzeit falsch, korrigieren Sie die Zeitzone und speichern Sie.

[Zeitplan nach einem Stromausfall](troubleshooting.md#zeitplan-nach-einem-stromausfall)
