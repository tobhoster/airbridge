//! What a SANE device can do, expressed in eSCL terms, and how an eSCL ticket
//! maps back onto SANE option values.

use crate::backend::{Constraint, DeviceInfo, OptDesc, OptType, OptValue, Session, Unit};

pub const MM_PER_INCH: f64 = 25.4;
/// eSCL geometry unit: 1/300 inch.
pub const UNITS_PER_INCH: f64 = 300.0;
/// US Letter and US Legal width in eSCL units (8.5 in × 300).
const LETTER_WIDTH: u32 = 2550;
/// Strictly above ISO A4 width (210 mm ≈ 2480.3 units, with rounding slack).
/// Scanners reporting a SANE max width between here and `LETTER_WIDTH` —
/// notably brscan4's 211.9 mm (2503), which is 8.5 in minus 2 mm unprintable
/// edge margins — physically take Letter/Legal paper. Advertising 2503 makes
/// macOS Image Capture drop US Letter and US Legal from its feeder sizes and
/// fall back to A4 (297 mm: too long for Letter, cuts off Legal).
const ABOVE_A4_WIDTH: u32 = 2485;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputSource {
    Platen,
    Feeder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Gray8,
    Rgb24,
}

impl ColorMode {
    pub fn escl(self) -> &'static str {
        match self {
            Self::Gray8 => "Grayscale8",
            Self::Rgb24 => "RGB24",
        }
    }
    pub fn channels(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Rgb24 => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub device: DeviceInfo,
    /// SANE `source` value per eSCL input; `None` when the device has no
    /// source option (single-source flatbed).
    pub platen: Option<Option<String>>,
    pub feeder: Option<Option<String>>,
    /// SANE `source` value that scans both sides of each sheet. eSCL makes
    /// duplex an option of the feeder, so it is only set alongside one.
    pub adf_duplex: Option<String>,
    pub gray_mode: Option<String>,
    pub color_mode: Option<String>,
    pub resolutions: Vec<u32>,
    /// Maximum area in 1/300 inch.
    pub max_width: u32,
    pub max_height: u32,
    pub geometry_unit: Unit,
}

const STANDARD_RESOLUTIONS: [u32; 9] = [75, 100, 150, 200, 300, 400, 600, 1200, 2400];

fn find<'a>(opts: &'a [OptDesc], name: &str) -> Option<&'a OptDesc> {
    opts.iter().find(|o| o.name == name)
}

fn strings(o: Option<&OptDesc>) -> Vec<String> {
    match o.map(|o| &o.constraint) {
        Some(Constraint::Strings(s)) => s.clone(),
        _ => Vec::new(),
    }
}

/// A gray mode that yields real 8-bit gray. Brother's "Gray[Error Diffusion]"
/// is dithered 1-bit and must never win over "True Gray".
pub fn pick_gray(modes: &[String]) -> Option<String> {
    let dithered = |m: &str| {
        let l = m.to_ascii_lowercase();
        l.contains("diffusion") || l.contains("halftone") || l.contains("dither")
    };
    let rank = |m: &String| -> Option<u8> {
        let l = m.to_ascii_lowercase();
        if l == "true gray" || l == "true grey" {
            Some(0)
        } else if l == "gray" || l == "grey" || l == "grayscale" {
            Some(1)
        } else if (l.contains("gray") || l.contains("grey")) && !dithered(m) {
            Some(2)
        } else if l.contains("gray") || l.contains("grey") {
            Some(3)
        } else {
            None
        }
    };
    modes
        .iter()
        .filter_map(|m| rank(m).map(|r| (r, m)))
        .min_by_key(|(r, _)| *r)
        .map(|(_, m)| m.clone())
}

pub fn pick_color(modes: &[String]) -> Option<String> {
    modes
        .iter()
        .find(|m| m.eq_ignore_ascii_case("color"))
        .or_else(|| {
            modes
                .iter()
                .find(|m| m.to_ascii_lowercase().contains("color"))
        })
        .cloned()
}

/// What a SANE `source` value scans from, and whether it scans both sides.
fn classify_source(name: &str) -> Option<(InputSource, bool)> {
    let l = name.to_ascii_lowercase();
    if l.contains("duplex") {
        // brscan4 "Automatic Document Feeder(left aligned,Duplex)", hpaio "Duplex".
        Some((InputSource::Feeder, true))
    } else if l.contains("adf") || l.contains("feeder") || l.contains("automatic document") {
        Some((InputSource::Feeder, false))
    } else if l.contains("flatbed") || l.contains("platen") || l == "normal" {
        Some((InputSource::Platen, false))
    } else {
        None
    }
}

