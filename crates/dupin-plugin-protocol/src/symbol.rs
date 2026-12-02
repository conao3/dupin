pub const SYMBOL_PREFIX: &str = "sf:";
pub const MAX_SYMBOL_NAME: usize = 64;

pub fn is_symbol_name(name: &str) -> bool {
    (1..=MAX_SYMBOL_NAME).contains(&name.len())
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}
