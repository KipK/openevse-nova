//! The documents against their buffer (review of `m3-cable-current-detection` 3.1), L1. What they
//! show is tested with a controller in `tests/handlers/controller.rs`.
use rapi::typed::FaultCounters;

use super::*;
use crate::render::STATE_BUF;

/// The longest text of every member: the glue renders into the buffer of the state.
#[test]
fn the_longest_documents_fit_the_buffer_they_are_rendered_into() {
    const FLAG: Setting<bool> = Setting {
        value: Some(false),
        changeable: false,
    };
    const MA: Setting<u32> = Setting {
        value: Some(u32::MAX),
        changeable: false,
    };
    let view = ControllerView {
        synced: true,
        maximum: Ok((0, 0)),
        hardware_maximum: Ok((0, 0)),
        settings: SettingsDoc {
            cable_detection: FLAG,
            max_current_ma: MA,
            hardware_max_current_ma: MA,
            service_level: ServiceLevelDoc {
                value: Some(u8::MAX),
                detected: Some(false),
                changeable: false,
            },
            diode: FLAG,
            vent: FLAG,
            ground: FLAG,
            stuck_relay: FLAG,
            gfi_self_test: FLAG,
            temperature: FLAG,
            over_current: FLAG,
            boot_lock: FLAG,
            fault_counters: Setting {
                value: Some(FaultCountsDoc::from(FaultCounters {
                    gfi_trips: u32::MAX,
                    no_ground_trips: u32::MAX,
                    stuck_relay_trips: u32::MAX,
                })),
                changeable: false,
            },
        },
        calibration: CalibrationDoc {
            current_calibration: Setting {
                value: Some(CalibrationValue {
                    scale: i16::MIN,
                    offset_ma: i16::MIN,
                }),
                changeable: false,
            },
        },
        display: DisplayDoc {
            display_type: Setting {
                value: Some(DisplayType::Monochrome),
                changeable: false,
            },
        },
    };
    for resource in [Resource::Settings, Resource::Calibration, Resource::Display] {
        let mut buf = [0u8; STATE_BUF];
        assert!(render(resource, &view, &mut buf).is_ok(), "{resource:?}");
    }
}