fn to_units(value: f64, unit: Unit, dpi: f64) -> u32 {
    let inches = match unit {
        Unit::Pixel => value / dpi.max(1.0),
        _ => value / MM_PER_INCH,
    };
    (inches * UNITS_PER_INCH).round().max(0.0) as u32
}

impl Profile {
    /// Derive a profile from a device's option list. `None` when the device
    /// cannot produce gray or color images (e.g. a webcam).
    pub fn from_options(device: DeviceInfo, opts: &[OptDesc]) -> Option<Self> {
        let modes = strings(find(opts, "mode"));
        let (gray_mode, color_mode) = if modes.is_empty() {
            (Some(String::new()), None)
        } else {
            (pick_gray(&modes), pick_color(&modes))
        };
        if gray_mode.is_none() && color_mode.is_none() {
            return None;
        }
        let resolutions: Vec<u32> = match find(opts, "resolution").map(|o| &o.constraint) {
            Some(Constraint::Words(w)) => {
                let mut v: Vec<u32> = w
                    .iter()
                    .map(|r| r.round() as u32)
                    .filter(|r| *r > 0)
                    .collect();
                v.sort_unstable();
                v.dedup();
                v
            }
            Some(Constraint::Range { min, max, .. }) => STANDARD_RESOLUTIONS
                .iter()
                .copied()
                .filter(|r| f64::from(*r) >= *min && f64::from(*r) <= *max)
                .collect(),
            _ => vec![300],
        };
        if resolutions.is_empty() {
            return None;
        }
        let sources = strings(find(opts, "source"));
        let pick = |kind| {
            sources
                .iter()
                .find(|s| classify_source(s) == Some(kind))
                .cloned()
        };
        let (platen, feeder, adf_duplex) = if sources.is_empty() {
            (Some(None), None, None)
        } else {
            let feeder = pick((InputSource::Feeder, false));
            // brscan4 lists "left aligned" before "centrally aligned" for
            // both, so the first duplex source matches the first simplex one.
            let adf_duplex = feeder
                .as_ref()
                .and_then(|_| pick((InputSource::Feeder, true)));
            (
                pick((InputSource::Platen, false)).map(Some),
                feeder.map(Some),
                adf_duplex,
            )
        };
        if platen.is_none() && feeder.is_none() {
            return None;
        }
        let br = |name: &str| match find(opts, name) {
            Some(OptDesc {
                constraint: Constraint::Range { max, .. },
                unit,
                ..
            }) => Some((*max, *unit)),
            _ => None,
        };
        let ref_dpi = f64::from(
            resolutions
                .iter()
                .copied()
                .find(|r| *r >= 300)
                .unwrap_or(resolutions[0]),
        );
        let (raw_width, max_height, geometry_unit) = match (br("br-x"), br("br-y")) {
            (Some((x, ux)), Some((y, uy))) => {
                (to_units(x, ux, ref_dpi), to_units(y, uy, ref_dpi), ux)
            }
            // No geometry options: assume US Letter.
            _ => (LETTER_WIDTH, 3300, Unit::None),
        };
        let max_width = if (ABOVE_A4_WIDTH..LETTER_WIDTH).contains(&raw_width) {
            LETTER_WIDTH
        } else {
            raw_width
        };
        Some(Self {
            device,
            platen,
            feeder,
            adf_duplex,
            gray_mode,
            color_mode,
            resolutions,
            max_width,
            max_height,
            geometry_unit,
        })
    }

    /// The feeder can scan both sides of each sheet.
    pub fn duplex(&self) -> bool {
        self.adf_duplex.is_some()
    }

    pub fn sources(&self) -> impl Iterator<Item = InputSource> + '_ {
        [
            (InputSource::Platen, &self.platen),
            (InputSource::Feeder, &self.feeder),
        ]
        .into_iter()
        .filter(|(_, s)| s.is_some())
        .map(|(k, _)| k)
    }

    pub fn color_modes(&self) -> Vec<ColorMode> {
        let mut v = Vec::new();
        if self.gray_mode.is_some() {
            v.push(ColorMode::Gray8);
        }
        if self.color_mode.is_some() {
            v.push(ColorMode::Rgb24);
        }
        v
    }

    fn sane_mode(&self, mode: ColorMode) -> Option<&str> {
        match mode {
            ColorMode::Gray8 => self.gray_mode.as_deref(),
            ColorMode::Rgb24 => self.color_mode.as_deref(),
        }
        .filter(|m| !m.is_empty())
    }
}

