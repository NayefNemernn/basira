//! Only private addresses on this computer are offered, the likely Wi-Fi first.
use mf_send::address::{addresses, is_offered, order};
use std::net::Ipv4Addr;

#[test]
fn only_private_addresses() {
    for public in ["8.8.8.8", "100.64.0.1", "127.0.0.1", "0.0.0.0", "255.255.255.255", "172.32.0.1", "224.0.0.1", "11.0.0.1"] {
        assert!(!is_offered(public.parse().unwrap()), "{public}");
    }
    for private in ["10.0.0.5", "172.16.3.4", "172.31.255.1", "192.168.1.20", "169.254.10.10"] {
        assert!(is_offered(private.parse().unwrap()), "{private}");
    }
    assert!(addresses().iter().all(|a| is_offered(*a)));
}

#[test]
fn wifi_and_hotspot_come_first() {
    let found: Vec<(String, Ipv4Addr)> = vec![
        ("vEthernet (WSL)".into(), "172.20.0.1".parse().unwrap()),
        ("docker0".into(), "172.17.0.1".parse().unwrap()),
        ("utun3".into(), "10.8.0.2".parse().unwrap()),
        ("Ethernet".into(), "10.1.1.9".parse().unwrap()),
        ("en0".into(), "192.168.1.20".parse().unwrap()),
        ("Local Area Connection* 2".into(), "192.168.137.1".parse().unwrap()),
        ("lo0".into(), "127.0.0.1".parse().unwrap()),
        ("Wi-Fi".into(), "8.8.4.4".parse().unwrap()),
    ];
    let got = order(found);
    let want: Vec<Ipv4Addr> = ["192.168.137.1", "192.168.1.20", "10.1.1.9", "172.20.0.1", "172.17.0.1", "10.8.0.2"].iter().map(|a| a.parse().unwrap()).collect();
    assert_eq!(got, want);
}
