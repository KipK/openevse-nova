# HTTP token

A secret that lets a meter or a home automation **send values** to the charger, and nothing else.

- There is one token for all senders. It does not expire.
- It is shown only once: copy it at once.
- Replacing or revoking it stops the old one at once.

HTTP is not encrypted: someone on your local network can read the token or send false values. Use it only on a network you trust.

[Full guide](../../en/home-meter.md#the-token)
