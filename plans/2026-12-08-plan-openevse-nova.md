# Plan OpenEVSE Nova — 2026-12-08

Références :
- Spec d'architecture v0.2 : `.local/docs/openevse-rust-architecture-spec.md` (§21 = décisions récentes)
- Addendum émulation / tests d'intégration : `.local/docs/openevse-nova-emulation-testing-addendum.md`
- Audit M0 (faits, avec preuves) : `.local/docs/audit-m0-existing-firmware.md`

Légende : ☐ à faire · ❓ décision requise de ta part

---

## 0. Décisions (mises à jour avec tes réponses)

| # | Question | Statut |
|---|---|---|
| D1 | Matériel | ✅ Cartes de test : `openevse_wifi_v1` **4 Mo** et **16 Mo** (ESP32 classique, LCD 16x2 piloté en RAPI, **pas de TFT**). Il y a aussi un contrôleur de banc, une borne de spare pour le live, et l'EmonEVSE de prod (v8.2 `.T2`, PP), **jamais utilisée pour le dev**. Le 4 Mo devient une **cible obligatoire**, ce qui rend la taille d'image critique. Le TFT est reporté. |
| D2 | Firmwares | ✅ WiFi : master upstream. Contrôleur : v8, passage en v9 prévu. Nova supporte **v8.2 et v9.0**. |
| D3 | Licence | ✅ GPL-3.0 |
| D4 | Source compteur | ✅ HA (API) et MQTT, au choix |
| D5 | Perte de communication | ✅ **Limitation à 6 A** via le heartbeat contrôleur (`$SY 30 6`, intervalle réglable par l'installateur), plus watchdog ESP32, boot lock et alerte. Pas de dead-man `$S3`. Pendant la coupure, le délestage n'est pas actif : 6 A est le seul garde-fou. |
| D6 | Nom « OpenEVSE » | Prévenir les mainteneurs avant toute publication |

⚠️ Passage v9 de l'EmonEVSE de prod : il n'existe pas d'env EmonEVSE en v9. Il faut donc :
- activer `$FF P 1` (PP) ;
- fixer le max matériel avec `$SC 32 M` ;
- envoyer `$SV 230000` ;
- vérifier la compatibilité EEPROM v8 → v9.

À tester d'abord sur le contrôleur de banc (audit §3.6c).

Outillage : OpenSpec (`openspec/`) pour tout le travail fonctionnel, et un harness Claude (`CLAUDE.md`, `.claude/agents`, `.claude/skills`). Les jalons ci-dessous deviennent des *changes* OpenSpec.

## M0 — Fondations et preuves techniques (≈ 2–3 semaines)

Objectif : lever les risques techniques avant d'écrire du fonctionnel.

1. ☐ **Workspace Cargo** `openevse-nova/` : `crates/evse-core`, `crates/rapi`, `firmware/esp32` (ne créer les autres crates qu'au besoin).
2. ☐ **Toolchain épinglée** (espup, version de rustc Xtensa) et `rust-toolchain.toml`. La CI GitHub Actions construit pour ESP32 (cible réelle) et pour S3 (cible de l'émulateur).
3. ☐ **Spike runtime : no_std (esp-hal + Embassy, candidat préféré) ou ESP-IDF std (repli).** On construit la même image minimale dans les deux variantes sur la carte 4 Mo, puis on compare taille, RAM, robustesse Wi-Fi (reconnexion, AP de provisioning) et rollback OTA. Contenu de l'image minimale : Wi-Fi STA/AP, serveur HTTP « hello », WebSocket, client MQTT, UART1.
   - Mesurer la taille de l'image (avec et sans TLS) par rapport à 1,875 Mo (slot 4 Mo) et 6,25 Mo (slot 16 Mo).
   - **Go/no-go sur le support 4 Mo dual-OTA.**
4. ☐ **Preuve de la chaîne d'émulation** (addendum §6) :
   - l'image tourne dans esp-emu (S3) et répond en HTTP via `hostfwd` ;
   - `tools/nova-rapi-relay` relie l'UART1 au port 8023 d'OpenEVSE_Emulator ;
   - un aller-retour `$GV`/`$GS` fonctionne ;
   - tentative sur ESP32 classique, résultat documenté.
5. ☐ **Codec RAPI `no_std`** (crate `rapi`) :
   - framing CR, checksum XOR, seq id ;
   - routage `OK`/`NK` vs `AT`/`AB`/`AN`/`WF` ;
   - limite de 31 caractères ;
   - parsing hex/décimal par commande ;
   - tests de propriété et fuzz.
6. ☐ **Golden frames** capturées sur un vrai contrôleur, pour chaque variante disponible : boot, `$AB`, branchement, charge, défauts.
7. ☐ **Partitions** : on garde les tables upstream **tant qu'elles ne nous limitent pas**, pour pouvoir changer de firmware par OTA (spec §21.7).
   - Nova doit démarrer avec le bootloader déjà présent.
   - Les images sont publiées sur GitHub Releases.
   - Nova est libre d'utiliser le NVS et la partition de fichiers (l'utilisateur reconfigure s'il revient à upstream).
   - Bonus pour plus tard : importer le Wi-Fi depuis upstream.

   Aller-retour à tester en L3 sur les cartes 4 Mo et 16 Mo.
8. ☐ Bench : vérifier sur le contrôleur de banc v8.2 puis v9 le heartbeat (passage à 6 A, ack et ré-application), le boot lock (`$SB`) et le plafond PP (L3).
9. ☐ Contribuer `$SB`/`$SV`/`$SY`-ack et les numéros de séquence à OpenEVSE_Emulator (BSD-3), ou les simuler dans le relay.

**Sortie M0** : image mesurée, chaîne émulée qui fonctionne, codec RAPI testé sur golden frames, décisions D1–D5 prises.

---

## M1 — Firmware minimal utile (≈ 4–6 semaines)

> **Runtime provisoire (2026-12-08)** : le banc est reporté, donc M1 avance en émulation (L2) sur **esp-hal + Embassy (no_std)**, en double cœur : réseau sur le cœur 0, liaison RAPI et boucle de contrôle sur le cœur 1. Les deux spikes passent les critères mesurables en L2 (taille 1,24 Mo < 1,4 Mo). Décision définitive (M0 tâche 6.2) après les mesures banc ; les crates de domaine restent indépendantes du runtime, donc un retour à ESP-IDF ne coûterait que la couche firmware.

> **Décisions propriétaire (2026-12-09, change `m1-firmware-integration`, Q1/QA/QB/QC/Q2/Q3)** :
> - **Q1** : mot de passe de l'AP par défaut `openevse` (comme upstream), modifiable par l'installateur (route `PUT /api/v1/installer/ap-password`, appliqué au redémarrage, effacé par la remise à zéro usine). Plus de mot de passe aléatoire par borne. Avertissement `ap_password_default` tant que le défaut est actif ; l'UI de première installation propose de le changer juste après la revendication. Risque résiduel (revue sécurité, tâche 0.4) : une personne à portée pendant la première installation peut revendiquer la borne avant le propriétaire ; le code affiché sur le LCD (M4) le ferme.
> - **QA** : l'installation par USB n'est pas obligatoire. La première installation par OTA depuis un firmware upstream (via son `/update`) est un chemin supporté : Nova formate le NVS upstream et revient joignable sur son AP avec `openevse`. Le change OTA séparé (Q2) devient un prérequis des installations hors banc (mises à jour et retour vers upstream). `nova-nvs` reste un outil de banc, L2 et récupération.
> - **QB** : passage upstream → Nova par Wi-Fi accepté ; l'import des réglages Wi-Fi upstream est souhaité si faisable, non obligatoire, et relève du change OTA.
> - **QC** : banc fait le 2026-12-09 (spike `fw-nostd` sur cartes 4 Mo et 16 Mo, RAPI réel sur la borne de test 16 Mo ; détails dans le design). Les correctifs (démarrage du cœur APP après OTA, révision de puce min v1.0, pile du cœur 0) passent dans `firmware/esp32` (tâche 1.6).
> - **Q2** : OTA dans un change séparé, juste après celui-ci.
> - **Q3** : TLS doit rester possible sur 4 Mo. Règle de budget : image avec TLS ≤ 1 474 560 o, donc image sans TLS ≤ 1 074 560 o (400 000 o réservés au TLS, mesuré +385 Ko sur le spike) ; cible de fin de M1 ≤ 900 000 o. Si un jalon déborde : d'abord l'UI sur la partition FS en 4 Mo, puis OCPP réservé au 16 Mo, enfin une décision propriétaire pour relever la borne (limite dure : le slot de 1 966 080 o).

1. ☐ **`rapi-manager`** : seul propriétaire de l'UART, une commande en vol, timeout d'environ 2 s avec retry.
   - Séquence de boot : `$SB`, `$SV`, heartbeat `$SY`, puis resync `$GV`/`$GS`/`$GE`/`$GC`.
   - Gestion de `$AB` : ré-application des réglages volatils.
   - Polling : `$GG` toutes les 1 s, `$GS` toutes les 5 s, `$GP` toutes les 30 s.
2. ☐ **`evse-core`** : état canonique, commandes typées acceptées ou refusées avec motif, événements, unités entières (mA, W, Wh).
3. ☐ **Résolveur de contraintes** : plafonds combinés par `min`, portes combinées par ET, raison de limitation exposée. Tests de propriété (spec §16.4).
4. ☐ Modes **Normal / Off** ; démarrage et pause via `$FE`/`$FS` (jamais `$FD` en usage courant).
   - **Décisions propriétaire (2026-12-08, change `m1-charge-control`)** : Q1 contrôleur trouvé en veille au démarrage de Nova → laissé en veille jusqu'à une reprise explicite (`Resume`) ; Q2 limite temporaire refusée sans horloge (SNTP à ajouter dans le change config/réseau) ; bouton : Nova le prend comme upstream (`$FF B 0`, appuis reçus en `$AN`), appui court = pause/reprise en Normal, ignoré en Off ; Q4 bouton inactif si Nova est planté (seul arrêt local : débrancher) → risque accepté ; délai de 60 s après chaque démarrage de Nova conservé aussi au retour du courant (option A, la charge reprend ~1 min après une coupure, protège le contacteur si le courant revient de façon instable).
5. ☐ **Limite utilisateur** permanente ou temporaire, modifiable pendant la charge : une baisse s'applique immédiatement, une hausse repasse par toutes les contraintes. Politique au reboot à décider : expiration en temps absolu, avec NTP requis.
6. ☐ **Config v1** : schéma versionné en NVS, séparation utilisateur / installateur, PIN haché (argon2 ou PBKDF2), écritures atomiques.
7. ☐ **API v1** (`/api/v1/state`, `/commands/*`, WebSocket `/api/v1/events` avec snapshot et numéro de séquence) et spec **OpenAPI** écrite *avant* le code.
   - **Décisions propriétaire (2026-12-08, changes `m1-config` / `m1-api-v1`)** : borne neuve sans charge tant que le max installateur n'est pas réglé ; horloge par SNTP seul en M1 ; accès utilisateur ouvert sur le LAN (PIN utilisateur optionnel peut-être plus tard) ; premier PIN installateur au premier venu sur une borne non configurée (code affiché sur le LCD gardé comme option pour M4).
   - **Décision propriétaire (2026-12-08, noms d'hôte, `m1-api-v1` D9 / `m1-config` D3)** : le nom donné par la box (`nova.lan`, `nova.fritz.box`, `nova.home`) était refusé en 403. Ajouts : (1) Nova lit le domaine du bail DHCP (option 15) et accepte `<hostname>.<domaine>`, en suivant le bail (renouvellement, changement, perte) ; un domaine à un seul label n'est accepté que s'il vaut `lan`, `home`, `internal`, `localdomain` ou `corp` (un serveur DHCP qui distribuerait `com` ne doit pas rendre `<hostname>.com` acceptable) ; (2) jusqu'à 4 noms supplémentaires exacts saisis par l'installateur (≤ 64 octets, pas d'IP, ni `localhost`, ni `.local`), stockés dans l'enregistrement système, appliqués au redémarrage. Origin accepte `http://` ou `https://` (reverse proxy TLS) sur les mêmes noms, WebSocket compris.
8. ☐ **Web UI v1** (Svelte 5, mobile-first, budget < 100 Ko gzip, FR et EN) : écran « Charge » uniquement (voir §UI).
   - **Décisions propriétaire (2026-12-08, UI)** :
     - UI légère pour tenir dans le flash : framework CSS léger seulement s'il se justifie, sinon CSS maison, bien organisé (tokens, composants).
     - Design moderne et agréable ; thème jour/nuit ; mobile-first, mais adapté au desktop.
     - Textes entièrement localisables par fichiers JSON (un par langue) ; aucun texte en dur dans les composants.
     - **Maquettes d'abord** : un agent UX propose des maquettes, validées par le propriétaire avant tout développement de l'UI.
     - Étape ultérieure (après le plan M1–M5) : charger une langue au choix depuis le dépôt GitHub, à la référence (commit) de la build, au lieu de compiler toutes les langues dans le firmware. Le format JSON et le chargeur de l'UI doivent le permettre dès la v1.
     - **Retour sur les maquettes v1 (2026-12-08)** :
       - Wi-Fi : étape avec scan des réseaux et choix du SSID dans la liste, plus saisie manuelle du SSID (réseau masqué).
       - Réglages découpés en rubriques (pas une seule page) : Wi-Fi/réseau, MQTT, Home Assistant, délestage, solaire, installateur, système, et une **zone développeur** (debug, heap, infos runtime). Les rubriques M2+ sont prévues dans la navigation dès la v1.
       - Penser **application** : la partie fonctionnelle (dashboard Charge) tient sur un écran fixe, sans scroll, en plein écran quand c'est utile. Réglages et historique peuvent défiler.
       - **Retour v2** : affiner la présentation desktop ; la page Charge manque de télémétrie (temps écoulé, temps restant, état de connexion du véhicule, SOC, délestage, solaire, etc.), **sur mobile comme sur desktop**. L'UI doit pouvoir accueillir ces données au fil des milestones sans casser l'écran fixe. Le contrôle de limite accueille aussi les limites de session (durée, SOC), voir M2-4 et M3-4.
     - **Stockage de l'UI (2026-12-09)** : l'UI est **embarquée dans l'image firmware**, pré-compressée (gzip) à la build et servie telle quelle (`Content-Encoding: gzip`). Une OTA met à jour UI et API ensemble, un rollback restaure la paire cohérente, aucune partition FS n'est nécessaire au boot. La partition FS (128 Ko en 4 Mo, 3,4 Mo en 16 Mo) sert aux données écrites : packs de langue téléchargés, historique (M2), journaux de la zone développeur. Coût : ≈ 60–80 Ko par slot OTA, à remesurer sur le vrai firmware (esp-radio en opt-level 3) contre la barre sans TLS de 1 074 560 o (décision Q3 du 2026-12-09). Option développeur/installateur : une UI présente sur la FS remplace celle de l'image (test sans reflasher). Repli si l'image 4 Mo déborde : UI sur la FS pour les cartes 4 Mo uniquement.
9. ☐ Scénarios L2 1 à 7 automatisés (addendum §4).
10. ☐ **Suites de la revue sécurité du codec M0** (2026-12-08) :
    - commandes installateur : remplacer la feature cargo `installer` par un type `InstallerCommand` encodable uniquement avec un jeton émis par le module d'authentification (la feature ne doit jamais être activée dans le firmware avant ça) ;
    - `$FF` écrit l'EEPROM à chaque appel : lire `$GE` d'abord, n'envoyer que sur changement explicite ;
    - après un `$SY 165`, renvoyer `$SC n V` immédiatement (ou préférer renvoyer `$SY <i> 6`, sans remontée au max EEPROM) ; → **proposé : `$SY <i> 6` puis `$SC n V`, jamais `$SY 165`** (change `m1-rapi-link-and-constraints`, design D7, à valider en L3) ;
    - chaque retry avec un nouveau seq id ; un `$AB` fait échouer la commande en vol ; un `$NK` nu tardif peut rejeter la commande suivante (sens sûr, mais attention aux retries de `$FF`).
    - **Décisions propriétaire (2026-12-08, design M1 Q1–Q3)** : contrôleur sans heartbeat fonctionnel → **charge bloquée** ; contrôle de sécurité ou boot lock désactivé côté contrôleur → **avertissement visible seulement** ; TTL de la consigne **10 s** (arrêt du cœur → 6 A en ≈ 40 s).

**Sortie M1** : sur une vraie carte, statut et limite de courant fiables ; la UI distingue courant demandé, plafond effectif et courant mesuré.

---

## M2 — Gestion d'énergie (≈ 4 semaines)

1. ☐ **Entrée de mesures** : un seul adaptateur pour l'API et MQTT, avec horodatage, source, validité et **fraîcheur suivie par source**.
2. ☐ **Délestage** :
   - réduction rapide, à confirmer en moins d'un cycle de 1 s ;
   - remontée progressive, avec marge ;
   - per-phase si le compteur fournit les phases ;
   - en cas de flux périmé : repli au minimum, ou pause selon la configuration.
3. ☐ **Divert solaire** :
   - nouvel algorithme : régulateur PI borné, hystérésis, réserve d'export, temporisations de démarrage et d'arrêt, prise en compte de la batterie si les données existent ;
   - **comparaison** avec l'algorithme upstream sur les 14 journées PV de `divert_sim/data` (utilisées comme données uniquement).
4. ☐ Mode **Scheduled** (plages horaires) et **Boost** (sémantique à figer : durée, et pas de contournement des contraintes dures).
   - **Limites de session (décision propriétaire 2026-12-08)** : arrêter une charge après une durée donnée (ex. 2 h), sans matériel en plus ; une seule limite de session active ; affichage de la progression et du temps restant ; état « limite atteinte ». Limite en énergie (kWh) à évaluer dans le même change.
5. ☐ `meter-feeder` pour les tests L2 ; scénarios 9 à 11.

**Sortie M2** : tests reproductibles sur surplus variable, surcharge, données périmées et transitions de mode.

---

## M3 — Home Assistant et MQTT (≈ 3–4 semaines)

1. ☐ **Intégration HA « Nova HA »** (Python, distribuée par HACS) :
   - découverte zeroconf `_openevse-nova._tcp` et config flow ;
   - un seul coordinator qui consomme le WebSocket v1 ;
   - entités limitées à celles de la spec §8.2 ;
   - actions `set_current_limit`, `boost`, `set_vehicle_data` ;
   - entités pour les mesures compteur poussées par HA (ou un blueprint).
2. ☐ **MQTT** :
   - topics et payloads figés (spec §9) ;
   - **discovery « device »** (`homeassistant/device/<id>/config`, HA ≥ 2024.11) ;
   - LWT ;
   - republication sur `homeassistant/status` ;
   - commandes non retenues et idempotentes.
3. ☐ **Mode combiné** sans entités dupliquées (discovery MQTT désactivée pour les entités déjà fournies par l'intégration).
4. ☐ **Données véhicule** génériques, avec TTL et effacement au débranchement. Affichage du SOC, du SOC cible et du temps restant.
   - **Limite de session au SOC (décision propriétaire 2026-12-08)** : arrêter la charge à un SOC cible (ex. 80 %) quand le SOC du véhicule est disponible et frais ; option désactivée avec sa raison sinon ; si la donnée devient périmée pendant la charge, comportement à définir (arrêt ou poursuite jusqu'à une borne de sécurité).

---

## M4 — UX matérielle et accès (≈ 4 semaines)

1. ☐ **RFID** : PN532 en I2C, et RC522 si D1 le requiert. Liste locale, mode libre ou obligatoire, politique en cas de lecteur en panne.
2. ☐ **LCD 16x2** via RAPI (`$FP` ≤ 16 caractères, effacement par morceaux de 6 caractères au plus).
3. ☐ ~~TFT~~ reporté : pas de matériel de test. Pour l'instant, seul le LCD 16x2 via RAPI est supporté.
4. ☐ **Boutons** : GPIO0 (AP et reset) et bouton façade selon le résultat de D2.
5. ☐ **Espace installateur** : déverrouillage par PIN, verrouillage après échecs, reset par action physique.
6. ☐ **Historique** des sessions : 50 sessions en ring buffer en flash, sans base de données temporelle.
7. ☐ **LED RGB de la carte WiFi** (demande du propriétaire, 2026-12-09). Sur `openevse_wifi_v1`, ce sont des NeoPixel (WS2812) dont la ligne de données est sur GPIO17.
   - **Comportement d'upstream à reprendre :**
     - la couleur suit l'état de l'EVSE (la couleur du LCD) ;
     - des effets indiquent l'état du Wi-Fi : point d'accès en attente, client connecté, connexion en cours ;
     - un test rouge, vert, bleu au démarrage ;
     - une luminosité réglable.
   - **En plus d'upstream :** la LED ne reste pas allumée en permanence. Elle s'éteint ou baisse après une période d'inactivité (délai et luminosité réglables), puis se rallume brièvement à chaque changement d'état, à un appui sur le bouton ou à une alerte. Un défaut reste visible.
   - **Minimum dès M1 :** Nova éteint les LED au démarrage. Les WS2812 gardent leur dernière couleur tant qu'elles sont alimentées, y compris celle laissée par upstream avant l'OTA.
   - **GPIO17 ne doit servir à rien d'autre sur le matériel.** Les images d'émulation et la variante de banc du spike avec la console sur UART0 y déplacent le RAPI : sur une vraie carte, elles envoient des trames RAPI aux LED. Les images de diagnostic pour le banc doivent utiliser une autre broche.

---

## M5 — Durcissement (≈ 3–4 semaines)

OTA signé avec rollback, revue de sécurité (auth API, CSRF/Origin, MQTT), tests longue durée (time-scale), CI HIL, documentation utilisateur et installateur, procédure de migration depuis upstream (et retour).

---

## M6 — Après la v1 : TLS, OCPP, TFT

Ces fonctions sont hors v1, mais nos choix ne doivent pas les bloquer (spec §21.6) :
1. ☐ **TLS client** pour MQTTS et OCPP `wss://` : mbedTLS (`esp-mbedtls`) ou `embedded-tls`. Mesuré dès le spike M0.
2. ☐ **OCPP 1.6J** en tant qu'*adaptateur* :
   - l'autorisation distante alimente le gate d'autorisation ;
   - les profils de charge deviennent un plafond de plus ;
   - pour les messages, partir de `ocpp_rs` ; la machine d'états charge-point est à écrire.
3. ☐ **TFT ILI9488** via `embedded-graphics` + `mipidsi` (≥ 0.10) ou Slint, sur les cartes 16 Mo. Il faut du matériel TFT pour tester.
4. ☐ TLS reste possible sur 4 Mo (décision propriétaire 2026-12-09) : 400 000 o réservés dans la borne de 1 474 560 o dès M1. Si la marge 4 Mo ne suffit plus, réserver OCPP (pas TLS) aux cartes 16 Mo.

## UI — revue critique de la maquette `ui.jpg`

La maquette fournie est un dashboard générique de wallbox (logo « MRS »). Elle a un beau rendu, mais **elle ne correspond pas au produit défini**.

**Ce qui ne va pas :**
1. **La voiture en illustration occupe un tiers de l'écran** sans porter aucune information. C'est l'inverse du principe de la spec (§11.4 : « avoid decorative dashboards »).
2. **Il manque les deux fonctions centrales** : le sélecteur de mode (Solaire / Normal / Programmé / Off) et le **curseur de limite de courant**, une fonction pourtant requise dès M1.
3. **On ne sait pas pourquoi la charge est limitée ou arrêtée.** C'est la question n°5 du dashboard.
4. **La carte Énergie affiche Phase 1/2/3 V/A**, des données que le matériel ne fournit pas : un seul tore, pas de voltmètre, pas de notion de phase côté contrôleur. Elles ne viendraient que d'un compteur externe. La maquette contient aussi des erreurs d'unités (« Energy 0.0 kW »).
5. **La rangée « Connectivities »** affiche cloud, Bluetooth, etc. : hors périmètre, et peu lisible en icônes seules.
6. **La navigation compte 7 entrées** (Device info, Connectivity, Users, Load balance…), ce qui est trop pour une borne « simple ». De plus, le load balancing est abandonné.
7. **La mise en page est un paysage desktop**, alors que l'usage réel se fait sur téléphone, dans le garage, souvent d'une main.
8. **« Admin's Car »** : le firmware ne connaît pas le véhicule. Il connaît au mieux un badge RFID et des données HA optionnelles.
9. **Le graphe horaire « Activities »** exige un stockage de séries temporelles, que nous avons écarté. En v1, l'historique se limite à une liste de sessions.
10. **Coût embarqué** : une police custom, des illustrations et une librairie de graphiques pèsent lourd par rapport au budget flash.

**À garder** : le thème sombre, l'état en grand et en couleur (vert = en charge), un bouton d'action primaire unique et contextuel, et une liste d'historique simple.

**Proposition (mobile-first, 3 onglets : Charge · Historique · Réglages) :**

```text
┌───────────────────────────────┐
│ OpenEVSE Nova        ● Wi-Fi  │
├───────────────────────────────┤
│  EN CHARGE                    │  ← état, en couleur
│  7,2 kW · 31 A                │  ← chiffres héros
│  Session 12,4 kWh · 1 h 42    │
│  ⓘ Limité par : délestage     │  ← raison, toujours visible si limité
│                               │
│  [      ⏸  Mettre en pause  ] │  ← action primaire contextuelle
├───────────────────────────────┤
│  Mode                         │
│  [☀ Solaire][⚡ Normal]        │
│  [🕒 Programmé][⏻ Off]         │  ← segmented control
├───────────────────────────────┤
│  Courant max        16 A      │
│  6 ───────●──────────── 32    │
│  ○ Permanent  ● 2 h ▾         │
│  Effectif 16 A · Mesuré 15,8 A│
├───────────────────────────────┤
│  Véhicule (via HA)  65 % → 80%│  ← masqué si pas de donnée
│  Solaire  +2,1 kW export      │  ← masqué si pas de compteur
└───────────────────────────────┘
Réglages = Utilisateur | 🔒 Installateur | Système/Diagnostic
```

☐ Action UI : passer de ce wireframe à des maquettes HTML (agent UX, jour/nuit, téléphone et desktop), à valider par le propriétaire avant M1-8.

---

## Risques principaux

| Risque | Impact | Mitigation |
|---|---|---|
| Taille d'image Rust std > 1,875 Mo | v1 4 Mo non supportée | Mesure en M0 ; cibler 16 Mo et utiliser le migrateur de partitions |
| esp-emu sur ESP32 classique (UART RX timeout non modélisé) | L2 limité à S3 | CI sur S3 ; ESP32 classique couvert par L1 et L3 |
| Fidélité d'OpenEVSE_Emulator | Parser faux sur matériel réel | Golden frames réelles ; relay en mode « strict » ; patchs upstream |
| Toolchain Xtensa (ICE et miscompile en 2026) | Bugs silencieux | Toolchain épinglée, tests HIL |
| esp-idf-svc maintenu par la communauté | Retard sur ESP-IDF | Domaine `no_std` portable vers esp-hal |
| Heartbeat qui ne coupe jamais la charge | Délestage non garanti si l'ESP32 meurt | Repli à 6 A par défaut ; documenter ce comportement ; réglage installateur |
| Bouton façade dépendant de la version contrôleur | Fonction absente | Vérification en D2 avant de concevoir les gestes |
