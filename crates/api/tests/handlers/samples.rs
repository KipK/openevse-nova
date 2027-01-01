//! Every response body the suite produces is written to `target/api-samples/<schema>__<case>.json`
//! for `api/check.sh` to validate against `api/openapi.yaml` (task 3.3).
use std::fs;
use std::path::PathBuf;
use std::string::String;
use std::sync::{Mutex, PoisonError};

use api::error::ApiError;
use api::guard::HostPolicy;
use api::render::{self, BufferFull, Reply};
use api::route::{dispatch, Call, Request};
use api::state::SettingsView;
use config::Pages;
use core::net::Ipv4Addr;

pub const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[Ipv4Addr::new(192, 168, 1, 50)],
    extra_host_names: &[],
};

/// What the information document of a unit without a PIN shows of the settings.
pub fn settings(hostname: &str) -> SettingsView<'_> {
    SettingsView {
        hostname,
        open_pages: Pages::DEFAULT,
        phases: None,
    }
}

/// A rendered response as a client sees it.
#[derive(Debug, PartialEq, Eq)]
pub struct Exchange {
    pub status: u16,
    pub retry_after_s: Option<u32>,
    pub body: String,
}

pub fn exchange(f: impl FnOnce(&mut [u8]) -> Result<Reply, BufferFull>) -> Exchange {
    let mut buf = [0u8; render::STATE_BUF];
    let reply = f(&mut buf).expect("the body fits its buffer");
    Exchange {
        status: reply.status,
        retry_after_s: reply.retry_after_s,
        body: String::from_utf8(buf[..reply.len].to_vec()).expect("JSON is UTF-8"),
    }
}

pub fn error_exchange(e: ApiError) -> Exchange {
    exchange(|buf| render::error(e, buf))
}

/// `<target>/api-samples`, where `api/check.sh` reads them: `CARGO_TARGET_DIR` when set (a
/// relative one is relative to the workspace root), else `<workspace>/target`.
pub fn dir() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(t) => root.join(t),
        None => root.join("target"),
    };
    target.join("api-samples")
}

/// Writes the body as `<schema>__<case>.json`. One test at a time: two of them may write the same
/// file, whose text would then mix both.
pub fn write(schema: &str, case: &str, ex: &Exchange) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = dir();
    fs::create_dir_all(&dir).expect("create the samples directory");
    fs::write(dir.join(std::format!("{schema}__{case}.json")), &ex.body).expect("write a sample");
}

/// Writes the body under `success_schema` for a 2xx and under `Error` for a 4xx or 5xx.
pub fn sample(success_schema: &str, case: &str, ex: &Exchange) {
    let schema = if ex.status >= 400 {
        "Error"
    } else {
        success_schema
    };
    write(schema, case, ex);
}

pub fn request<'a>(method: &'a str, path: &'a str, body: &'a str) -> Request<'a> {
    Request {
        method: method.as_bytes(),
        path: path.as_bytes(),
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(b"application/json"),
        authorization: None,
        query: &[],
        websocket_upgrade: false,
        body: body.as_bytes(),
    }
}

/// Routes a request through the guard and the router; a refusal is rendered.
pub fn route<'a>(req: &Request<'a>) -> Result<Call<'a>, Exchange> {
    dispatch(&POLICY, req).map_err(error_exchange)
}
