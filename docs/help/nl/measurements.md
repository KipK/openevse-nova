# Metingen

Kies voor elke waarde een **Bron**:

- **MQTT**: verbind Nova eerst met de broker, en vul daarna de naam van het bericht in, het **topic** genoemd, bijvoorbeeld nova/meter/grid_power.
- **HTTP**: je verzender geeft de waarde aan Nova. Maak eerst een token aan bij **Toegang**.

Voor een vermogenslimiet stel je **Netvermogen** in. Voor een stroomlimiet stel je elke gebruikte fase in. Laat de andere uitgeschakeld.

Nadat je op **Opslaan** hebt getikt, wacht Nova op verse meetwaarden. De belastingbeperking kan het laden in de tussentijd pauzeren of beperken tot 6 A.

[Volledige handleiding](../../nl/home-meter.md#metingen-kiezen)
