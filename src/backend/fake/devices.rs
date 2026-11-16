//! Option sets of real scanners, for the fake backend to serve.

use crate::backend::{Constraint, DeviceInfo, OptDesc, OptType, Unit};

#[derive(Clone, Debug)]
pub struct FakeDevice {
    pub info: DeviceInfo,
    pub options: Vec<OptDesc>,
}

impl FakeDevice {
    /// The option set brscan4 reports for a Brother DCP-L2540DW (captured from
    /// `scanimage -A` against the Dell MFP E514dw).
    pub fn brother_dcp_l2540dw(name: &str, model: &str) -> Self {
        let range = |max: f64| Constraint::Range {
            min: 0.0,
            max,
            quant: 0.0999908,
        };
        let opt = |name: &str, ty, unit, constraint, active| OptDesc {
            name: name.to_owned(),
            ty,
            unit,
            constraint,
            active,
            settable: true,
        };
        Self {
            info: DeviceInfo {
                name: name.to_owned(),
                vendor: "Brother".to_owned(),
                model: model.to_owned(),
                kind: "DCP-L2540DW".to_owned(),
            },
            options: vec![
                opt(
                    "mode",
                    OptType::String,
                    Unit::None,
                    Constraint::Strings(
                        [
                            "Black & White",
                            "Gray[Error Diffusion]",
                            "True Gray",
                            "24bit Color[Fast]",
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                    ),
                    true,
                ),
                opt(
                    "resolution",
                    OptType::Int,
                    Unit::Dpi,
                    Constraint::Words(vec![
                        100., 150., 200., 300., 400., 600., 1200., 2400., 4800., 9600.,
                    ]),
                    true,
                ),
                opt(
                    "source",
                    OptType::String,
                    Unit::None,
                    Constraint::Strings(
                        [
                            "FlatBed",
                            "Automatic Document Feeder(left aligned)",
                            "Automatic Document Feeder(centrally aligned)",
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                    ),
                    true,
                ),
                opt(
                    "brightness",
                    OptType::Int,
                    Unit::Percent,
                    Constraint::Range {
                        min: -50.,
                        max: 50.,
                        quant: 1.,
                    },
                    false,
                ),
                opt(
                    "contrast",
                    OptType::Int,
                    Unit::Percent,
                    Constraint::Range {
                        min: -50.,
                        max: 50.,
                        quant: 1.,
                    },
                    false,
                ),
                opt("tl-x", OptType::Fixed, Unit::Mm, range(211.9), true),
                opt("tl-y", OptType::Fixed, Unit::Mm, range(355.6), true),
                opt("br-x", OptType::Fixed, Unit::Mm, range(211.9), true),
                opt("br-y", OptType::Fixed, Unit::Mm, range(355.6), true),
            ],
        }
    }

    /// A flatbed-only device whose only gray mode is plain "Gray".
    pub fn simple_flatbed(name: &str, vendor: &str, model: &str, kind: &str) -> Self {
        let mut dev = Self::brother_dcp_l2540dw(name, model);
        dev.info.vendor = vendor.to_owned();
        dev.info.kind = kind.to_owned();
        dev.options.retain(|o| o.name != "source");
        if let Some(mode) = dev.options.iter_mut().find(|o| o.name == "mode") {
            mode.constraint =
                Constraint::Strings(["Lineart", "Gray", "Color"].map(str::to_owned).to_vec());
        }
        if let Some(res) = dev.options.iter_mut().find(|o| o.name == "resolution") {
            res.constraint = Constraint::Words(vec![75., 150., 300., 600.]);
        }
        dev
    }

    /// A Brother with a duplex feeder: brscan4's full source list (strings
    /// from libsane-brother4 0.4.11, e.g. for the MFC-9340CDW).
    pub fn brother_duplex_adf(name: &str, model: &str) -> Self {
        let mut dev = Self::brother_dcp_l2540dw(name, model);
        if let Some(source) = dev.options.iter_mut().find(|o| o.name == "source") {
            source.constraint = Constraint::Strings(
                [
                    "FlatBed",
                    "Automatic Document Feeder(left aligned)",
                    "Automatic Document Feeder(left aligned,Duplex)",
                    "Automatic Document Feeder(centrally aligned)",
                    "Automatic Document Feeder(centrally aligned,Duplex)",
                ]
                .map(str::to_owned)
                .to_vec(),
            );
        }
        dev
    }
}
