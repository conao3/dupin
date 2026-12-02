use zeroize::Zeroizing;

pub fn ask(_message: &str, _detail: &str, _confirm: &str) -> Option<Zeroizing<String>> {
    None
}
