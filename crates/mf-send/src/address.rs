//! This computer's addresses that a phone on the same Wi-Fi can reach. Only private ones: a
//! public address is never offered.

use std::net::Ipv4Addr;

/// 10/8, 172.16/12, 192.168/16 and 169.254/16. Never loopback, shared (100.64/10) or public.
pub fn is_offered(a: Ipv4Addr) -> bool {
    a.is_private() || a.is_link_local()
}

/// How likely it is that a phone reaches this address: lower is better.
fn rank(name: &str, a: Ipv4Addr) -> u8 {
    let n = name.to_ascii_lowercase();
    let virtual_ = ["vethernet", "docker", "veth", "vmnet", "vbox", "virbr", "bridge", "utun", "tun", "tap", "wg", "zt", "tailscale", "vmware", "virtualbox", "hyper-v", "awdl", "llw"];
    if a.octets()[..3] == [192, 168, 137] || (n.starts_with("bridge") && a.octets()[..2] == [192, 168]) {
        // The computer's own hotspot: Windows always uses 192.168.137.1, a Mac shares on a bridge.
        0
    } else if n.contains("wi-fi") || n.contains("wifi") || n.contains("wlan") || n.starts_with("wl") || n == "en0" || n.contains("wireless") {
        1
    } else if virtual_.iter().any(|v| n.contains(v)) {
        if a.is_link_local() { 5 } else { 4 }
    } else if a.is_link_local() {
        3
    } else {
        2
    }
}

/// The offered addresses, most likely first.
pub fn order(found: Vec<(String, Ipv4Addr)>) -> Vec<Ipv4Addr> {
    let mut list: Vec<(u8, usize, Ipv4Addr)> =
        found.iter().enumerate().filter(|(_, (_, a))| is_offered(*a)).map(|(i, (n, a))| (rank(n, *a), i, *a)).collect();
    list.sort();
    let mut out: Vec<Ipv4Addr> = Vec::new();
    for (_, _, a) in list {
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// This computer's offered addresses, most likely first. Empty if it has none: then nothing starts.
pub fn addresses() -> Vec<Ipv4Addr> {
    let found = if_addrs::get_if_addrs().unwrap_or_default();
    order(
        found
            .into_iter()
            .filter_map(|i| match i.ip() {
                std::net::IpAddr::V4(a) => Some((i.name, a)),
                _ => None,
            })
            .collect(),
    )
}
