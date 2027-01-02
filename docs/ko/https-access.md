[English](../en/https-access.md) · [모든 안내서](README.md)

# Nova를 휴대폰에 추가하기

빠르게 열려면 [Nova를 열고](user-guide.md#find-your-charger-again) 페이지를 즐겨찾기에 추가하세요.

자체 아이콘으로 앱을 설치하려면 **https://** 주소가 필요해요. 주소가 **http://** 형태로 시작한다면 즐겨찾기를 계속 쓰거나, 네트워크를 관리하는 분에게 [HTTPS를 설정](#필요한-것)해 달라고 하세요.

## 휴대폰에 Nova 설치하기

먼저 `https://` 주소를 여세요.

**Android, Chrome 사용** (시크릿 탭이 아닌 곳에서):

1. Nova에서 **설정**을 여세요.
2. **휴대폰에 설치**를 누른 다음 확인하세요.

버튼이 없나요? Chrome 메뉴를 열고 **홈 화면에 추가**를 고른 다음 **설치**를 고르세요. Nova가 이미 설치되어 있으면 이 버튼도 나타나지 않아요. 앱을 만들기 위해 Chrome은 페이지 주소를 Google에 보내요.

**iPhone 또는 iPad, Safari 사용**

1. **공유** 버튼을 누르세요.
2. **홈 화면에 추가**를 누르세요.

전에 `http://` 주소로 Nova를 휴대폰 홈 화면에 추가했다면, 그 아이콘을 지우고 다시 설치하세요.

---

## 네트워크에서 HTTPS 설정하기

Nova는 HTTP를 써요. HTTPS 주소를 제공하려면 서버나 공유기에서 **역방향 프록시**를 실행해 요청을 Nova로 전달하세요. 예시에서 `nova.example.org`는 자신의 도메인 이름으로 바꾸세요.

### 필요한 것

- 그 이름에 대한 유효한 인증서. 브라우저가 경고를 보이면 안 돼요.
- Nova만 쓰는 이름: `https://nova.example.org/`는 되지만 `https://example.org/nova/`는 안 돼요.

**인터넷에 열기 전에 먼저 생각하세요.** Nova에 닿을 수 있는 누구나 충전을 시작하고 멈출 수 있고, [비밀번호를 요구하지 않는](installation.md#어떤-페이지가-비밀번호를-묻는지-고르기) 모든 페이지를 쓸 수 있어요. **펌웨어** 페이지가 열려 있다면 충전기를 장악할 수도 있어요. 인터넷에 열린 프록시는 자체 로그인을 요구해야 해요.

### Nova 설정하기

충전기의 평소 `http://` 주소에서 하세요.

1. **설정** > **네트워크**를 열고 설치자 비밀번호로 잠금을 해제하세요.
2. **추가 호스트 이름**에 이름만 입력하세요. 예: `nova.example.org`.
3. **저장**을 누른 다음 **Nova 재시작**을 누르세요.

직접 관리하는 이름만 추가하세요.

### 프록시 설정하기

프록시를 운영하는 분을 위한 내용이에요. 프록시는 다음을 지켜야 해요.

- 브라우저가 보낸 그대로 `Host`와 `Origin` 헤더를 유지하세요. Nova는 이 헤더로 다른 웹사이트를 거부해요.
- CORS 헤더(`Access-Control-…`)를 추가하지 말고, `OPTIONS` 요청에 직접 답하지 마세요. Nova에 전달하세요. 그렇지 않으면 다른 웹사이트가 브라우저에서 열린 페이지를 바꿀 수 있어요.
- 실시간 값을 위해 WebSocket 연결을 그대로 전달하세요.
- 펌웨어 업데이트를 위해 최소 2 MB 이상의 요청을 받으세요.
- 로그인을 쓴다면 브라우저의 비밀번호 창(HTTP Basic)이 아니라 **로그인 페이지**를 쓰세요.
- 쿠키를 Nova에 전달하지 마세요. Nova는 쿠키를 담을 공간이 거의 없어요.
- 인터넷에서 접근할 수 있다면 로그인을 요구하세요.

수정해서 쓸 nginx 예시예요. 이름, 인증서 파일, 충전기 주소를 바꾸세요. **로그인이 없어요**. 인터넷에 열기 전에 로그인을 추가하세요.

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

#### 문제가 있어 보일 때

| 보이는 것 | 이유 | 할 일 |
|---|---|---|
| `origin_rejected`가 나오는 오류만 보여요 | Nova가 이 이름을 모르거나, 프록시가 `Host`를 바꿔요 | **추가 호스트 이름**에 이름을 추가하고 재시작하세요. 프록시가 `Host`를 유지하는지 확인하세요 |
| **충전기와 연결이 끊어졌어요**, **충전기가 실시간 연결을 거부했어요** 또는 **결과를 알 수 없어요**, 그리고 **페이지 새로고침** | 프록시 로그인이 만료됐거나 충전기가 꺼져 있을 수 있어요 | **페이지 새로고침**을 누르고 로그인하세요. 오류 페이지가 나오면 프록시가 충전기에 닿지 못하는 거예요 |
| 페이지는 열리지만 실시간 값이 전혀 나오지 않아요 | 프록시가 WebSocket을 전달하지 않아요 | `Upgrade`와 `Connection` 줄을 확인하세요 |
| 펌웨어 업데이트가 최대 1분 동안 100%에 머물러요 | 프록시가 파일 전체를 먼저 받아요 | 기다리세요 |
| 펌웨어 업데이트가 `Connection reset or unexpected reply`로 실패해요 | 프록시가 큰 요청을 거부해요 | 최소 2 MB를 허용하거나 `http://` 주소에서 업데이트하세요 |
| 일부 저장이 실패하거나 페이지에 `Unexpected EOF while reading request`가 나와요 | 로그인 쿠키가 Nova에 전달돼요 | 프록시에서 쿠키를 제거하세요(`proxy_set_header Cookie "";`) |
| 브라우저가 비밀번호를 계속 다시 물어요 | 프록시가 브라우저의 비밀번호 창을 써요 | 로그인 페이지를 쓰세요 |
