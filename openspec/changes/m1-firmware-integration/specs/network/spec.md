# Spec Delta

## Purpose

Defines how Nova joins the owner's network and how it can be reached for first setup: the Wi-Fi station from stored settings, the WPA2 provisioning access point (default password until the installer sets one), the names Nova announces and learns over DHCP and mDNS, and the SNTP transport that feeds the wall clock.

## ADDED Requirements

### Requirement: Station uses the stored Wi-Fi settings
Nova SHALL join the Wi-Fi network named in the stored `system` record with its stored passphrase, and SHALL retry after any disconnect with a backoff of at most 10 s between attempts, except while a client is associated to the provisioning access point, when it SHALL retry at most once per 60 s. Changed Wi-Fi settings SHALL take effect at the next restart.

#### Scenario: Access point reboots
- **WHEN** the owner's access point reboots while Nova is connected
- **THEN** Nova reconnects once the access point is back, without a restart, and charging is unaffected meanwhile

#### Scenario: Setup client on the provisioning access point
- **WHEN** a client is associated to the provisioning access point and the stored network is still unreachable
- **THEN** the station retries at most once per 60 s and the client stays associated

### Requirement: Provisioning access point starts when the station cannot
Nova SHALL start a provisioning access point immediately when no SSID is stored, and after 60 s without a station connection otherwise, keeping the station retries running. The access point SHALL stop when the station connects.

#### Scenario: Owner's network gone
- **WHEN** a configured unit has had no station connection for 60 s
- **THEN** the provisioning access point comes up with the access-point password in force, and stops once the station connects again

### Requirement: Provisioning access point is never open
The access point SHALL use WPA2 with the access-point password in force, and SHALL never show that password in the log ring or in any HTTP response.

#### Scenario: Password stays private
- **WHEN** any HTTP route is read on a unit whose provisioning access point is up
- **THEN** no response contains the access-point password

### Requirement: The access-point password defaults to openevse and is changeable
The access-point password SHALL be the one stored by the installer, 8 to 63 printable ASCII characters, applied at the next restart, or `openevse` when none is stored or the stored one is unreadable. A factory reset SHALL restore the default. While the default is in force, the state SHALL carry the warning "ap_password_default".

#### Scenario: Fresh unit
- **WHEN** a unit with no stored access-point password and no stored SSID starts
- **THEN** a WPA2 access point named after the hostname comes up within 10 s with the password `openevse`, and the state carries the warning "ap_password_default"

#### Scenario: Unit switched from upstream by OTA
- **WHEN** Nova boots for the first time on a unit whose `nvs` held upstream data
- **THEN** after the format, the access point comes up within 10 s with the password `openevse`

#### Scenario: Custom AP password
- **WHEN** the installer stores a new access-point password and Nova restarts with no station connection
- **THEN** the access point accepts only the new password and the warning "ap_password_default" is gone

#### Scenario: Factory reset restores the default
- **WHEN** a factory reset completes on a unit with a custom access-point password
- **THEN** the access point comes up with `openevse` after the restart

### Requirement: DHCP carries the hostname and the domain is followed
The station SHALL send its hostname in DHCP option 12, SHALL request option 15, and SHALL hand the options of every DHCP acknowledgement to the API host check. The DHCP domain in force SHALL be replaced on every acknowledgement and cleared on lease expiry, lease loss or station disconnect. Without option 15 support the domain SHALL stay absent.

#### Scenario: Lease renewed with another domain
- **WHEN** the lease is renewed and the acknowledgement carries a different domain
- **THEN** `<hostname>.<new domain>` is accepted and `<hostname>.<old domain>` is refused

#### Scenario: Station disconnect
- **WHEN** the station disconnects
- **THEN** no DHCP domain is in force until the next acknowledgement

### Requirement: mDNS announces the hostname
While the station has an address, Nova SHALL answer mDNS queries for `<hostname>.local` with its station address and SHALL announce an HTTP service on port 80.

#### Scenario: Name lookup
- **WHEN** a host on the LAN resolves `<hostname>.local`
- **THEN** it gets Nova's current station IPv4 address

### Requirement: SNTP queries the configured server on schedule
Nova SHALL query the stored SNTP server when the station gets an address, then follow the `wall-clock` retry and refresh schedule, with a fresh random nonce per query drawn after the radio has started. An empty server SHALL disable SNTP. Each accepted sample SHALL reach the charging core with its monotonic timestamp, so the core's wall clock does not carry the transfer delay.

#### Scenario: First sync after network up
- **WHEN** the station gets an address and the SNTP server answers correctly
- **THEN** the clock status becomes synced and temporary limits are accepted

#### Scenario: Wrong nonce from a local server
- **WHEN** a server answers with an originate timestamp that differs from the nonce sent
- **THEN** the reply is ignored, the clock status stays unchanged, and the next query follows the retry schedule
