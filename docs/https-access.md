# Nova over https

You do not need this to use Nova. At home, Nova works at its usual `http://` address.

With an `https://` address you can install Nova on your phone like an app, with its own icon and no browser bar. Nova does not provide https itself: you need a **reverse proxy**, a program on a home server, router or NAS that receives the https requests and passes them on to Nova.

The examples use the name `nova.example.org`. Use your own name instead.

## What you need

- A valid certificate for the name: the browser must show no warning.
- A name used only for Nova, with Nova at its root: `https://nova.example.org/` works, `https://example.org/nova/` does not.
- A proxy set up as described below.

**Think before you open it to the Internet.** Anyone who reaches Nova can start and stop a charge. If your proxy can be reached from the Internet, it must ask for a login of its own.

## Set up Nova

Do this from the usual `http://` address of your charger.

1. Open **Settings, Installer** and type the installer password.
2. Open **System settings**. In **Extra host names**, type the name only, for example `nova.example.org`.
3. Press **Save**, then restart Nova.

Only add names you control.

## Set up the proxy

This part is for whoever runs the proxy. It must:

- keep the `Host` and `Origin` headers as the browser sent them. Nova uses them to refuse other websites, so do not remove `Origin`;
- pass WebSocket connections on: the live values use one;
- accept requests of at least 2 MB, for firmware updates;
- if it asks for a login, use a **login page**. A password window made by the browser (HTTP Basic) does not work, because Nova's installer session needs the same header;
- not pass cookies on to Nova. Nova does not use them, and has room for only about 300 bytes of them beside its largest save;
- ask for a login if it can be reached from the Internet.

An example for nginx, to adapt: your name, your certificate files and the address of your charger. It has **no login**: add yours before you open it to the Internet.

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name nova.example.org;

    ssl_certificate     /etc/nginx/certs/nova.example.org.pem;
    ssl_certificate_key /etc/nginx/certs/nova.example.org.key;

    # Firmware updates are larger than the 1 MB that nginx allows by default.
    client_max_body_size 2m;

    location / {
        proxy_pass http://192.168.1.50;    # the address of your charger
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Cookie "";
    }
}
```

## Install Nova on your phone

Open your `https://` address first.

**Android, with Chrome** (not in an incognito tab):

1. Open **Settings** in Nova.
2. Press **Install on my phone**, then confirm.

No button? Open Chrome's menu and choose **Add to Home screen**, then **Install**. The button also stays away when Nova is already installed.

To build the app, Chrome sends the address of the page to Google.

**iPhone or iPad, with Safari:**

1. Tap the **Share** button.
2. Tap **Add to Home Screen**.

If you added Nova to your home screen before, over `http://` or with an older Nova, remove that icon and install again: an old shortcut does not change by itself.

## When something looks wrong

| What you see | Why | What to do |
|---|---|---|
| Only a short error with `origin_rejected` instead of the page | Nova does not know the name, or the proxy changes `Host` | Add the name in **Extra host names** and restart Nova. Check that the proxy keeps `Host` |
| **No connection to the charger**, **The charger refused the live connection** or **Outcome unknown**, with **Reload the page** | Your login on the proxy may have expired, or the charger is off | Press **Reload the page**. Log in if asked. An error page means the proxy cannot reach the charger |
| The page opens but never shows live values | The proxy does not pass WebSocket on | Check the `Upgrade` and `Connection` lines |
| A firmware update stays at 100% for up to a minute | The proxy receives the whole file first, then passes it on | Wait: the page comes back by itself |
| A firmware update fails with `Connection reset or unexpected reply` | The proxy refuses large requests | Allow at least 2 MB, or update from the `http://` address |
| Some saves fail, or the page shows only `Unexpected EOF while reading request` | The login cookie is passed on to Nova and takes too much room | Remove cookies in the proxy (`proxy_set_header Cookie "";`) |
| The browser asks for a password again and again in the installer pages | The proxy uses a browser password window | Use a login page instead |
