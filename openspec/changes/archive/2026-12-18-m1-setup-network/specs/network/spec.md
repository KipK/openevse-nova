# Spec Delta

## MODIFIED Requirements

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
Nova SHALL start a provisioning access point immediately when no SSID is stored, and after 60 s without a station connection otherwise, keeping the station retries running. The access point SHALL stop when the station connects, except after a successful Wi-Fi join made while it was up, when it SHALL stay up until the next restart.

#### Scenario: Owner's network gone
- **WHEN** a configured unit has had no station connection for 60 s
- **THEN** the provisioning access point comes up with the access-point password in force, and stops once the station connects again

#### Scenario: Access point kept after a setup join
- **WHEN** a Wi-Fi join succeeds while a phone is associated to the access point
- **THEN** the access point stays up beside the connected station, and the phone can still reach 192.168.4.1

## ADDED Requirements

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
