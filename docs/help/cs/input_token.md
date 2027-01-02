# Token HTTP

Tajný klíč, který dovolí elektroměru nebo domácí automatizaci **posílat hodnoty** do nabíjecí stanice, a nic jiného.

- Existuje jeden token pro všechny odesílatele. Nevyprší.
- Zobrazí se jen jednou: hned si ho zkopírujte.
- Jeho výměnou nebo zrušením přestane starý token okamžitě platit.

HTTP není šifrované: někdo ve vaší místní síti může token přečíst nebo posílat nepravdivé hodnoty. Používejte ho jen v síti, které důvěřujete.

[Celý návod](../../cs/home-meter.md#token)
