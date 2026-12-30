# network Specification

## Purpose

Defines how Nova joins the owner's network and how it can be reached for first setup: the Wi-Fi station from stored settings, the WPA2 provisioning access point (default password until the installer sets one), the names Nova announces and learns over DHCP and mDNS, and the SNTP transport that feeds the wall clock.

## Requirements

### Requirement: Station uses the stored Wi-Fi settings
Nova SHALL join the Wi-Fi network named in the stored `system` record with its stored passphrase, and SHALL retry after any disconnect with a backoff of at most 10 s between attempts, except while a client is associated to the provisioning access point, when it SHALL retry at most once per 60 s. The stored network SHALL change only through a successful Wi-Fi join, which applies it at once, or a factory reset.

#### Scenario: Access point reboots
- **WHEN** the owner's access point reboots while Nova is connected
- **THEN** Nova reconnects once the access point is back, without a restart, and charging is unaffected meanwhile

#### Scenario: Setup client on the provisioning access point
- **WHEN** a client is associated to the provisioning access point and the stored network is still unreachable
- **THEN** the station retries at most once per 60 s and the client stays associated

#### Scenario: Network changed by a join
- **WHEN** a Wi-Fi join to another network succeeds while the station is connected
- **THEN** the station is on the new network without a restart, and joins it again after a restart

### Requirement: Provisioning access point starts when the station cannot
Nova SHALL start a provisioning access point immediately when no SSID is stored, and after 60 s without a station connection otherwise, keeping the station retries running. The access point SHALL stop when the station connects, except during the temporary access from the board, and after a successful Wi-Fi join made while it was up, when it SHALL stay up until the next restart.

#### Scenario: Owner's network gone
- **WHEN** a configured unit has had no station connection for 60 s
- **THEN** the provisioning access point comes up with the access-point password in force, and stops once the station connects again

#### Scenario: Access point kept after a setup join
- **WHEN** a Wi-Fi join succeeds while a phone is associated to the access point
- **THEN** the access point stays up beside the connected station, and the phone can still reach 192.168.4.1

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

### Requirement: DHCP carries the hostname
The station SHALL send its stored hostname in DHCP option 12 of its DHCP requests. Nova SHALL take no host name or domain from the lease: names other than its IPv4 addresses, hostname and hostname.local come only from the installer's extra host names.

#### Scenario: Hostname sent in the lease request
- **WHEN** a unit with a stored station network and hostname joins that network
- **THEN** it obtains a DHCP lease, and its DHCP discover and request carry the stored hostname in option 12

### Requirement: mDNS announces the hostname
While the station has an address, Nova SHALL answer mDNS queries for `<hostname>.local` with its station address and SHALL announce an HTTP service on port 80. It SHALL send no mDNS packet while the station has no address, and SHALL send no answer to a packet whose header or questions do not parse, or that is itself a response.

#### Scenario: Name lookup
- **WHEN** a host on the LAN resolves `<hostname>.local`
- **THEN** it gets Nova's current station IPv4 address

#### Scenario: Service discovery
- **WHEN** a host on the LAN browses for `_http._tcp.local`
- **THEN** it finds a service named after the hostname, on port 80, with the target `<hostname>.local` and its address

#### Scenario: Simple resolver
- **WHEN** a host asks for `<hostname>.local` from a UDP port other than 5353
- **THEN** the answer goes to that host and port only, and repeats the identifier and the question

#### Scenario: Address changed
- **WHEN** the station gets another address
- **THEN** Nova announces the new address within 5 s, and no later answer carries the old one

#### Scenario: Malformed packet
- **WHEN** a packet whose header or questions do not parse, or whose names point to each other in a loop, reaches UDP port 5353
- **THEN** no answer is sent, nothing panics, and the next well-formed query is answered

#### Scenario: Asker gone
- **WHEN** a device asks from a UDP port other than 5353 and leaves the network before the answer reaches it
- **THEN** Nova answers the next query of another device within 5 s

#### Scenario: Response from another unit
- **WHEN** a packet that is itself an mDNS response reaches Nova
- **THEN** Nova sends nothing

### Requirement: SNTP queries the configured server on schedule
Nova SHALL query the stored SNTP server when the station gets an address, then follow the `wall-clock` retry and refresh schedule, with a fresh random nonce per query drawn after the radio has started. An empty server SHALL disable SNTP. Each accepted sample SHALL reach the charging core with its monotonic timestamp, so the core's wall clock does not carry the transfer delay.

#### Scenario: First sync after network up
- **WHEN** the station gets an address and the SNTP server answers correctly
- **THEN** the clock status becomes synced and temporary limits are accepted

#### Scenario: Wrong nonce from a local server
- **WHEN** a server answers with an originate timestamp that differs from the nonce sent
- **THEN** the reply is ignored, the clock status stays unchanged, and the next query follows the retry schedule

