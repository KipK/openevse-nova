# OpenEVSE Nova HTTP and WebSocket API

**[Browse the API in Redoc](https://redocly.github.io/redoc/?nocors&url=https://raw.githubusercontent.com/KipK/openevse-nova/main/api/openapi.yaml)** · [OpenAPI 3.1 file](openapi.yaml) · [MQTT topics](mqtt.md)

In Redoc, open **state** → **Read the canonical charger state** to see the response schema
and example readings. Use the search box to find a route or field.

Prefer **Scalar**? Download [scalar.html](scalar.html) with GitHub’s **Download raw file**
button and open it in your browser. Select a route to see code samples in curl, Python and
other languages.

The Redoc link and the downloaded Scalar page load the public contract from `main` over
the internet. You can browse them without a charger. To view another revision in Scalar,
[preview a local checkout](#preview-a-local-change).

## Read your charger

On the same network as the charger, replace the example hostname with the name or IPv4
address you use to open Nova. These two requests need no password.

```sh
nova=http://nova-a1b2c3.local
curl -sS "$nova/api/v1/info"
curl -sS "$nova/api/v1/state"
```

Check `api_version` in the first response. In the second, compare the current the charger
allows with the current the car draws. The `StateCharging` example shows these fields.

| Field | Example | Meaning |
| --- | --- | --- |
| `status.kind` | `charging` | The car is charging. |
| `limits.permitted_ma` | `16000` | The charger allows 16 A. |
| `measurements.current_ma.value` | `15800` | The car draws 15.8 A. |
| `measurements.current_ma.age_ms` | `1200` | The reading is 1.2 seconds old. |

For live updates, use the WebSocket at `/api/v1/events`. The **events** section describes
the messages. For writes, check the operation’s access requirements and error responses.
After a `504`, read the state again before deciding whether to repeat a command.

## Preview a local change

From the repository root, run the following command and open
[Scalar on localhost](http://127.0.0.1:8000/scalar.html). This serves the local
`api/openapi.yaml` and loads the Scalar viewer from jsDelivr.

```sh
python3 -m http.server 8000 --bind 127.0.0.1 --directory api
```
