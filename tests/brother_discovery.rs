//! Discovery of Brother MFPs such as the MFC-9340CDW: printer services with
//! `Scan=T`, model spelling and host names for brscan4, and address choice.
//! The printer's network is on `lan1`, which has no default route.

mod common;

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use airbridge::backend::fake::FakeDevice;
use airbridge::config::Config;
use airbridge::mdns::fake::FakeNet;
use airbridge::net::addrs::IfAddr;
use common::lan::{
    FakeBrscan, MFC_HOST, announce_mfc_printer_services, announce_mfc_scanner_service,
    mfc_brother4, spec,
};
use common::{Harness, LAN_IP, Opts, docker, lan, start, wait_until};

fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

fn second_nic() -> IfAddr {
    IfAddr {
        iface: "lan1".into(),
        ip: v4(127, 0, 5, 1),
        prefix: 24,
        index: 4,
    }
}

/// Start with the printer's network on `lan1` (no default route there).
async fn start_with_mfc(
    net: FakeNet,
    brscan: &FakeBrscan,
    devices: Vec<FakeDevice>,
    tweak: fn(&mut Config),
) -> Harness {
    start(Opts {
        net,
        devices,
        brscan: Some(brscan.registrar()),
        addrs: vec![lan(LAN_IP), second_nic(), docker()],
        tweak: Box::new(tweak),
        wait_for_scanners: 0,
        ..Default::default()
    })
    .await
}

/// Lets a reconcile pass that would wrongly bridge something run, then
/// asserts nothing reached brscan4 and airbridge announced no scanner.
async fn assert_never_bridged(h: Harness, brscan: &FakeBrscan, case: &str) {
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.app.kick();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(brscan.calls(), "", "{case}: no brscan4 registration");
    assert!(
        h.net
            .published("_uscan._tcp")
            .iter()
            .all(|(_, host, _)| !host.starts_with("airbridge")),
        "{case}"
    );
    h.app.shutdown().await;
}

#[tokio::test]
async fn mfc9340cdw_without_a_scanner_service_behind_a_second_nic_is_bridged() {
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    announce_mfc_printer_services(&net, vec![v4(127, 0, 5, 20)], Some("T"));
    let brscan = FakeBrscan::new("mfc-printer-only");
    let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
    // brother4 lists the device from startup, so a `_uscan._tcp` can appear
    // (as "Brother BRN3C2AF4000001") before the registration: wait for both.
    wait_until(Duration::from_secs(2), || {
        let scanners = h.net.published("_uscan._tcp");
        brscan.entries().len() == 1
            && scanners.len() == 1
            && scanners[0].0 == "Brother MFC-9340CDW._uscan._tcp.local."
    })
    .await;
    assert_eq!(
        brscan.entries(),
        vec!["DEVICE=BRN3C2AF4000001 , \"MFC-9340CDW\" , 0x4f9:0x328 , IP-ADDRESS=127.0.5.20 "]
    );
    let scanners = h.net.published("_uscan._tcp");
    assert_eq!(
        scanners[0].2,
        vec![IpAddr::V4(LAN_IP)],
        "announced on lan0 only"
    );
    assert!(h.app.bound().iter().all(|a| a.ip() != v4(127, 0, 5, 1)));
    h.app.shutdown().await;
}

#[tokio::test]
async fn printer_service_without_scan_true_is_not_a_scanner() {
    for scan in [None, Some("F"), Some("")] {
        let net = FakeNet::new();
        net.attach(MFC_HOST, "lan1");
        announce_mfc_printer_services(&net, vec![v4(127, 0, 5, 20)], scan);
        let brscan = FakeBrscan::new(&format!("mfc-scan-off-{}", scan.unwrap_or("none")));
        let h = start_with_mfc(net, &brscan, Vec::new(), |_| {}).await;
        assert_never_bridged(h, &brscan, &format!("Scan={scan:?}")).await;
    }
}

#[tokio::test]
async fn scan_true_never_bridges_a_host_that_already_speaks_airscan() {
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    announce_mfc_printer_services(&net, vec![v4(127, 0, 5, 20)], Some("T"));
    net.announce(
        MFC_HOST,
        spec("Brother MFC-9340CDW", "_uscan._tcp", 80, &[("rs", "eSCL")]),
        vec![v4(127, 0, 5, 20)],
    );
    let brscan = FakeBrscan::new("mfc-native-scan");
    let h = start_with_mfc(net, &brscan, Vec::new(), |_| {}).await;
    assert_never_bridged(h, &brscan, "native AirScan").await;
}

