use std::path::Path;

pub fn platform_uuid() -> Option<String> {
    None
}

pub fn computer_name() -> Option<String> {
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok()?;
    Some(name.trim_end().to_owned())
}

pub fn request_download(_path: &Path) {}
