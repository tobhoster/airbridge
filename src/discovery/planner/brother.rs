//! Which Brother model a discovered host is, and whether it says it scans.
//!
//! Most Brother MFPs announce `_scanner._tcp`; some firmware (the
//! MFC-9340CDW family) announces only printer services with `Scan=T`.

use super::{DiscoveredHost, IPP, IPPS, LPD, RAW, USB_MDL, USB_MFG, is_true, txt_value};

/// Rebadges verified on real hardware.
const KNOWN_REBADGES: [(&str, &str); 1] = [("Dell MFP E514dw", "DCP-L2540DW")];

const SCANNER: &str = "_scanner._tcp";
/// Printer services that may carry `Scan=T`, in order of preference.
const PRINTER_TYPES: [&str; 4] = [IPP, IPPS, RAW, LPD];
/// TXT keys (lower-cased) of a `_scanner._tcp` service.
const SCANNER_KEYS: (&str, &str) = ("mfg", "mdl");
const MANUFACTURER: &str = "Brother";

/// What a host advertises about its scanner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ScanAd<'a> {
    pub mfg: &'a str,
    pub mdl: &'a str,
}

/// The host's `_scanner._tcp` service, else a printer service with `Scan=T`.
/// `None` when the host does not say it scans. A missing or empty `mfg`/`mdl`
/// falls back to the host's `usb_MFG`/`usb_MDL`.
pub(super) fn scan_advertisement<'a>(host: &DiscoveredHost<'a>) -> Option<ScanAd<'a>> {
    let (service, (mfg_key, mdl_key)) = match host.of(SCANNER) {
        Some(scanner) => (scanner, SCANNER_KEYS),
        None => (scanning_printer(host)?, (USB_MFG, USB_MDL)),
    };
    let field = |own: &str, usb: &str| {
        txt_value(service, own)
            .or_else(|| host.txt(usb))
            .unwrap_or("")
    };
    Some(ScanAd {
        mfg: field(mfg_key, USB_MFG),
        mdl: field(mdl_key, USB_MDL),
    })
}

/// The Brother model to hand brscan4, as advertised (brscan4 has the final
/// say on spelling and support). `None` for anything that is not a Brother.
pub(super) fn brother_model(
    ad: &ScanAd,
    display: &str,
    map: &[(String, String)],
) -> Option<String> {
    let rebadged = rebadge(map, |from| from.eq_ignore_ascii_case(display))
        .or_else(|| rebadge(map, |from| eq_joined_ignore_case(from, ad.mfg, ad.mdl)));
    if let Some(model) = rebadged {
        return Some(model.to_owned());
    }
    let is_brother = ad.mfg.eq_ignore_ascii_case(MANUFACTURER)
        || strip_prefix_ignore_case(display, MANUFACTURER).is_some();
    if !is_brother {
        return None;
    }
    let model = bare_model(ad.mdl, display);
    (!model.is_empty()).then(|| model.to_owned())
}

fn scanning_printer<'a>(host: &DiscoveredHost<'a>) -> Option<&'a super::Resolved> {
    PRINTER_TYPES.iter().find_map(|ty| {
        host.services()
            .find(|r| r.ty == *ty && txt_value(r, "scan").is_some_and(is_true))
    })
}

/// Configured rebadges first, then the built-in ones.
fn rebadge(map: &[(String, String)], matches: impl Fn(&str) -> bool) -> Option<&str> {
    map.iter()
        .map(|(from, to)| (from.as_str(), to.as_str()))
        .chain(KNOWN_REBADGES)
        .find(|(from, _)| matches(from))
        .map(|(_, to)| to)
}

/// `mdl`, or the display name when there is none, without the `Brother`
/// prefix and the ` series` suffix, both ignoring case (`Brother DCP-L3510CDW series`).
fn bare_model<'a>(mdl: &'a str, display: &'a str) -> &'a str {
    let name = match mdl.trim() {
        "" => display.trim(),
        m => m,
    };
    let name = strip_prefix_ignore_case(name, MANUFACTURER).map_or(name, str::trim_start);
    strip_suffix_ignore_case(name, " series")
        .unwrap_or(name)
        .trim_end()
}

/// `text` equals `"{first} {second}"`, ignoring ASCII case.
fn eq_joined_ignore_case(text: &str, first: &str, second: &str) -> bool {
    strip_prefix_ignore_case(text, first)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|rest| rest.eq_ignore_ascii_case(second))
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

fn strip_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let (rest, tail) = text.split_at_checked(text.len().checked_sub(suffix.len())?)?;
    tail.eq_ignore_ascii_case(suffix).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ad<'a>(mfg: &'a str, mdl: &'a str) -> ScanAd<'a> {
        ScanAd { mfg, mdl }
    }

    #[test]
    fn model_comes_from_mdl_or_the_display_name() {
        let none: &[(String, String)] = &[];
        let model = |a: ScanAd, display: &str| brother_model(&a, display, none);
        assert_eq!(
            model(ad("Brother", ""), "Brother MFC-9340CDW").as_deref(),
            Some("MFC-9340CDW")
        );
        assert_eq!(
            model(ad("", ""), "BROTHER MFC-9340CDW").as_deref(),
            Some("MFC-9340CDW")
        );
        assert_eq!(
            model(ad("Brother", "DCP-L3510CDW series"), "x").as_deref(),
            Some("DCP-L3510CDW")
        );
        assert_eq!(
            model(ad("Brother", "MFC-9340CDW SERIES"), "x").as_deref(),
            Some("MFC-9340CDW")
        );
        assert_eq!(
            model(ad("brother", "BROTHER mfc-9340cdw"), "x").as_deref(),
            Some("mfc-9340cdw")
        );
        assert_eq!(model(ad("Brother", ""), "Brother").as_deref(), None);
        assert_eq!(model(ad("HP", "ENVY 6000"), "HP ENVY 6000"), None);
    }

    #[test]
    fn rebadges_match_the_display_name_or_mfg_and_mdl() {
        let configured = [("Acme Scan 1".to_owned(), "ADS-2600We".to_owned())];
        let model = |a: ScanAd, display: &str| brother_model(&a, display, &configured);
        assert_eq!(
            model(ad("Dell", "MFP E514dw"), "printer").as_deref(),
            Some("DCP-L2540DW")
        );
        assert_eq!(
            model(ad("", ""), "dell mfp e514DW").as_deref(),
            Some("DCP-L2540DW")
        );
        assert_eq!(
            model(ad("ACME", "scan 1"), "x").as_deref(),
            Some("ADS-2600We")
        );
        assert_eq!(model(ad("Acme", "Scan 2"), "x"), None);
    }
}
