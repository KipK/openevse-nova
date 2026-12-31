//! The two embassy-net stacks: the station's (DHCP client, with the stored hostname in option 12) and
//! the provisioning access point's (static address, the DHCP server of `ap_dhcp`). Task 5.1.
//!
//! No task here or in `http` waits on `Stack::wait_config_up`: embassy-net keeps one waker for it,
//! so two waiters wake each other in a loop (design D11). A TCP listener needs no address (it
//! accepts on any the interface gets), the access point's address is static, and the station's is
//! read from `config_v4()` when a request or a log line needs it.
//!
//! The same trap sits in esp-radio: both interfaces register their transmit waker in one static
//! (`TRANSMIT_WAKER`), and from esp-radio 1.0.0-rc.0 that static is embassy-sync 0.9's
//! `AtomicWaker`, which wakes the waker it evicts. The two runners then evict and wake each other
//! on every poll and keep core 0 busy (found at L2 on task 1.9: esp-emu ran at about 30 % of real
//! time and the SNTP, `$GU` and link-down deadlines slipped). [`RadioInterface`] hands esp-radio
//! one shared waker instead, which wakes both runners (design D11).

use core::net::Ipv4Addr;
use core::sync::atomic::{AtomicU32, Ordering};
use core::task::{Context, RawWaker, RawWakerVTable, Waker};

