//! What is on the LAN and what airbridge should do about it.
//!
//! Rules: a device that already speaks AirScan (`_uscan._tcp`) or AirPrint
//! (`_ipp._tcp` with a `URF` key) is never bridged for that role. Everything
//! is keyed by mDNS host name, so a DHCP address change updates the target
//! instead of creating a second device.

pub mod brscan;
pub mod cups;
mod planner;
pub mod scanners;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use crate::mdns::{MdnsEvent, Resolved};

pub use planner::plan;

#[derive(Default, Debug)]
pub struct Registry {
    /// host -> fullname -> service
    hosts: BTreeMap<String, BTreeMap<String, Resolved>>,
}

impl Registry {
    /// Nothing on the LAN has resolved.
    pub fn is_empty(&self) -> bool {
        self.hosts.is_empty()
    }

    /// Returns true if anything changed.
    pub fn apply(&mut self, event: &MdnsEvent) -> bool {
        match event {
            MdnsEvent::Resolved(r) => {
                // A service that moved to another host record (rare) must not linger.
                let mut changed = false;
                for (host, services) in &mut self.hosts {
                    if *host != r.host && services.remove(&r.fullname).is_some() {
                        changed = true;
                    }
                }
                let slot = self.hosts.entry(r.host.clone()).or_default();
                if slot.get(&r.fullname) != Some(r) {
                    slot.insert(r.fullname.clone(), r.clone());
                    changed = true;
                }
                self.hosts.retain(|_, s| !s.is_empty());
                changed
            }
            MdnsEvent::Removed { fullname, .. } => {
                let mut changed = false;
                for services in self.hosts.values_mut() {
                    changed |= services.remove(fullname).is_some();
                }
                self.hosts.retain(|_, s| !s.is_empty());
                changed
            }
            MdnsEvent::NameChanged { .. } => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiscoveryConfig {
    /// Our own mDNS host; never bridge ourselves.
    pub own_host: String,
    /// Case-insensitive substrings of host, name or IP: never bridge as scanner.
    pub no_scan: Vec<String>,
    /// Same, for printing.
    pub no_print: Vec<String>,
    /// Rebadged models: advertised name -> Brother model (e.g. Dell MFP E514dw -> DCP-L2540DW).
    pub model_map: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrotherTarget {
    /// brsaneconfig4 friendly name: the mDNS host label, reduced to the
    /// characters brsaneconfig4 accepts.
    pub name: String,
    /// brscan4's own spelling of the model.
    pub model: String,
    pub ip: Ipv4Addr,
    /// Name to announce, e.g. "Dell MFP E514dw".
    pub display: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrinterTarget {
    pub queue: String,
    pub display: String,
    pub uri: String,
    pub device_id: String,
    /// Announced as a color printer (Bonjour TXT `Color=T`).
    pub color: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub brother: Vec<BrotherTarget>,
    pub printers: Vec<PrinterTarget>,
    /// Addresses of devices that already speak AirScan.
    pub native_scanner_ips: BTreeSet<IpAddr>,
    /// (host, reason) for devices seen but not bridged, for the status page.
    pub skipped: Vec<(String, String)>,
}

pub fn host_label(host: &str) -> &str {
    host.trim_end_matches('.')
        .trim_end_matches(".local")
        .split('.')
        .next()
        .unwrap_or(host)
}
