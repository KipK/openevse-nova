//! Tiny shared status flags (no business logic, spike only).
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Mutex;

pub static STA_UP: AtomicBool = AtomicBool::new(false);
pub static AP_UP: AtomicBool = AtomicBool::new(false);
pub static HTTP_UP: AtomicBool = AtomicBool::new(false);
pub static MQTT_UP: AtomicBool = AtomicBool::new(false);
pub static RAPI_RX_LINES: AtomicU32 = AtomicU32::new(0);
pub static STA_IP: Mutex<String> = Mutex::new(String::new());
