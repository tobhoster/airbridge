//! Turns the registry into a [`Plan`]: per host, whether to bridge it as a
//! Brother scanner, as a printer, or why not.

mod brother;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, btree_map};
use std::net::{IpAddr, Ipv4Addr};

use super::brscan::is_device_name;
use super::{BrotherTarget, DiscoveryConfig, Plan, PrinterTarget, Registry, host_label};
use crate::mdns::Resolved;

const USCAN: &str = "_uscan._tcp";
const USCANS: &str = "_uscans._tcp";
const IPP: &str = "_ipp._tcp";
const IPPS: &str = "_ipps._tcp";
const RAW: &str = "_pdl-datastream._tcp";
const LPD: &str = "_printer._tcp";
/// Services CUPS can print through, in order of preference.
const PRINT_PATHS: [&str; 3] = [RAW, IPP, LPD];
/// CUPS queue names are at most 127 bytes.
const MAX_NAME_LEN: usize = 127;
/// TXT keys (lower-cased) from a printer's IEEE 1284 device id.
const USB_MFG: &str = "usb_mfg";
const USB_MDL: &str = "usb_mdl";
const USB_CMD: &str = "usb_cmd";
const NAME_COLLISION: &str = "host name collides with another device after sanitising for brscan4";

/// Why a device seen on the LAN is not bridged for a role.
type SkipReason = Cow<'static, str>;

pub fn plan(
    reg: &Registry,
    cfg: &DiscoveryConfig,
    brscan_model: &dyn Fn(&str) -> Option<String>,
) -> Plan {
    let hosts = || {
        reg.hosts
            .iter()
            .filter(|(name, _)| !name.eq_ignore_ascii_case(&cfg.own_host))
    };
    let planner = Planner {
        cfg,
        brscan_model,
        verbatim_names: hosts()
            .map(|(name, _)| host_label(name))
            .filter(|label| is_verbatim_brscan_name(label))
            .collect(),
    };
    let mut plan = Plan::default();
    for (name, services) in hosts() {
        planner.add(&mut plan, &DiscoveredHost::new(name, services));
    }
    plan
}

/// One mDNS host as the planner sees it, borrowed from the registry.
struct DiscoveredHost<'a> {
    /// e.g. `BRN3C2AF4000001.local.`
    name: &'a str,
    label: &'a str,
    services: &'a BTreeMap<String, Resolved>,
    /// The `ty` TXT, else the first instance name, else the label.
    display: &'a str,
    ipv4: Option<Ipv4Addr>,
}

impl<'a> DiscoveredHost<'a> {
    fn new(name: &'a str, services: &'a BTreeMap<String, Resolved>) -> Self {
        let label = host_label(name);
        let mut host = Self {
            name,
            label,
            services,
            display: label,
            ipv4: None,
        };
        host.display = host
            .txt("ty")
            .or_else(|| host.services().next().map(|r| r.instance.as_str()))
            .unwrap_or(label);
        host.ipv4 = preferred_ipv4(host.addrs());
        host
    }

    fn services(&self) -> btree_map::Values<'a, String, Resolved> {
        self.services.values()
    }

    fn of(&self, ty: &str) -> Option<&'a Resolved> {
        self.services().find(|r| r.ty == ty)
    }

    /// The first non-empty value of `key` across the host's services.
    fn txt(&self, key: &str) -> Option<&'a str> {
        self.services().find_map(|r| txt_value(r, key))
    }

    fn addrs(&self) -> impl Iterator<Item = IpAddr> + 'a {
        self.services().flat_map(|r| r.addrs.iter().copied())
    }

    fn speaks_airscan(&self) -> bool {
        self.of(USCAN).or_else(|| self.of(USCANS)).is_some()
    }

    fn speaks_airprint(&self) -> bool {
        self.services().any(|r| {
            (r.ty == IPP || r.ty == IPPS) && txt_value(r, "urf").is_some_and(|u| u != "none")
        })
    }

    /// Matches a `no_scan`/`no_print` pattern by host, label, name or IP.
    fn excluded_by(&self, patterns: &[String]) -> bool {
        if patterns.iter().all(String::is_empty) {
            return false;
        }
        let ips: Vec<String> = self.addrs().map(|a| a.to_string()).collect();
        let mut hay = vec![self.name, self.label, self.display];
        hay.extend(ips.iter().map(String::as_str));
        matches_any(patterns, &hay)
    }

    fn print_service(&self) -> Option<&'a Resolved> {
        PRINT_PATHS.iter().find_map(|ty| self.of(ty))
    }

    /// IEEE 1284 device id from the printer TXT, for CUPS driver matching.
    fn device_id(&self) -> String {
        let field = |key| self.txt(key).unwrap_or("");
        format!(
            "MFG:{};MDL:{};CMD:{};",
            field(USB_MFG),
            field(USB_MDL),
            field(USB_CMD)
        )
    }
}

