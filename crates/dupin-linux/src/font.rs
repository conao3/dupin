pub fn installed_families() -> Vec<String> {
    let Ok(output) = dupin_spawn::Command::new("fc-list")
        .args(["--format", "%{family}\n"])
        .output()
    else {
        return Vec::new();
    };
    let mut families: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    families.sort();
    families.dedup();
    families
}
