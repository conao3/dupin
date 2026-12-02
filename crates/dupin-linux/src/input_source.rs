#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Ascii,
    Id(String),
}

pub enum Previous {}

impl Previous {
    pub fn restore(self) {
        match self {}
    }
}

pub fn select(_: &Target) -> Option<Previous> {
    None
}
