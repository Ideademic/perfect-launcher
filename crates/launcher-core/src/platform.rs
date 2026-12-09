//! What computer are we on, in Mojang's vocabulary.

/// `CreateProcess` flag that keeps a child (Java, installers) from opening a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os { MacOs, Windows, Linux }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch { X86_64, Aarch64, X86 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform { pub os: Os, pub arch: Arch }

impl Platform {
    pub fn current() -> Self {
        let os = if cfg!(target_os = "macos") { Os::MacOs }
            else if cfg!(target_os = "windows") { Os::Windows }
            else { Os::Linux };
        let arch = if cfg!(target_arch = "aarch64") { Arch::Aarch64 }
            else if cfg!(target_arch = "x86") { Arch::X86 }
            else { Arch::X86_64 };
        Platform { os, arch }
    }

    /// Name used in version-JSON `rules[].os.name`.
    pub fn rule_os_name(&self) -> &'static str {
        match self.os { Os::MacOs => "osx", Os::Windows => "windows", Os::Linux => "linux" }
    }

    /// Value Mojang compares against `rules[].os.arch`.
    pub fn rule_arch(&self) -> &'static str {
        match self.arch { Arch::X86_64 => "x86_64", Arch::Aarch64 => "arm64", Arch::X86 => "x86" }
    }

    /// Bitness substituted for `${arch}` in legacy native classifiers.
    pub fn bits(&self) -> &'static str {
        match self.arch { Arch::X86 => "32", _ => "64" }
    }

    /// Key in Mojang's Java runtime index.
    pub fn java_runtime_key(&self) -> &'static str {
        match (self.os, self.arch) {
            (Os::MacOs, Arch::Aarch64) => "mac-os-arm64",
            (Os::MacOs, _) => "mac-os",
            (Os::Windows, Arch::Aarch64) => "windows-arm64",
            (Os::Windows, Arch::X86) => "windows-x86",
            (Os::Windows, _) => "windows-x64",
            (Os::Linux, Arch::X86) => "linux-i386",
            (Os::Linux, _) => "linux",
        }
    }

    pub fn classpath_separator(&self) -> &'static str {
        if self.os == Os::Windows { ";" } else { ":" }
    }

    pub fn os_version() -> String {
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = std::process::Command::new("sw_vers").arg("-productVersion").output() {
                return String::from_utf8_lossy(&out.stdout).trim().to_string();
            }
        }
        String::new()
    }
}