### Requirement: The station interface runs whenever the access point is up
While the provisioning access point is up, the radio SHALL run the station interface too: retrying the stored network, or idle when no SSID is stored. An idle station SHALL never attempt a connection.

#### Scenario: Fresh unit
- **WHEN** a unit with no stored SSID starts
- **THEN** the radio runs the access point and an idle station, and no station connection attempt is made

### Requirement: A Wi-Fi scan leaves the radio policy unchanged
A Wi-Fi scan SHALL run only on an installer request, one at a time, in the task that owns the radio. It SHALL store nothing, start no station connection, change no retry timer and never change the radio mode. A retry that falls due during a scan, or during the cool-down after a timed-out scan, SHALL start when it ends.

#### Scenario: Scan on a unit with no stored SSID
- **WHEN** a scan runs on a unit with no stored SSID
- **THEN** the radio mode is the same before, during and after it, and no connection attempt starts

#### Scenario: Scan with a stored network
- **WHEN** a scan runs while the station waits for its next retry, due after the scan ends
- **THEN** the next retry happens at the time it was due before the scan

### Requirement: A scan keeps the setup client associated
A scan SHALL NOT disassociate a client of the provisioning access point. The client's HTTP and WebSocket sessions SHALL survive the scan, which may delay its traffic by at most the scan's duration.

#### Scenario: Phone on the access point scans
- **WHEN** a phone associated to the access point requests a scan
- **THEN** it stays associated and receives the scan answer on the same connection

### Requirement: Nova answers ping
Nova SHALL answer ICMP echo requests on the station and access-point interfaces, as a diagnostic that needs no credential and reveals nothing beyond reachability.

#### Scenario: Ping through the access point
- **WHEN** a phone associated to the access point pings 192.168.4.1
- **THEN** it receives echo replies

### Requirement: The access point announces itself as name server
The DHCP server of the provisioning access point SHALL hand out 192.168.4.1 as router and as the only DNS server.

#### Scenario: Phone joins the access point
- **WHEN** a phone joins the provisioning access point and requests a lease
- **THEN** the acknowledgement names 192.168.4.1 as router and as the only DNS server

### Requirement: The access point answers every name with its own address
While the provisioning access point is up, Nova SHALL answer every DNS query received through it for an A record of class IN with the single address 192.168.4.1, SHALL answer any other query type with no record, and SHALL send no answer to a malformed query. It SHALL run no DNS responder on the station interface.

#### Scenario: Probe host lookup
- **WHEN** a phone on the access point asks 192.168.4.1 for the A record of `connectivitycheck.gstatic.com`
- **THEN** the answer is NOERROR with one A record, 192.168.4.1

#### Scenario: IPv6 lookup
- **WHEN** a phone on the access point asks for the AAAA record of any name
- **THEN** the answer is NOERROR with no answer record

#### Scenario: Malformed query
- **WHEN** a datagram of arbitrary bytes reaches UDP port 53 through the access point
- **THEN** no answer is sent, nothing panics, and the next well-formed query is answered

#### Scenario: No responder on the station side
- **WHEN** a host on the owner's network sends a DNS query to Nova's station address
- **THEN** Nova sends no DNS answer

### Requirement: A Wi-Fi join tests the settings live
On a Wi-Fi join request, Nova SHALL make the station join the given network, keeping the provisioning access point up if it is up, never while a scan runs or during the cool-down after a failed scan, and SHALL store the network in the `system` record only once the station is associated and has an IPv4 address. It SHALL then report the join as successful together with that address, with no restart needed.

#### Scenario: Right password
- **WHEN** a Wi-Fi join is requested for a reachable WPA2 network with its right password
- **THEN** the station associates and gets an address, the `system` record holds the new SSID and password, the outcome is `joined`, and `info.network.station` shows the address

#### Scenario: Power cut during a join
- **WHEN** the power is cut after the station associated and before the store completed
- **THEN** after the restart the `system` record holds either the old or the new settings in full, never a mix

#### Scenario: Store verdict lost
- **WHEN** the store of a joined network gives no verdict within 10 s
- **THEN** Nova reports no outcome for the join and restarts, and after the restart the station joins whichever settings the `system` record holds

### Requirement: A Wi-Fi join through the station lets its reply out first
A Wi-Fi join requested through the station SHALL not leave the current network earlier than 1 s after the radio owner took the request, so that the acceptance reaches the requester.

#### Scenario: Join through the station
- **WHEN** an installer connected through the station requests a join of another reachable network with its right password
- **THEN** the join's acceptance reaches the installer, the station then leaves its network, joins the new one and stores it, and no restart follows