struct Planner<'a> {
    cfg: &'a DiscoveryConfig,
    /// brscan4's spelling of a model; `None` when brscan4 cannot drive it.
    brscan_model: &'a dyn Fn(&str) -> Option<String>,
    /// Host labels brsaneconfig4 accepts as they are. Each one owns that
    /// name, so another host's sanitised label can never take it over.
    verbatim_names: BTreeSet<&'a str>,
}

impl Planner<'_> {
    fn add(&self, plan: &mut Plan, host: &DiscoveredHost) {
        if host.speaks_airscan() {
            plan.native_scanner_ips.extend(host.addrs());
        }
        match self.scanner(host) {
            Some(Ok(target)) if self.name_taken(plan, host, &target.name) => {
                plan.skip(host.name, "scanner", NAME_COLLISION);
            }
            Some(Ok(target)) => plan.brother.push(target),
            Some(Err(reason)) => plan.skip(host.name, "scanner", &reason),
            None => {}
        }
        match self.printer(host) {
            Some(Ok(target)) => plan.printers.push(target),
            Some(Err(reason)) => plan.skip(host.name, "printer", &reason),
            None => {}
        }
    }

    /// `name` already belongs to an earlier target, or is another host's
    /// verbatim label that this host only reached by sanitising its own.
    fn name_taken(&self, plan: &Plan, host: &DiscoveredHost, name: &str) -> bool {
        plan.brother.iter().any(|t| t.name == name)
            || (name != host.label && self.verbatim_names.contains(name))
    }

    /// `None` when the host does not say it scans.
    fn scanner(&self, host: &DiscoveredHost) -> Option<Result<BrotherTarget, SkipReason>> {
        let ad = brother::scan_advertisement(host)?;
        Some(self.brother_target(host, &ad))
    }

    fn brother_target(
        &self,
        host: &DiscoveredHost,
        ad: &brother::ScanAd,
    ) -> Result<BrotherTarget, SkipReason> {
        if host.speaks_airscan() {
            return Err("already speaks AirScan".into());
        }
        if host.excluded_by(&self.cfg.no_scan) {
            return Err("excluded from scanning by configuration".into());
        }
        let advertised = brother::brother_model(ad, host.display, &self.cfg.model_map)
            .ok_or_else(|| format!("no network scan driver for {}", host.display))?;
        let ip = host.ipv4.ok_or("no IPv4 address")?;
        let model = (self.brscan_model)(&advertised)
            .ok_or_else(|| format!("brscan4 does not support {advertised}"))?;
        let name = brscan_name(host.label);
        if name.is_empty() {
            return Err("host name unusable for brscan4".into());
        }
        Ok(BrotherTarget {
            name: name.into_owned(),
            model,
            ip,
            display: host.display.to_owned(),
        })
    }

    /// `None` when the host offers no service CUPS can print through.
    fn printer(&self, host: &DiscoveredHost) -> Option<Result<PrinterTarget, SkipReason>> {
        let service = host.print_service()?;
        Some(self.printer_target(host, service))
    }

    fn printer_target(
        &self,
        host: &DiscoveredHost,
        service: &Resolved,
    ) -> Result<PrinterTarget, SkipReason> {
        if host.speaks_airprint() {
            return Err("already speaks AirPrint".into());
        }
        if host.excluded_by(&self.cfg.no_print) {
            return Err("excluded by configuration".into());
        }
        let ip = host.ipv4.ok_or("no IPv4 address")?;
        Ok(PrinterTarget {
            queue: sanitize_name(host.display),
            display: host.display.to_owned(),
            uri: print_uri(service, ip),
            device_id: host.device_id(),
            color: host.txt("color").is_some_and(is_true),
        })
    }
}

fn print_uri(service: &Resolved, ip: Ipv4Addr) -> String {
    let rp = txt_value(service, "rp").unwrap_or("");
    match service.ty.as_str() {
        RAW => format!("socket://{ip}:{}", service.port),
        IPP => format!("ipp://{ip}:{}/{rp}", service.port),
        _ => format!("lpd://{ip}/{rp}"),
    }
}

