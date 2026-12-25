# Spec Delta

## MODIFIED Requirements

### Requirement: A restart after a shedding stop never waits for the rise filter
After a shedding stop (the fallback `stop`, or a shedding cap below 6000 mA), the shedding cap SHALL be the cap computed from fresh data in the first control turn where it is at least 6000 mA and every needed input is live. The restart SHALL wait only for Nova's resume rules, never for the rise filter. While the sun decides, the solar cap SHALL also ask for its 60 s of steady surplus.

#### Scenario: Meter back after a stop
- **WHEN** the rise filter is 300 s, the fallback `stop` paused the charge, and grid power becomes live again with a computed cap of 16000 mA
- **THEN** the shedding cap is 16000 mA in that turn, the gate "below minimum current" reopens, and the charge resumes at 16 A once the resume dwell and minimum off time have passed

#### Scenario: Load drops after a below-minimum pause
- **WHEN** the rise filter is 300 s, the charge was paused because the shedding cap was 4000 mA, and the computed cap becomes 12000 mA
- **THEN** the gate "below minimum current" reopens in that turn and the charge resumes at 12 A once the resume dwell and minimum off time have passed

#### Scenario: Rise after the restart
- **WHEN** the charge resumed at 12 A after a shedding stop with a rise filter of 60 s, and the computed cap then becomes 20000 mA
- **THEN** the applied cap stays at most 12000 mA until 60 s after the end of the stop

#### Scenario: Meter back after a stop in mode Solar
- **WHEN** the mode is Solar with a steady surplus of 10 A, the rise filter is 300 s, and the grid power becomes live again after the fallback `stop` paused the charge
- **THEN** the shedding cap is back in that turn, and the charge resumes at 10 A after 60 s of steady surplus and the resume dwell, not after 300 s
