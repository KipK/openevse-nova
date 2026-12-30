## ADDED Requirements

### Requirement: A reset with lost credentials erases the installer record last
In "recovery required", a factory reset SHALL follow the order of "Factory reset erases in a safe order", except that the installer record goes last, after the credentials. Until it is erased the unit SHALL stay in "recovery required" across restarts, and request no charge by itself once mode Off is stored. For this reset, this prevails over the "claimed" and "never recovery_required" of the scenarios on an interrupted reset or credentials erase.

#### Scenario: Power cut during the reset
- **WHEN** the credentials record is missing or damaged, and power is lost after any step of the reset
- **THEN** after restart either no record is left and the unit is unclaimed, or no PIN can be set and a new gesture completes the reset

## MODIFIED Requirements

### Requirement: Lost credentials never reopen the claim
If the credentials record is unreadable, from a newer version, or missing while an installer record is present, Nova SHALL enter "recovery required": no PIN can be set, no installer login succeeds, and only a factory reset by the button of the Wi-Fi board or a physical erase of the configuration storage recovers.

#### Scenario: Corrupted credentials on a commissioned unit
- **WHEN** the credentials record is unreadable and the installer maximum is 32000 mA
- **THEN** the state reports PIN status "recovery_required", setting a first PIN is refused, and charging continues within 32000 mA

#### Scenario: Credentials missing on a commissioned unit
- **WHEN** the installer record is present and no credentials record exists
- **THEN** the PIN status is "recovery_required", not unclaimed