/// The brsaneconfig4 device name for a host label: the label itself when
/// brsaneconfig4 accepts it, so an existing registration keeps its name;
/// otherwise the sanitised label.
fn brscan_name(label: &str) -> Cow<'_, str> {
    if is_verbatim_brscan_name(label) {
        Cow::Borrowed(label)
    } else {
        Cow::Owned(sanitize_name(label))
    }
}

fn is_verbatim_brscan_name(label: &str) -> bool {
    label.len() <= MAX_NAME_LEN && is_device_name(label)
}

/// `name` reduced to `[A-Za-z0-9_-]` without leading, trailing or repeated
/// `_`: CUPS queue names and brsaneconfig4 device names accept nothing else.
fn sanitize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len().min(MAX_NAME_LEN));
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' {
            c
        } else {
            '_'
        };
        if c == '_' && (out.is_empty() || out.ends_with('_')) {
            continue;
        }
        if out.len() == MAX_NAME_LEN {
            return out;
        }
        out.push(c);
    }
    out.truncate(out.trim_end_matches('_').len());
    out
}

/// A TXT value, `None` when missing or empty. Keys are lower-cased.
fn txt_value<'a>(service: &'a Resolved, key: &str) -> Option<&'a str> {
    service
        .txt
        .get(key)
        .map(String::as_str)
        .filter(|v| !v.is_empty())
}

/// A Bonjour TXT boolean (`Color=T`, `Scan=T`).
fn is_true(value: &str) -> bool {
    value.eq_ignore_ascii_case("T")
}

/// Routable before link-local (a device that also holds a 169.254/16
/// address is not reachable there), then the lowest.
fn preferred_ipv4(addrs: impl Iterator<Item = IpAddr>) -> Option<Ipv4Addr> {
    addrs
        .filter_map(|a| match a {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })
        .min_by_key(|v4| (v4.is_link_local(), *v4))
}

fn matches_any(patterns: &[String], haystacks: &[&str]) -> bool {
    patterns.iter().filter(|p| !p.is_empty()).any(|p| {
        let p = p.to_ascii_lowercase();
        haystacks
            .iter()
            .any(|h| h.to_ascii_lowercase().contains(&p))
    })
}