use alloc::boxed::Box;
use config::SystemConfig;
use embassy_net::{Config, DhcpConfig, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_net_driver::{Capabilities, Driver, HardwareAddress, LinkState};
use embassy_sync::waitqueue::AtomicWaker;
use embassy_time::{Duration, Timer};
use esp_radio::wifi::Interface;
use log::{info, warn};
use static_cell::StaticCell;

use crate::config_task::with_config;
use crate::storage;

/// Socket slots of the station stack (embassy-net counts its own DNS and DHCP sockets in them):
/// DNS + DHCP + mDNS (one multicast UDP socket) + the SNTP query socket + the MQTT session's TCP
/// socket (`m2-mqtt-client` D3, A2), which a connection of `tls.rs` takes over, MQTT having given it
/// up first (`m6-tls-client` A28) + the 7 HTTP connection sockets (design D12) = 12 (design D11).
/// embassy-net panics when a socket is added beyond it, so keep it at or above the count of live
/// sockets.
pub const STA_HTTP_TASKS: usize = 7;
static STA_RES: StaticCell<StackResources<{ 5 + STA_HTTP_TASKS }>> = StaticCell::new();

/// The access point's stack: embassy-net's own DNS socket + the DHCP server's socket + the captive
/// DNS server's socket (`ap_dhcp`, `m1-setup-network` D1) + the 3 HTTP connection sockets (design
/// D12) = 6. Three HTTP tasks, not two: with one events stream open, the single free connection
/// refused most new requests, because a socket that just closed is not listening again when the
/// next request arrives (L3 2026-12-15, `m1-web-ui` F48 (b), task 3.8). The socket set (3,920 B) is
/// a heap box made at boot, not a static: the sixth slot would otherwise come out of the core-0
/// stack margin (design D8, F32).
pub const AP_HTTP_TASKS: usize = 3;
const AP_SOCKETS: usize = 3 + AP_HTTP_TASKS;

/// The access point's own address and the 4 leases handed out above it (`ap_dhcp`). Upstream's
/// default network, so a phone that has joined an OpenEVSE access point before finds the same one.
/// It is the guard's constant, so the DHCP, DNS, redirect and Host allow-list cannot disagree.
pub const AP_ADDRESS: Ipv4Addr = api::guard::AP_ADDRESS;

/// The runner wakers behind [`FAN_OUT`]: one per stack, each written only by its own runner.
static STA_RUNNER: AtomicWaker = AtomicWaker::new();
static AP_RUNNER: AtomicWaker = AtomicWaker::new();

/// Waker vtable of [`FAN_OUT`]: no data, so cloning and dropping are free, and waking it wakes
/// both runners. Safe from any context: `AtomicWaker` takes a critical section.
static FAN_OUT_VTABLE: RawWakerVTable =
    RawWakerVTable::new(fan_out_clone, fan_out_wake, fan_out_wake, fan_out_drop);

fn fan_out_clone(_: *const ()) -> RawWaker {
    RawWaker::new(core::ptr::null(), &FAN_OUT_VTABLE)
}

fn fan_out_wake(_: *const ()) {
    STA_RUNNER.wake();
    AP_RUNNER.wake();
}

fn fan_out_drop(_: *const ()) {}

/// The one waker both interfaces give esp-radio. It is always the same waker (`will_wake` holds),
/// so esp-radio's shared transmit slot never evicts, and a transmit-done event reaches both
/// runners. The cost is one spurious poll of the other runner per radio event (receive, transmit
/// done, link change), which finds nothing to do.
// SAFETY: the vtable functions ignore the null data pointer and are thread safe.
static FAN_OUT: Waker = unsafe { Waker::new(core::ptr::null(), &FAN_OUT_VTABLE) };

/// esp-radio's [`Interface`], polled with [`FAN_OUT`] in place of the runner's own waker, which is
/// kept in the runner's slot ([`STA_RUNNER`] or [`AP_RUNNER`]).
pub struct RadioInterface {
    inner: Interface,
    runner: &'static AtomicWaker,
}

impl RadioInterface {
    fn station(inner: Interface) -> Self {
        Self {
            inner,
            runner: &STA_RUNNER,
        }
    }

    fn access_point(inner: Interface) -> Self {
        Self {
            inner,
            runner: &AP_RUNNER,
        }
    }

    fn fan_out(&self, cx: &Context<'_>) -> Context<'static> {
        self.runner.register(cx.waker());
        Context::from_waker(&FAN_OUT)
    }
}

impl Driver for RadioInterface {
    type RxToken<'a>
        = <Interface as Driver>::RxToken<'a>
    where
        Self: 'a;
    type TxToken<'a>
        = <Interface as Driver>::TxToken<'a>
    where
        Self: 'a;

    fn receive(&mut self, cx: &mut Context<'_>) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let mut cx = self.fan_out(cx);
        Driver::receive(&mut self.inner, &mut cx)
    }

    fn transmit(&mut self, cx: &mut Context<'_>) -> Option<Self::TxToken<'_>> {
        let mut cx = self.fan_out(cx);
        Driver::transmit(&mut self.inner, &mut cx)
    }

    fn link_state(&mut self, cx: &mut Context<'_>) -> LinkState {
        let mut cx = self.fan_out(cx);
        Driver::link_state(&mut self.inner, &mut cx)
    }

    fn capabilities(&self) -> Capabilities {
        Driver::capabilities(&self.inner)
    }

    fn hardware_address(&self) -> HardwareAddress {
        Driver::hardware_address(&self.inner)
    }
}

pub fn sta_stack(
    device: Interface,
    seed: u64,
) -> (Stack<'static>, Runner<'static, RadioInterface>) {
    embassy_net::new(
        RadioInterface::station(device),
        Config::dhcpv4(dhcp_config()),
        STA_RES.init(StackResources::new()),
        seed,
    )
}

/// The access point's stack: a static /24 address from the start (the interface only has a link
/// while the radio runs the access point), no DHCP client. Call once, at boot (the socket set is
/// leaked): the heap holds 97 KB then (design F19), and a failed allocation ends in the allocation
/// error handler, as a failed task spawn does.
pub fn ap_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, RadioInterface>) {
    embassy_net::new(
        RadioInterface::access_point(device),
        Config::ipv4_static(StaticConfigV4 {
            address: Ipv4Cidr::new(AP_ADDRESS, 24),
            gateway: None,
            dns_servers: Default::default(),
        }),
        Box::leak(Box::new(StackResources::<AP_SOCKETS>::new())),
        seed,
    )
}

/// The station's IPv4 address, once it has one.
pub fn station_address(stack: Stack<'static>) -> Option<Ipv4Addr> {
    stack.config_v4().map(|c| c.address.address())
}

/// DHCP option 12 = the stored hostname (task 4.2, spec `network`), so the router registers Nova
/// under it rather than a default name. Read once: like every `system` field, a new hostname applies
/// at the next restart. No option 15 (owner decision 2026-12-10, `m1-api-v1` D9): Nova takes no
/// name from the lease.
fn dhcp_config() -> DhcpConfig {
    let hostname = with_config(|c| c.system().hostname.clone()).unwrap_or_else(|| {
        // Not reachable (`main` installs the manager before building the stack); same fail-safe
        // hostname as the access point's SSID in that case.
        SystemConfig::fail_safe(storage::device_id()).hostname
    });
    let mut config = DhcpConfig::default();
    // Both bounds are 32 bytes (config's `String<32>`, embassy-net's `MAX_HOSTNAME_LEN`), so this
    // cannot fail; if a bound ever shrank, the lease is still taken, without option 12.
    config.hostname = heapless::String::try_from(hostname.as_str()).ok();
    match &config.hostname {
        Some(h) => info!("net: DHCP hostname (option 12) {}", h),
        None => warn!("net: hostname does not fit DHCP option 12, not sent"),
    }
    config
}

/// The station's address as `sta_watch_task` saw it last, 0 for none: for the `led` task, which
/// has no stack to ask.
static STATION_ADDRESS: AtomicU32 = AtomicU32::new(0);

/// The station's IPv4 address, at most 1 s old.
pub fn station_address_seen() -> Option<Ipv4Addr> {
    let address = STATION_ADDRESS.load(Ordering::Relaxed);
    (address != 0).then(|| Ipv4Addr::from(address))
}

/// Log the station address once per change, and keep it for [`station_address_seen`].
#[embassy_executor::task]
pub async fn sta_watch_task(stack: Stack<'static>) -> ! {
    let mut last = None;
    loop {
        let ip = station_address(stack);
        if ip != last {
            match ip {
                Some(ip) => info!("net: station address {}", ip),
                None => info!("net: station address lost"),
            }
            STATION_ADDRESS.store(ip.map_or(0, u32::from), Ordering::Relaxed);
            last = ip;
        }
        Timer::after(Duration::from_secs(1)).await;
    }
}

/// One runner per stack (station and access point).
#[embassy_executor::task(pool_size = 2)]
pub async fn net_task(mut runner: Runner<'static, RadioInterface>) -> ! {
    runner.run().await
}
