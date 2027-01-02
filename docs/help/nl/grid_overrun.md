# Signaal limiet overschreden

Optioneel. Je meter of domotica zegt **ON** als je afgesproken vermogen wordt overschreden, anders **OFF**. Het signaal kan de stroom alleen verlagen.

Komt er binnen de wachttijd geen meterwaarde boven de limiet, gaat het laden naar 6 A. Een auto van 7,4 kW staat dan na hooguit 23 seconden op 6 A, of na 38 seconden bij een late waarde. Houd 15 seconden aan. Met 10 heb je meer marge op 6 kVA (18 en 28 seconden).

Op 6 A pauzeert het signaal het laden alleen zonder recente meterwaarden, en daarna tot het uitgaat, ook als de meter meteen weer waarden stuurt.

Gebruik dezelfde limiet voor het signaal en in Nova.

Stuur het signaal bij elk meterbericht, zowel aan als uit, en nooit met een timer die de laatste status herhaalt. Een ON die niet opnieuw wordt verstuurd, blijft hooguit 15 minuten gelden.

[Volledige handleiding](../../nl/load-shedding.md#het-signaal-limiet-overschreden)
