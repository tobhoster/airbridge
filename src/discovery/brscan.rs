//! Brother network scanners need registering with brscan4 before SANE sees
//! them. `brsaneconfig4` exits 0 even when it did nothing (an existing name
//! is "already registered" and keeps its old IP), so every change is
//! remove-then-add and is verified against the config file it writes.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BrscanError {
    #[error("brsaneconfig4 failed: {0}")]
    Command(String),
    #[error("brsaneconfig4 did not register {0}")]
    NotRegistered(String),
}

pub trait Brscan: Send + Sync + 'static {
    /// brscan4's own spelling of `model` (matched ignoring case); `None` when
    /// brscan4 cannot drive it. brsaneconfig4 is case-sensitive and records a
    /// misspelled model as `Unknown`.
    fn listed_model(&self, model: &str) -> Option<&str>;
    /// Register (or re-register with a new address) a network scanner.
    fn register(&self, name: &str, model: &str, ip: Ipv4Addr) -> Result<(), BrscanError>;
    fn unregister(&self, name: &str) -> Result<(), BrscanError>;
}

pub struct Brsaneconfig4 {
    bin: PathBuf,
    config: PathBuf,
    /// Upper-cased model -> brscan4's spelling.
    models: BTreeMap<String, String>,
}

/// Model names from brscan4's `models4/*.ini` (`0x0328,213,2,"DCP-L2540DW",133,4`).
pub fn parse_models(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .filter_map(|l| l.split('"').nth(1))
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
}

impl Brsaneconfig4 {
    /// `None` when brscan4 is not installed.
    pub fn detect(root: &Path) -> Option<Self> {
        let bin = root.join("brsaneconfig4");
        if !bin.exists() {
            return None;
        }
        Some(Self::new(
            bin,
            root.join("brsanenetdevice4.cfg"),
            &root.join("models4"),
        ))
    }

    pub fn new(bin: PathBuf, config: PathBuf, models_dir: &Path) -> Self {
        let mut models = BTreeMap::new();
        if let Ok(dir) = std::fs::read_dir(models_dir) {
            for entry in dir.flatten() {
                if let Ok(text) = std::fs::read_to_string(entry.path()) {
                    models.extend(parse_models(&text).map(|m| (m.to_ascii_uppercase(), m)));
                }
            }
        }
        tracing::info!(models = models.len(), "brscan4 found");
        Self {
            bin,
            config,
            models,
        }
    }

    fn run(&self, args: &[&str]) -> Result<String, BrscanError> {
        let out = Command::new(&self.bin)
            .args(args)
            .output()
            .map_err(|e| BrscanError::Command(e.to_string()))?;
        if !out.status.success() {
            return Err(BrscanError::Command(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// (name, ip) entries from the config file.
    fn entries(&self) -> Vec<(String, String)> {
        std::fs::read_to_string(&self.config)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("DEVICE=")?;
                let name = rest.split(',').next()?.trim().to_owned();
                let ip = l
                    .split("IP-ADDRESS=")
                    .nth(1)
                    .map(|s| s.trim().to_owned())
                    .unwrap_or_default();
                Some((name, ip))
            })
            .collect()
    }
}

impl Brscan for Brsaneconfig4 {
    fn listed_model(&self, model: &str) -> Option<&str> {
        self.models
            .get(&model.to_ascii_uppercase())
            .map(String::as_str)
    }

    fn register(&self, name: &str, model: &str, ip: Ipv4Addr) -> Result<(), BrscanError> {
        check_name(name)?;
        let ip_s = ip.to_string();
        let current: Vec<(String, String)> = self
            .entries()
            .into_iter()
            .filter(|(n, _)| n == name)
            .collect();
        if current.len() == 1 && current[0].1 == ip_s {
            return Ok(());
        }
        if !current.is_empty() {
            self.unregister(name)?;
        }
        self.run(&[
            "-a",
            &format!("name={name}"),
            &format!("model={model}"),
            &format!("ip={ip_s}"),
        ])?;
        let after: Vec<(String, String)> = self
            .entries()
            .into_iter()
            .filter(|(n, _)| n == name)
            .collect();
        if after.len() == 1 && after[0].1 == ip_s {
            tracing::info!(name, model, ip = %ip_s, "registered with brscan4");
            Ok(())
        } else {
            Err(BrscanError::NotRegistered(format!("{name} at {ip_s}")))
        }
    }

    fn unregister(&self, name: &str) -> Result<(), BrscanError> {
        check_name(name)?;
        // brsaneconfig4 removes one entry per call; repeat until none is left.
        for _ in 0..8 {
            if !self.entries().iter().any(|(n, _)| n == name) {
                return Ok(());
            }
            self.run(&["-r", name])?;
        }
        Err(BrscanError::Command(format!("could not remove {name}")))
    }
}

/// brsaneconfig4 accepts only `[A-Za-z0-9_-]` in a device name, and `-r`
/// pastes the name unquoted into a shell command.
pub fn is_device_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Refuse any name `is_device_name` rejects before it reaches brsaneconfig4.
fn check_name(name: &str) -> Result<(), BrscanError> {
    if is_device_name(name) {
        Ok(())
    } else {
        Err(BrscanError::Command(format!(
            "invalid device name {name:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registrar(tag: &str) -> (Brsaneconfig4, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "airbridge-brscan-unit-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("models4")).unwrap();
        std::fs::write(
            dir.join("models4/ext_6.ini"),
            "[Support Model]\n0x02b0,117,1,\"MFC-9340CDW\",133,4\n0x0400,1,1,\"ADS-2600We\",133,4\n",
        )
        .unwrap();
        // No binary at `missing`: a call that reached it would fail differently.
        let brscan = Brsaneconfig4::new(dir.join("missing"), dir.join("cfg"), &dir.join("models4"));
        (brscan, dir)
    }

    #[test]
    fn listed_model_returns_brscan4s_spelling() {
        let (brscan, dir) = registrar("listed");
        assert_eq!(brscan.listed_model("mfc-9340cdw"), Some("MFC-9340CDW"));
        assert_eq!(brscan.listed_model("MFC-9340CDW"), Some("MFC-9340CDW"));
        assert_eq!(brscan.listed_model("ADS-2600WE"), Some("ADS-2600We"));
        assert_eq!(brscan.listed_model("MFC-9999"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_outside_brscan4s_charset_never_reach_the_binary() {
        let (brscan, dir) = registrar("names");
        let ip = Ipv4Addr::new(192, 168, 1, 2);
        for name in ["", "a b", "x';touch /tmp/x;echo '", "caf\u{e9}"] {
            let refused = Err(BrscanError::Command(format!(
                "invalid device name {name:?}"
            )));
            assert_eq!(brscan.register(name, "MFC-9340CDW", ip), refused);
            assert_eq!(brscan.unregister(name), refused);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
