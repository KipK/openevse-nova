//! The access point's DHCP options on the host (`m1-setup-network` task 3.1, design R10): what a
//! phone that joins is told. The function is `firmware/esp32/src/ap_dhcp_options.rs`, the one source
//! file that `ap_dhcp` uses too, so this test checks what the firmware serves.

use core::net::Ipv4Addr;

use edge_dhcp::server::Server;
use edge_dhcp::{DhcpOption, MessageType, Options, Packet, Settings};

include!("../../../firmware/esp32/src/ap_dhcp_options.rs");

const AP: Ipv4Addr = api::guard::AP_ADDRESS;

fn message_type(packet: &Packet) -> Option<MessageType> {
    packet.options.iter().find_map(|option| match option {
        DhcpOption::MessageType(mt) => Some(mt),
        _ => None,
    })
}

#[test]
fn scenario_phone_joins_the_access_point() {
    let mut server = Server::<_, 4>::new(|| 1_000, AP);
    server.range_start = Ipv4Addr::new(192, 168, 4, 2);
    server.range_end = Ipv4Addr::new(192, 168, 4, 5);
    let mut gateway = [Ipv4Addr::UNSPECIFIED];
    let dns = [AP];
    let options = server_options(AP, &mut gateway, &dns);

    let mac = [0x02, 0, 0, 0, 0, 7];
    let mut discover_buf = Options::buf();
    let discover = Packet::new_request(
        mac,
        1,
        0,
        None,
        true,
        Options::discover(None, &mut discover_buf),
    );
    let mut reply_buf = Options::buf();
    let offer = server
        .handle_request(&mut reply_buf, &options, &discover)
        .expect("an offer");
    assert_eq!(message_type(&offer), Some(MessageType::Offer));
    assert_eq!(offer.yiaddr, Ipv4Addr::new(192, 168, 4, 2));

    let mut request_buf = Options::buf();
    let request = Packet::new_request(
        mac,
        2,
        0,
        None,
        true,
        Options::request(offer.yiaddr, &mut request_buf),
    );
    let mut reply_buf = Options::buf();
    let ack = server
        .handle_request(&mut reply_buf, &options, &request)
        .expect("an ack");
    assert_eq!(message_type(&ack), Some(MessageType::Ack));

    let settings = Settings::new(&ack);
    assert_eq!(settings.server_ip, Some(AP));
    assert_eq!(settings.gateway, Some(AP), "router: the access point");
    assert_eq!(settings.dns1, Some(AP), "DNS: the access point");
    assert_eq!(settings.dns2, None, "and nothing else");
    assert_eq!(settings.subnet, Some(Ipv4Addr::new(255, 255, 255, 0)));
    assert_eq!(settings.lease_time_secs, Some(LEASE_SECS));
}

#[test]
fn the_options_name_the_access_point_and_no_other_server() {
    let mut gateway = [Ipv4Addr::UNSPECIFIED];
    let dns = [AP];
    let options = server_options(AP, &mut gateway, &dns);
    assert_eq!(options.ip, AP);
    assert_eq!(options.gateways, &[AP]);
    assert_eq!(options.dns, &[AP]);
    assert_eq!(
        options.captive_url, None,
        "RFC 8908 waits for TLS (design D1 (c))"
    );
}
