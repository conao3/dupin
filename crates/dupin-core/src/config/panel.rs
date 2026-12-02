use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "String", into = "String")]
pub enum InputSource {
    #[default]
    Ascii,
    Keep,
    Id(String),
}

impl From<String> for InputSource {
    fn from(value: String) -> Self {
        match value.as_str() {
            "ascii" => InputSource::Ascii,
            "keep" => InputSource::Keep,
            _ => InputSource::Id(value),
        }
    }
}

impl From<InputSource> for String {
    fn from(value: InputSource) -> Self {
        match value {
            InputSource::Ascii => "ascii".into(),
            InputSource::Keep => "keep".into(),
            InputSource::Id(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    #[default]
    Center,
    Top,
    Bottom,
}

impl Position {
    pub fn grows_up(self) -> bool {
        self == Position::Bottom
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "RowsValue", into = "RowsValue")]
pub enum Rows {
    #[default]
    Auto,
    Count(u8),
}

impl Rows {
    pub const MIN: u8 = 3;
    pub const MAX: u8 = 16;
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum RowsValue {
    Name(String),
    Count(i64),
}

impl TryFrom<RowsValue> for Rows {
    type Error = String;

    fn try_from(value: RowsValue) -> Result<Self, String> {
        match value {
            RowsValue::Name(name) if name == "auto" => Ok(Rows::Auto),
            RowsValue::Count(count) if (i64::from(Rows::MIN)..=i64::from(Rows::MAX)).contains(&count) => {
                Ok(Rows::Count(count as u8))
            }
            _ => Err(format!(
                "rows must be \"auto\" or a count from {} to {}",
                Rows::MIN,
                Rows::MAX
            )),
        }
    }
}

impl From<Rows> for RowsValue {
    fn from(rows: Rows) -> Self {
        match rows {
            Rows::Auto => RowsValue::Name("auto".into()),
            Rows::Count(count) => RowsValue::Count(i64::from(count)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplaySelection {
    #[default]
    Mouse,
    Main,
    Active,
}

#[cfg(test)]
mod tests {
    use super::{DisplaySelection, InputSource, Position, Rows};
    use crate::config::Config;

    #[test]
    fn reads_the_display_selection() {
        assert_eq!(Config::default().display, DisplaySelection::Mouse);
        for (name, expected) in [
            ("mouse", DisplaySelection::Mouse),
            ("main", DisplaySelection::Main),
            ("active", DisplaySelection::Active),
        ] {
            let config = Config::parse(&format!("display = \"{name}\"")).unwrap();
            assert_eq!(config.display, expected);
            assert_eq!(serde_json::to_value(&config).unwrap()["display"], name);
        }
        assert!(Config::parse("display = \"other\"").is_err());
    }

    #[test]
    fn reads_the_position() {
        assert_eq!(Config::default().position, Position::Center);
        assert_eq!(
            Config::parse("position = \"top\"").unwrap().position,
            Position::Top
        );
        assert_eq!(
            Config::parse("position = \"bottom\"").unwrap().position,
            Position::Bottom
        );
        assert!(Position::Bottom.grows_up());
        assert!(!Position::Top.grows_up() && !Position::Center.grows_up());
        assert!(Config::parse("position = \"middle\"").is_err());
    }

    #[test]
    fn reads_the_row_count() {
        assert_eq!(Config::default().rows, Rows::Auto);
        let read = |v: &str| Config::parse(&format!("rows = {v}")).map(|config| config.rows);
        assert_eq!(read("\"auto\"").unwrap(), Rows::Auto);
        assert_eq!(read("3").unwrap(), Rows::Count(3));
        assert_eq!(read("16").unwrap(), Rows::Count(16));
        for bad in ["0", "2", "17", "-3", "\"many\"", "8.5"] {
            assert!(read(bad).is_err(), "{bad}");
        }
        for (rows, written) in [(Rows::Auto, "\"auto\""), (Rows::Count(12), "12")] {
            let config = Config {
                rows,
                ..Config::default()
            };
            assert!(
                toml::to_string(&config)
                    .unwrap()
                    .contains(&format!("rows = {written}\n"))
            );
            assert_eq!(
                Config::parse(&toml::to_string(&config).unwrap()).unwrap().rows,
                rows
            );
        }
    }

    #[test]
    fn reads_the_input_source() {
        assert_eq!(Config::default().input_source, InputSource::Ascii);
        let read = |v: &str| {
            Config::parse(&format!("input_source = \"{v}\""))
                .unwrap()
                .input_source
        };
        assert_eq!(read("keep"), InputSource::Keep);
        assert_eq!(
            read("com.apple.keylayout.ABC"),
            InputSource::Id("com.apple.keylayout.ABC".into())
        );
    }
}
