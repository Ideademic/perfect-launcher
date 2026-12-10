//! What computer are we on, in Mojang's vocabulary.

/// `CreateProcess` flag that keeps a child (Java, installers) from opening a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Installed memory (RAM) in MB, if it can be found out.
#[cfg(target_os = "macos")]
pub fn total_memory_mb() -> Option<u64> {
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(bytes / (1024 * 1024))
}

/// Installed memory (RAM) in MB, if it can be found out.
#[cfg(windows)]
pub fn total_memory_mb() -> Option<u64> {
    // MEMORYSTATUSEX, as GlobalMemoryStatusEx (kernel32) fills it.
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32, memory_load: u32, total_phys: u64, avail_phys: u64, total_page_file: u64,
        avail_page_file: u64, total_virtual: u64, avail_virtual: u64, avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32; }
    let mut m = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32, memory_load: 0, total_phys: 0, avail_phys: 0, total_page_file: 0,
        avail_page_file: 0, total_virtual: 0, avail_virtual: 0, avail_extended_virtual: 0,
    };
    // SAFETY: `m` is a properly sized MEMORYSTATUSEX with its length set, as the API requires.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    (ok != 0 && m.total_phys > 0).then(|| m.total_phys / (1024 * 1024))
}

/// Installed memory (RAM) in MB, if it can be found out.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn total_memory_mb() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = info.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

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

#[cfg(test)]
mod tests {
    #[test]
    fn knows_installed_memory() {
        let mb = super::total_memory_mb().expect("installed memory");
        assert!(mb >= 1024, "{mb} MB");
    }
}