### Requirement: A failed Wi-Fi join changes nothing
When a Wi-Fi join fails, Nova SHALL store nothing, SHALL leave the network it tried, and SHALL report one reason: the network was not found, the password was refused, no address came within 15 s, the store failed, or another failure; the connection attempt SHALL be bounded at 30 s. The station SHALL then return to the stored network, or to idle when none is stored, with its retry timers as before the join; a station that was connected before the join SHALL retry its network at once.

#### Scenario: Wrong password
- **WHEN** a Wi-Fi join is requested with a wrong password, and the router refuses it within 30 s
- **THEN** the outcome is `failed` with reason `wrong_password`, the `system` record is unchanged, and the access point client stays served

#### Scenario: Network not in range
- **WHEN** a Wi-Fi join names an SSID that no access point in range broadcasts
- **THEN** the outcome is `failed` with reason `not_found` and nothing is stored

#### Scenario: Store fails after association
- **WHEN** the station associated and got an address but the store of the `system` record fails
- **THEN** the station leaves that network, the outcome is `failed` with reason `not_saved`, and the stored settings are unchanged

#### Scenario: Stored network retries unchanged
- **WHEN** a Wi-Fi join fails on a configured unit whose stored network is unreachable
- **THEN** the next attempt at the stored network happens at the time it was due before the join, or at once if that time has passed

#### Scenario: Wrong password through the station
- **WHEN** an installer connected through the station requests a join with a wrong password
- **THEN** the outcome is `failed` with reason `wrong_password`, the station is back on the network it was on, and the `system` record is unchanged

### Requirement: Nova restarts after a join made on the access point
After a successful Wi-Fi join made while the provisioning access point was up, Nova SHALL restart by itself 300 s after the join, or when a Wi-Fi join running at that moment ends, unless a restart came earlier, so that the access point stops and every setting applied at restart takes effect. A successful join made while the access point was down SHALL schedule no restart.

#### Scenario: Nobody finishes the setup
- **WHEN** a Wi-Fi join succeeds with the access point up and no restart is requested
- **THEN** Nova restarts 300 s later, joins the stored network, and the access point does not come up

#### Scenario: Restart requested earlier
- **WHEN** the installer requests a restart 40 s after a successful join made on the access point
- **THEN** Nova restarts once, and no second restart follows

#### Scenario: Station-side join needs no restart
- **WHEN** a Wi-Fi join succeeds while the access point is down
- **THEN** no restart is scheduled, and the station stays on the joined network

### Requirement: Restarts made without a user wait for pending writes
A restart that Nova requests by itself after a Wi-Fi join (the timed restart, or a join whose store verdict was lost) SHALL wait, re-checking every second for at most 60 s, until no configuration write is pending and every user change already answered is stored, and SHALL then restart through the restart service.

#### Scenario: Off just before the timed restart
- **WHEN** a vehicle charges and the user sets the mode Off 1 s before the timed restart
- **THEN** the Off is stored before the restart, and after it the mode is Off and Nova sends no resume to the controller

### Requirement: Temporary access from the board
A physical request SHALL bring up the access point, with the password in force, within 10 s of the request or of the end of the connection attempt, scan or join under way. A request that waited more than 30 s SHALL be dropped, and one during a firmware update, a factory reset or a pending restart SHALL be ignored. Credentials, permissions, charge rules and station settings SHALL NOT change. If the radio refuses the access point, the station SHALL be restored and the request dropped.

#### Scenario: Physical access with the station connected
- **WHEN** a physical request is accepted while the station is connected
- **THEN** the access point is up beside the station for 300 s, also after the station reconnects

#### Scenario: Custom AP password
- **WHEN** a request is applied with a custom access-point password in force
- **THEN** the default password fails and protected routes still require authentication

#### Scenario: Scan under way
- **WHEN** a request arrives during a Wi-Fi scan
- **THEN** the scan answers normally, then the access point comes up

#### Scenario: Upload under way
- **WHEN** a request arrives during a firmware upload
- **THEN** the radio does not change, also after the upload, and the upload continues

#### Scenario: No stored network
- **WHEN** a request arrives on a unit without a stored network
- **THEN** the access point stays up as before

### Requirement: Temporary access ends by itself
The temporary access SHALL end 300 s after its latest request was applied. The access point SHALL then stop if the station is connected, else once it connects. An end that falls during a firmware update or a factory reset SHALL wait for it. Opening and closing MAY interrupt the station, which SHALL reconnect by itself.

#### Scenario: Expiry with a healthy station
- **WHEN** another request is applied 250 s after the first and the station stays connected without a setup join
- **THEN** the access point closes 300 s after the second request without restarting Nova, and the station reconnects if interrupted

#### Scenario: Network still absent
- **WHEN** the station is not connected at the end of the 300 s
- **THEN** the access point stays up until the station connects

#### Scenario: Successful setup join
- **WHEN** a join succeeds 280 s into the temporary access
- **THEN** the access point stays up until the ordinary setup restart due 300 s after the join
