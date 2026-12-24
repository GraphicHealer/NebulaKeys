//! Login-screen support for Plasma Login Manager: the status probe the
//! settings page, the first-run tour, and install.sh all share.
//!
//! The greeter's compositor is started by a systemd *user* unit for the
//! `plasmalogin` account, with KWin's `--inputmethod` argument naming the
//! on-screen keyboard (plasma-keyboard out of the box). Enabling
//! NebulaKeys there is one drop-in that swaps that argument; removing it
//! returns the packaged default.

use std::path::PathBuf;

/// The user unit that starts the greeter's KWin.
const UNIT: &str = "plasma-login-kwin_wayland.service";

/// Our drop-in's basename inside the unit's `.d` directory.
const DROPIN: &str = "nebulakeys.conf";

/// The shipped unit file: only a system with plasmalogin has it.
fn unit_path() -> PathBuf {
    PathBuf::from("/usr/lib/systemd/user").join(UNIT)
}

/// Where install.sh/the helper writes our drop-in.
pub fn dropin_path() -> PathBuf {
    PathBuf::from("/etc/systemd/user").join(format!("{UNIT}.d")).join(DROPIN)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The drop-in is in place.
    Enabled,
    /// plasmalogin exists and NebulaKeys is system-installed; off.
    Disabled,
    /// Compatible, but the greeter can't exec a per-user binary.
    NeedsSystemInstall,
    /// No plasmalogin (SDDM, GDM, ...).
    Unsupported,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Enabled => "enabled",
            Status::Disabled => "disabled",
            Status::NeedsSystemInstall => "needs-system-install",
            Status::Unsupported => "unsupported",
        }
    }
}

pub fn status() -> Status {
    if !unit_path().exists() {
        return Status::Unsupported;
    }
    let system_installed = ["/usr/bin/nebulakeys", "/usr/local/bin/nebulakeys"].iter().any(|path| std::path::Path::new(path).exists());
    if !system_installed {
        return Status::NeedsSystemInstall;
    }
    let ours = std::fs::read_to_string(dropin_path()).is_ok_and(|text| text.contains("nebulakeys"));
    if ours { Status::Enabled } else { Status::Disabled }
}
