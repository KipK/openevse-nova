## MODIFIED Requirements

### Requirement: Nova restarts after a join made on the access point
After a successful Wi-Fi join made while the provisioning access point was up, Nova SHALL restart by itself 300 s after the join, or when a Wi-Fi join or a firmware update running at that moment ends, unless a restart came earlier, so that the access point stops and every setting applied at restart takes effect. A successful join made while the access point was down SHALL schedule no restart.

#### Scenario: Nobody finishes the setup
- **WHEN** a Wi-Fi join succeeds with the access point up and no restart is requested
- **THEN** Nova restarts 300 s later, joins the stored network, and the access point does not come up

#### Scenario: Restart requested earlier
- **WHEN** the installer requests a restart 40 s after a successful join made on the access point
- **THEN** Nova restarts once, and no second restart follows

#### Scenario: Station-side join needs no restart
- **WHEN** a Wi-Fi join succeeds while the access point is down
- **THEN** no restart is scheduled, and the station stays on the joined network

#### Scenario: Update running at the deadline
- **WHEN** a firmware upload or download starts 200 s after the join and still runs 300 s after it
- **THEN** the update is not cut; after a success Nova restarts once, into the new image, and after a failure it asks for its restart within 2 s of the end of the update
