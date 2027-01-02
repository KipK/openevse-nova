[English](../en/https-access.md) · [所有指南](README.md)

# 把 Nova 添加到手机

为了快速访问，[打开 Nova](user-guide.md#find-your-charger-again)，并把该页面加入书签。

要以独立图标安装应用，需要 **https://** 地址。如果地址以 **http://** 开头，请继续使用书签，或请负责网络的人[设置 HTTPS](#需要准备)。

## 在手机上安装 Nova

先打开 `https://` 地址。

**Android，使用 Chrome**（不要在无痕标签页中）：

1. 在 Nova 中打开 **设置**。
2. 点按 **安装到手机**，然后确认。

没有该按钮？打开 Chrome 菜单，选择 **添加到主屏幕**，然后选择 **安装**。Nova 已安装时，该按钮也不会出现。为了生成应用，Chrome 会把页面地址发送给 Google。

**iPhone 或 iPad，使用 Safari**

1. 点按 **分享** 按钮。
2. 点按 **添加到主屏幕**。

若以前通过 `http://` 把 Nova 添加到了主屏幕，请删除该图标，然后重新安装。

---

## 在网络上设置 HTTPS

Nova 使用 HTTP。要提供 HTTPS 地址，请在服务器或路由器上运行**反向代理**，把请求转发给 Nova。示例中的 `nova.example.org` 请替换为自己的域名。

### 需要准备

- 该名称的有效证书：浏览器不得显示任何警告。
- 仅供 Nova 使用的名称：`https://nova.example.org/` 可以，`https://example.org/nova/` 不行。

**在向互联网开放之前请三思。** 任何能访问 Nova 的人都可以开始和停止充电，并使用每个[无需密码](installation.md#选择哪些页面需要密码)的页面：若 **固件** 页面无需密码，他们就能控制充电桩。向互联网开放的代理必须要求自身登录。

### 设置 Nova

请从充电桩平时使用的 `http://` 地址进行以下操作。

1. 打开 **设置** > **网络**，并用安装人员密码解锁。
2. 在 **额外的主机名** 中，只输入名称，例如 `nova.example.org`。
3. 点按 **保存**，然后点按 **重启 Nova**。

只添加自己能控制的名称。

### 设置代理

面向负责运行代理的人。代理必须：

- 保持浏览器发送的 `Host` 和 `Origin` 标头不变：Nova 借助它们拒绝其他网站；
- 不添加 CORS 标头（`Access-Control-…`），也不自行回应 `OPTIONS` 请求，而是转交给 Nova。否则，其他网站可能通过浏览器更改无需密码的页面上的设置；
- 转发 WebSocket 连接，以获取实时数值；
- 接受至少 2 MB 的请求，以便进行固件更新；
- 若要求登录，请使用**登录页面**，而不是浏览器的密码窗口（HTTP Basic）；
- 不要把 Cookie 转发给 Nova，因为 Nova 的可用空间非常有限；
- 若代理可从互联网访问，则必须要求登录。

下面是 nginx 示例，需要根据以下内容修改：名称、证书文件和充电桩地址。它**没有登录功能**：在向互联网开放之前，请添加登录。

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

#### 出现问题时

| 看到的内容 | 原因 | 操作 |
|---|---|---|
| 仅有包含 `origin_rejected` 的错误 | Nova 不识别该名称，或代理修改了 `Host` | 在 **额外的主机名** 中添加该名称并重启。检查代理是否保留了 `Host` |
| **与充电桩断开连接**、**充电桩拒绝了实时连接** 或 **结果未知**，并显示 **重新加载页面** | 代理的登录可能已过期，或充电桩已关闭 | 点按 **重新加载页面** 并登录。若出现错误页面，说明代理无法连接充电桩 |
| 页面能打开，但从不显示实时数值 | 代理没有转发 WebSocket | 检查 `Upgrade` 和 `Connection` 两行 |
| 固件更新停在 100% 长达一分钟 | 代理先接收整个文件 | 等待 |
| 固件更新失败，显示 `Connection reset or unexpected reply` | 代理拒绝大型请求 | 允许至少 2 MB，或改从 `http://` 地址更新 |
| 部分保存失败，或页面显示 `Unexpected EOF while reading request` | 登录 Cookie 被转发给了 Nova | 在代理中删除 Cookie（`proxy_set_header Cookie "";`） |
| 浏览器反复要求输入密码 | 代理使用了浏览器的密码窗口 | 改用登录页面 |
