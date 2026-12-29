# Security verification

## Purpose

Define what a maintainer must be able to verify before accepting the security review of a Nova v1 release candidate.

## ADDED Requirements

### Requirement: Coverage is checked against an independent inventory

The review SHALL identify the revision, build variants, applicable contracts and fixtures. It SHALL reconcile every HTTP method and path, WebSocket upgrade and subscription, console command class, MQTT command and input class, and physical recovery action with an expected permission, a test or inspection reference and an observed result. Expectations SHALL come from the contracts independently of the implementation. A missing, extra or reclassified entry SHALL block a pass until reconciled.

#### Scenario: An operation missing from the tests
- **WHEN** an installer write is present in the candidate and absent from the coverage inventory
- **THEN** the review identifies the method and path as uncovered even if all existing tests pass

#### Scenario: Build differences
- **WHEN** a diagnostic route is available only in the test image
- **THEN** the report distinguishes the test result from the evidence that the route is absent in release

### Requirement: Access checks include observable effects

For each policy class the review SHALL exercise allowed and refused cases where both exist. It SHALL check the documented result and the resulting state. Every refusal SHALL be checked for unintended effects on the relevant records, controller commands, accepted readings, sessions or boot selection. Documented refusal counters, lockout and diagnostics SHALL be accounted for separately.

#### Scenario: Page permissions
- **WHEN** a claimed unit opens every selectable page and later closes one
- **THEN** the report shows which operations the page allowed, which lost access on closure and which always needed installer authority, including backup and access management

#### Scenario: Credential lifecycle
- **WHEN** an installer session expires or ends and an input token is then replaced
- **THEN** the review verifies session loss, independent token lifetime, rejection of the old token at report commit and absence of any refresh from a refused report

#### Scenario: Browser and machine clients
- **WHEN** a permitted client, a client with an unapproved Origin and a machine client without Origin request the same operation
- **THEN** the review checks the Host and Origin rules independently of credentials, including WebSocket upgrades, and records the provisioning redirect exception only for eligible requests

#### Scenario: Update and reset
- **WHEN** Firmware is open and again when it is protected
- **THEN** the review checks each upload policy, charge and foreign-image restrictions, preservation of boot selection after refusal, and the separate authorizations for HTTP reset and physical recovery

#### Scenario: Remote commands
- **WHEN** a retained command is delivered, remote start is disabled with a badge required, or an installer action is requested through a user interface without its required authority
- **THEN** the report verifies the applicable refusal or drop and observes no resulting unauthorized start, installer command or persistent change

### Requirement: Evidence respects disclosure rules

The review SHALL use synthetic credentials and identifiers, account for each permitted disclosure by recipient and lifetime, and check responses, events, UI storage, exports, MQTT publications, logs and diagnostics against those rules. The shareable report SHALL contain no credential values, verifiers, badge numbers or raw private captures.

#### Scenario: Input token issue
- **WHEN** a token is issued successfully
- **THEN** the review verifies its one-time delivery and cache policy, and checks that neither token nor verifier appears in subsequent status, export or diagnostic output

#### Scenario: A failing check
- **WHEN** a forbidden value is observed in an output
- **THEN** the finding identifies the data class, channel and test without copying the value and the review cannot pass

### Requirement: Verdict is bound to the reviewed candidate

For each check the report SHALL name the command or inspection, expected and actual result, level and evidence. A contract violation or unresolved high-impact finding SHALL give FAIL. Otherwise missing mandatory evidence or review SHALL give INCOMPLETE. PASS SHALL require complete applicable evidence, resolved failures, independent review and a record of each residual risk, consequence, mitigation and disposition.

#### Scenario: A skipped emulator group
- **WHEN** the runner exits successfully with a required group skipped and there are no known failures
- **THEN** the verdict is INCOMPLETE and lists the missing checks

#### Scenario: A corrected build
- **WHEN** the revision changes after a finding
- **THEN** PASS requires the inventory to be reconciled again, affected checks rerun and any reused evidence justified for the new revision

#### Scenario: Complete evidence
- **WHEN** the checks pass and the reviewer accepts the evidence and residual risk record
- **THEN** the report gives PASS for that revision only and makes no claim of vehicle validation