impl Plan {
    fn skip(&mut self, host: &str, role: &str, reason: &str) {
        self.skipped
            .push((host.to_owned(), format!("{role}: {reason}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdns::MdnsEvent;

    const HOST: &str = "BRN3C2AF4000001.local.";

    fn service(ty: &str, txt: &[(&str, &str)], addrs: &[&str]) -> Resolved {
        Resolved {
            ty: ty.into(),
            instance: "Brother MFC-9340CDW".into(),
            fullname: format!("Brother MFC-9340CDW.{ty}.local."),
            host: HOST.into(),
            addrs: addrs.iter().map(|a| a.parse().unwrap()).collect(),
            port: 631,
            txt: txt
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), (*v).to_owned()))
                .collect(),
        }
    }

    /// `service` announced by another host (full names are per host).
    fn on(host: &str, mut service: Resolved) -> Resolved {
        service.fullname = format!("{host}{}", service.ty);
        service.host = host.into();
        service
    }

    fn registry(services: Vec<Resolved>) -> Registry {
        let mut reg = Registry::default();
        for s in services {
            reg.apply(&MdnsEvent::Resolved(s));
        }
        reg
    }

    fn plan_with_brscan4(reg: &Registry) -> Plan {
        plan(reg, &DiscoveryConfig::default(), &|m| {
            m.eq_ignore_ascii_case("MFC-9340CDW")
                .then(|| "MFC-9340CDW".to_owned())
        })
    }

    fn mfc_ipp(scan: &str, addrs: &[&str]) -> Resolved {
        service(
            IPP,
            &[
                ("ty", "Brother MFC-9340CDW"),
                ("usb_MFG", "Brother"),
                ("usb_MDL", "mfc-9340cdw"),
                ("URF", "W8,SRGB24,RS600"),
                ("Scan", scan),
            ],
            addrs,
        )
    }

    #[test]
    fn scan_true_on_a_printer_service_makes_a_brother_scanner() {
        let reg = registry(vec![mfc_ipp("T", &["169.254.3.4", "172.16.9.20"])]);
        let plan = plan_with_brscan4(&reg);
        assert_eq!(
            plan.brother,
            vec![BrotherTarget {
                name: "BRN3C2AF4000001".into(),
                model: "MFC-9340CDW".into(),
                ip: Ipv4Addr::new(172, 16, 9, 20),
                display: "Brother MFC-9340CDW".into(),
            }]
        );
        assert_eq!(
            plan.skipped,
            vec![(
                HOST.to_owned(),
                "printer: already speaks AirPrint".to_owned()
            )]
        );
    }

    #[test]
    fn printer_services_without_scan_true_are_not_scanners() {
        for scan in ["F", ""] {
            let plan = plan_with_brscan4(&registry(vec![mfc_ipp(scan, &["172.16.9.20"])]));
            assert!(plan.brother.is_empty(), "Scan={scan}");
            assert_eq!(plan.skipped.len(), 1, "only the printer decision");
        }
    }

    #[test]
    fn scanner_service_wins_and_empty_mdl_falls_back() {
        let scanner = service("_scanner._tcp", &[("mfg", "Brother"), ("mdl", "")], &[]);
        let reg = registry(vec![scanner, mfc_ipp("F", &["172.16.9.20"])]);
        let host = DiscoveredHost::new(HOST, &reg.hosts[HOST]);
        assert_eq!(
            brother::scan_advertisement(&host),
            Some(brother::ScanAd {
                mfg: "Brother",
                mdl: "mfc-9340cdw"
            })
        );
    }

    #[test]
    fn native_airscan_and_ipv6_only_hosts_are_skipped_with_a_reason() {
        let uscan = service(USCAN, &[], &["172.16.9.20"]);
        let plan = plan_with_brscan4(&registry(vec![uscan, mfc_ipp("T", &["172.16.9.20"])]));
        assert!(plan.brother.is_empty());
        assert!(plan.skipped.contains(&(
            HOST.to_owned(),
            "scanner: already speaks AirScan".to_owned()
        )));

        let plan = plan_with_brscan4(&registry(vec![mfc_ipp("T", &["2001:db8::20"])]));
        assert!(
            plan.skipped
                .contains(&(HOST.to_owned(), "scanner: no IPv4 address".to_owned()))
        );
    }

    #[test]
    fn sanitize_name_keeps_only_what_brsaneconfig4_and_cups_accept() {
        assert_eq!(sanitize_name("HP LaserJet P2055dn"), "HP_LaserJet_P2055dn");
        assert_eq!(sanitize_name("__Bob's  printer__"), "Bob_s_printer");
        assert_eq!(sanitize_name("caf\u{e9}-1"), "caf_-1");
        assert_eq!(sanitize_name("'''"), "");
        let long = format!("{}_{}", "a".repeat(126), "b".repeat(10));
        assert_eq!(sanitize_name(&long), format!("{}_", "a".repeat(126)));
        assert_eq!(
            sanitize_name(&format!("{}_", "a".repeat(126))),
            "a".repeat(126)
        );
    }

    #[test]
    fn labels_brsaneconfig4_accepts_are_kept_verbatim() {
        let host = "_brn__1.local.";
        let plan = plan_with_brscan4(&registry(vec![on(host, mfc_ipp("T", &["172.16.9.20"]))]));
        let names: Vec<&str> = plan.brother.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["_brn__1"],
            "an existing registration keeps its name"
        );
    }

    #[test]
    fn hosts_whose_labels_sanitise_to_one_brscan4_name_bridge_only_one() {
        let collision =
            "scanner: host name collides with another device after sanitising for brscan4";
        for (real, other) in [
            ("BRN3C2AF4000001.local.", "BRN3C2AF4000001 .local."),
            ("a b.local.", "a'b.local."),
        ] {
            let plan = plan_with_brscan4(&registry(vec![
                on(real, mfc_ipp("T", &["172.16.9.20"])),
                on(other, mfc_ipp("T", &["172.16.9.21"])),
            ]));
            let targets: Vec<(&str, Ipv4Addr)> = plan
                .brother
                .iter()
                .map(|t| (t.name.as_str(), t.ip))
                .collect();
            assert_eq!(
                targets,
                [(
                    sanitize_name(host_label(real)).as_str(),
                    Ipv4Addr::new(172, 16, 9, 20)
                )],
                "{real} keeps the name"
            );
            let scanner_skips: Vec<&(String, String)> = plan
                .skipped
                .iter()
                .filter(|(_, r)| r.starts_with("scanner:"))
                .collect();
            assert_eq!(scanner_skips, [&(other.to_owned(), collision.to_owned())]);
        }
    }
}
