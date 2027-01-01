//! Handler scenarios of `m1-api-v1` group 3 (commands, state, contract), L1. The real `Charger`
//! is driven by the fake controller of the `rapi` and `evse-core` test suites, included here
//! rather than duplicated.
#[path = "../../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[path = "../../../rapi/tests/link_support/mod.rs"]
mod link_support;

mod commands;
mod console;
mod console_stream;
mod contract;
mod contract_doc;
mod controller;
mod energy;
mod health;
mod history;
mod input_reports;
mod input_token;
mod input_traces;
mod installer;
mod installer_ap_password;
mod installer_certificate;
mod installer_measurements;
mod installer_mqtt;
mod installer_shedding;
mod installer_solar;
mod installer_system;
mod installer_vehicle;
mod overrun;
mod queue;
mod reset;
mod revision;
mod rfid;
mod samples;
mod schedule;
mod state;
mod status;
mod update_hold;
mod wifi_join;
mod wifi_scan;
mod ws;

/// The two widest sets of gates that can be closed together (`m5-manual-start` I8, proved by the
/// random test of the core): every gate but the wait for a start, and that wait with every gate it
/// can meet.
pub fn widest_gate_sets() -> [evse_core::constraints::Gates; 2] {
    use evse_core::constraints::{Gate, Gates};
    let without = |excluded: &[Gate]| {
        let mut gates = Gates::NONE;
        for gate in Gate::ALL.into_iter().filter(|g| !excluded.contains(g)) {
            gates.insert(gate);
        }
        gates
    };
    [
        without(&[Gate::ManualStart]),
        without(&[Gate::Rfid, Gate::Schedule]),
    ]
}
