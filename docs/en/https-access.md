[Français](../fr/https-access.md) · [All guides](README.md)

# Add Nova to your phone

For quick access, [open Nova](user-guide.md#find-your-charger-again) and bookmark the page.

To install the app with its own icon, you need an **https://** address. If your address starts with **http://**, keep using your bookmark or ask whoever manages your network to [set up HTTPS](#what-you-need).

## Install Nova on your phone

Open your `https://` address first.

**Android, with Chrome** (not in an incognito tab):

1. Open **Settings** in Nova.
2. Press **Install on my phone**, then confirm.

No button? Open Chrome's menu and choose **Add to Home screen**, then **Install**. The button also stays away when Nova is already installed. To build the app, Chrome sends the address of the page to Google.

**iPhone or iPad, with Safari**

1. Tap the **Share** button.
2. Tap **Add to Home Screen**.

If you had added Nova to your home screen before, over `http://`, remove that icon and install again.

---

## Set up HTTPS on your network

Nova uses HTTP. To provide an HTTPS address, run a **reverse proxy** on a server or router to forward requests to Nova. Replace `nova.example.org` with your own domain name in the examples.

### What you need

- A valid certificate for the name: the browser must show no warning.
- A name used only for Nova: `https://nova.example.org/` works, `https://example.org/nova/` does not.

**Think before you open it to the Internet.** Anyone who reaches Nova can start and stop a charge, and use every page that does [not ask for the password](installation.md#choose-which-pages-ask-for-the-password): with **Firmware** open, they can take over the charger. A proxy open to the Internet must ask for its own login.

### Set up Nova

Do this from the usual `http://` address of your charger.

1. Open **Settings** > **Network** and unlock with the installer password.
2. In **Extra host names**, type the name only, for example `nova.example.org`.
3. Press **Save**, then **Restart Nova**.

Only add names you control.

### Set up the proxy

For whoever runs the proxy. It must:

- keep the `Host` and `Origin` headers as the browser sent them: Nova uses them to refuse other websites;
- add no CORS headers (`Access-Control-…`) and not answer `OPTIONS` requests itself: pass them to Nova. Otherwise another website could change an open page from your browser;
- pass WebSocket connections on, for the live values;
- accept requests of at least 2 MB, for firmware updates;
- if it asks for a login, use a **login page**, not the browser's password window (HTTP Basic);
- not pass cookies on to Nova, which has very little room for them;
- ask for a login if it can be reached from the Internet.

An nginx example to adapt: name, certificate files and address of your charger. It has **no login**: add yours before you open it to the Internet.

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

#### When something looks wrong

| What you see | Why | What to do |
|---|---|---|
| Only an error with `origin_rejected` | Nova does not know the name, or the proxy changes `Host` | Add the name in **Extra host names** and restart. Check the proxy keeps `Host` |
| **No connection to the charger**, **The charger refused the live connection** or **Outcome unknown**, with **Reload the page** | Your proxy login may have expired, or the charger is off | Press **Reload the page** and log in. An error page means the proxy cannot reach the charger |
| The page opens but never shows live values | The proxy does not pass WebSocket on | Check the `Upgrade` and `Connection` lines |
| A firmware update stays at 100% for up to a minute | The proxy receives the whole file first | Wait |
| A firmware update fails with `Connection reset or unexpected reply` | The proxy refuses large requests | Allow at least 2 MB, or update from the `http://` address |
| Some saves fail, or the page shows `Unexpected EOF while reading request` | The login cookie reaches Nova | Remove cookies in the proxy (`proxy_set_header Cookie "";`) |
| The browser asks for a password again and again | The proxy uses the browser's password window | Use a login page |