/// A validated scan request, ready to apply to a session.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRequest {
    pub source: InputSource,
    /// Both sides of each sheet (feeder only).
    pub duplex: bool,
    pub color: ColorMode,
    pub resolution: u32,
    /// x, y, width, height in 1/300 inch.
    pub region: (u32, u32, u32, u32),
}

fn number_option(opts: &[OptDesc], name: &str) -> bool {
    find(opts, name).is_some_and(|o| o.active && matches!(o.ty, OptType::Int | OptType::Fixed))
}

/// Apply a request to an open session. Order matters: source first (it can
/// change the other options' ranges), then mode, resolution and geometry.
pub fn apply(
    profile: &Profile,
    session: &mut dyn Session,
    req: &PageRequest,
) -> Result<(), crate::backend::BackendError> {
    let source = match (req.source, req.duplex) {
        (InputSource::Platen, _) => profile.platen.clone().flatten(),
        (InputSource::Feeder, false) => profile.feeder.clone().flatten(),
        (InputSource::Feeder, true) => profile.adf_duplex.clone(),
    };
    if let Some(source) = &source {
        session.set("source", &OptValue::Str(source.clone()))?;
    }
    let mode = profile.sane_mode(req.color);
    if let Some(mode) = mode {
        session.set("mode", &OptValue::Str(mode.to_owned()))?;
    }
    let opts = session.options();
    if number_option(&opts, "resolution") {
        session.set("resolution", &OptValue::Number(f64::from(req.resolution)))?;
    }
    // Reload after setting resolution in case pixel-unit geometry ranges changed.
    let opts = session.options();
    let (x, y, w, h) = req.region;
    let conv = |units: u32| -> f64 {
        let inches = f64::from(units) / UNITS_PER_INCH;
        match profile.geometry_unit {
            Unit::Pixel => inches * f64::from(req.resolution),
            _ => inches * MM_PER_INCH,
        }
    };
    let range = |name: &str| match find(&opts, name).map(|o| &o.constraint) {
        Some(Constraint::Range { min, max, quant }) => Some((*min, *max, *quant)),
        _ => None,
    };
    let mut set_axis = |tl: &str, br: &str, start: u32, end: u32| -> Result<(f64, f64), _> {
        let mut hi = conv(end);
        if let Some((min, max, _)) = range(br) {
            hi = hi.clamp(min, max);
        }
        let mut lo = conv(start);
        if let Some((min, max, quant)) = range(tl) {
            lo = lo.clamp(min, max);
            if lo >= hi && max > min {
                let step = if quant > 0.0 { quant } else { 0.1 };
                lo = (hi - step).max(min);
            }
        }
        if number_option(&opts, tl) {
            session.set(tl, &OptValue::Number(lo))?;
        }
        if number_option(&opts, br) {
            session.set(br, &OptValue::Number(hi))?;
        }
        Ok((lo, hi))
    };
    let (tl_x, br_x) = set_axis("tl-x", "br-x", x, x + w)?;
    let (tl_y, br_y) = set_axis("tl-y", "br-y", y, y + h)?;
    tracing::debug!(
        ?source,
        ?mode,
        dpi = req.resolution,
        tl_x,
        tl_y,
        br_x,
        br_y,
        "applied SANE options"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn true_gray_beats_dithered_gray() {
        let modes = s(&[
            "Black & White",
            "Gray[Error Diffusion]",
            "True Gray",
            "24bit Color[Fast]",
        ]);
        assert_eq!(pick_gray(&modes).as_deref(), Some("True Gray"));
        assert_eq!(pick_color(&modes).as_deref(), Some("24bit Color[Fast]"));
    }

    #[test]
    fn plain_gray_and_lineart() {
        assert_eq!(
            pick_gray(&s(&["Lineart", "Gray", "Color"])).as_deref(),
            Some("Gray")
        );
        assert_eq!(pick_gray(&s(&["Lineart", "Color"])), None);
    }

    #[test]
    fn dithered_gray_is_last_resort() {
        assert_eq!(
            pick_gray(&s(&["Gray[Error Diffusion]", "Color"])).as_deref(),
            Some("Gray[Error Diffusion]")
        );
    }

    fn profile_with_sources(sources: &[&str]) -> Profile {
        let strings = |name: &str, values: &[&str]| OptDesc {
            name: name.to_owned(),
            ty: OptType::String,
            unit: Unit::None,
            constraint: Constraint::Strings(s(values)),
            active: true,
            settable: true,
        };
        let device = DeviceInfo {
            name: "test:0".to_owned(),
            vendor: String::new(),
            model: String::new(),
            kind: String::new(),
        };
        let opts = [
            strings("mode", &["True Gray", "24bit Color[Fast]"]),
            strings("source", sources),
        ];
        Profile::from_options(device, &opts).unwrap()
    }

    #[test]
    fn duplex_source_pairs_with_the_simplex_feeder() {
        // brscan4 0.4.11 for a model with a duplex ADF (e.g. MFC-9340CDW).
        let p = profile_with_sources(&[
            "FlatBed",
            "Automatic Document Feeder(left aligned)",
            "Automatic Document Feeder(left aligned,Duplex)",
            "Automatic Document Feeder(centrally aligned)",
            "Automatic Document Feeder(centrally aligned,Duplex)",
        ]);
        assert_eq!(
            p.feeder,
            Some(Some("Automatic Document Feeder(left aligned)".to_owned()))
        );
        assert_eq!(
            p.adf_duplex.as_deref(),
            Some("Automatic Document Feeder(left aligned,Duplex)")
        );
        // hpaio calls it just "Duplex".
        let p = profile_with_sources(&["Flatbed", "ADF", "Duplex"]);
        assert_eq!(p.feeder, Some(Some("ADF".to_owned())));
        assert_eq!(p.adf_duplex.as_deref(), Some("Duplex"));
        // A simplex-only feeder (the DCP-L2540DW) has no duplex.
        let p = profile_with_sources(&["FlatBed", "Automatic Document Feeder(left aligned)"]);
        assert!(!p.duplex());
    }

    fn profile_with_size(w_mm: f64, h_mm: f64) -> Profile {
        let range = |max: f64| Constraint::Range {
            min: 0.0,
            max,
            quant: 0.1,
        };
        let opt = |name: &str, ty, unit, constraint| OptDesc {
            name: name.to_owned(),
            ty,
            unit,
            constraint,
            active: true,
            settable: true,
        };
        let device = DeviceInfo {
            name: "test:0".to_owned(),
            vendor: String::new(),
            model: String::new(),
            kind: String::new(),
        };
        let opts = [
            opt(
                "mode",
                OptType::String,
                Unit::None,
                Constraint::Strings(s(&["True Gray", "24bit Color[Fast]"])),
            ),
            opt("tl-x", OptType::Fixed, Unit::Mm, range(w_mm)),
            opt("tl-y", OptType::Fixed, Unit::Mm, range(h_mm)),
            opt("br-x", OptType::Fixed, Unit::Mm, range(w_mm)),
            opt("br-y", OptType::Fixed, Unit::Mm, range(h_mm)),
        ];
        Profile::from_options(device, &opts).unwrap()
    }

    #[test]
    fn brother_width_snaps_to_letter_but_a4_and_a3_stay_exact() {
        // brscan4 reports 211.9 mm (2503 units) for 8.5 in scanners (2 mm margins).
        assert_eq!(profile_with_size(211.9, 355.6).max_width, 2550);
        assert_eq!(profile_with_size(211.9, 355.6).max_height, 4200);
        // Slightly wider sensor margin (215.0 mm = 2539) also snaps to 8.5 in.
        assert_eq!(profile_with_size(215.0, 297.0).max_width, 2550);
        // True A4-only (210 mm = 2480) stays A4.
        assert_eq!(profile_with_size(210.0, 297.0).max_width, 2480);
        // Wider beds (A3 = 297 mm) stay unchanged.
        assert_eq!(profile_with_size(297.0, 420.0).max_width, 3508);
    }

    #[test]
    fn apply_clamps_letter_legal_and_right_margin_crops() {
        use crate::backend::Backend;
        use crate::backend::fake::{FakeBackend, FakeDevice};

        let dev = FakeDevice::brother_duplex_adf("fake:mfc", "MFC-9340CDW");
        let profile = Profile::from_options(dev.info.clone(), &dev.options).unwrap();
        assert_eq!((profile.max_width, profile.max_height), (2550, 4200));

        let backend = FakeBackend::new(vec![dev]);
        let mut session = backend.open("fake:mfc").unwrap();
        // Full US Legal fits and clamps br-x cleanly to 211.9 mm.
        let legal = PageRequest {
            source: InputSource::Feeder,
            duplex: true,
            color: ColorMode::Rgb24,
            resolution: 300,
            region: (0, 0, 2550, 4200),
        };
        apply(&profile, session.as_mut(), &legal).unwrap();

        // Tiny crop inside the 4 mm right optical margin still yields tl-x < br-x.
        let margin_crop = PageRequest {
            source: InputSource::Platen,
            duplex: false,
            color: ColorMode::Rgb24,
            resolution: 300,
            region: (2510, 0, 40, 300),
        };
        apply(&profile, session.as_mut(), &margin_crop).unwrap();
    }
}
