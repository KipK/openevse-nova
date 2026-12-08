//! Nova local API v1 as pure functions between an HTTP server and the domain
//! (OpenSpec change `m1-api-v1`, design D1). No server binding, no allocator.
#![no_std]

pub mod dto;
pub mod error;
pub mod guard;
pub mod route;

// Declared per task 2.1 and used by the auth and installer tasks (4.x); silence the unused-crate
// lint until then.
use {config as _, hmac as _, sha2 as _};