#[tokio::test]
async fn no_scan_exclusion_applies_to_printer_service_scanners() {
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    announce_mfc_printer_services(&net, vec![v4(127, 0, 5, 20)], Some("T"));
    let brscan = FakeBrscan::new("mfc-no-scan");
    let h = start_with_mfc(net, &brscan, Vec::new(), |c| {
        c.no_scan = vec!["brn3c2af".into()]
    })
    .await;
    assert_never_bridged(h, &brscan, "no_scan").await;
}

#[tokio::test]
async fn scanner_service_without_mdl_uses_the_ty_model() {
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    announce_mfc_scanner_service(
        &net,
        vec![v4(127, 0, 5, 20)],
        &[
            ("mfg", "Brother"),
            ("ty", "Brother MFC-9340CDW"),
            ("feeder", "T"),
        ],
    );
    let brscan = FakeBrscan::new("mfc-no-mdl");
    let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
    wait_until(Duration::from_secs(2), || !brscan.entries().is_empty()).await;
    assert_eq!(
        brscan.entries(),
        vec!["DEVICE=BRN3C2AF4000001 , \"MFC-9340CDW\" , 0x4f9:0x328 , IP-ADDRESS=127.0.5.20 "]
    );
    h.app.shutdown().await;
}

#[tokio::test]
async fn brscan4_receives_its_own_spelling_of_the_model() {
    // Advertised in lower case; brsaneconfig4 would store "Unknown" for it.
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    announce_mfc_scanner_service(
        &net,
        vec![v4(127, 0, 5, 20)],
        &[("mfg", "Brother"), ("mdl", "mfc-9340cdw series")],
    );
    let brscan = FakeBrscan::new("mfc-spelling");
    let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
    wait_until(Duration::from_secs(2), || !brscan.entries().is_empty()).await;
    assert!(
        brscan.entries()[0].contains("\"MFC-9340CDW\""),
        "{:?}",
        brscan.entries()
    );
    h.app.shutdown().await;
}

#[tokio::test]
async fn host_label_outside_brscan4_charset_is_registered_under_a_valid_name() {
    let net = FakeNet::new();
    let host = "Brother MFC's printer.local.";
    net.attach(host, "lan1");
    net.announce(
        host,
        spec(
            "Brother MFC-9340CDW",
            "_scanner._tcp",
            54921,
            &[("mfg", "Brother"), ("mdl", "MFC-9340CDW")],
        ),
        vec![v4(127, 0, 5, 20)],
    );
    let brscan = FakeBrscan::new("mfc-bad-label");
    let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
    wait_until(Duration::from_secs(2), || !brscan.entries().is_empty()).await;
    let entries = brscan.entries();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let name = entries[0]
        .strip_prefix("DEVICE=")
        .and_then(|e| e.split(" ,").next())
        .unwrap();
    assert!(
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        "{name:?}"
    );
    h.app.shutdown().await;
}

#[tokio::test]
async fn routable_ipv4_wins_over_link_local_and_link_local_is_the_fallback() {
    let link_local = v4(169, 254, 3, 4);
    let routable = v4(192, 168, 68, 54);
    for (addrs, expect) in [
        (vec![link_local, routable], "192.168.68.54"),
        (vec![link_local], "169.254.3.4"),
    ] {
        let net = FakeNet::new();
        net.attach(MFC_HOST, "lan1");
        announce_mfc_scanner_service(&net, addrs, &[("mfg", "Brother"), ("mdl", "MFC-9340CDW")]);
        let brscan = FakeBrscan::new(&format!("mfc-link-local-{expect}"));
        let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
        wait_until(Duration::from_secs(2), || !brscan.entries().is_empty()).await;
        assert!(
            brscan.entries()[0].ends_with(&format!("IP-ADDRESS={expect} ")),
            "{:?}",
            brscan.entries()
        );
        h.app.shutdown().await;
    }
}

#[tokio::test]
async fn dual_stack_printer_is_bridged_once_its_ipv4_resolves() {
    let net = FakeNet::new();
    net.attach(MFC_HOST, "lan1");
    let txt = [("mfg", "Brother"), ("mdl", "MFC-9340CDW")];
    let v6: IpAddr = "2001:db8:8::20".parse().unwrap();
    announce_mfc_scanner_service(&net, vec![v6], &txt);
    let brscan = FakeBrscan::new("mfc-dual-stack");
    let h = start_with_mfc(net, &brscan, mfc_brother4(), |_| {}).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(brscan.calls(), "", "IPv6 alone cannot be registered");

    announce_mfc_scanner_service(&h.net, vec![v6, v4(127, 0, 5, 20)], &txt);
    wait_until(Duration::from_secs(2), || !brscan.entries().is_empty()).await;
    assert_eq!(brscan.entries().len(), 1);
    assert!(brscan.entries()[0].ends_with("IP-ADDRESS=127.0.5.20 "));
    h.app.shutdown().await;
}
