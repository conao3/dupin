#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    Idle,
    Checking,
    Downloading,
    Current,
    Failed(String),
    Ready(String),
    Download { url: String },
}

impl Status {
    pub fn text(&self, auto_update: bool, download_only: bool) -> String {
        match self {
            Status::Off => "Off".into(),
            Status::Checking => "Checking…".into(),
            Status::Downloading => "Downloading…".into(),
            Status::Failed(e) => format!("Couldn't update: {}", e.lines().next().unwrap_or_default()),
            Status::Ready(version) => format!("Ready: {version}"),
            Status::Download { .. } => "Download only".into(),
            Status::Idle | Status::Current if download_only => "Download only".into(),
            Status::Idle if !auto_update => "Off".into(),
            Status::Idle => "Not checked yet".into(),
            Status::Current => "Up to date".into(),
        }
    }

    pub fn outcome(&self, version: &str) -> String {
        match self {
            Status::Off => "Updates are off for this copy of Dupin.".into(),
            Status::Idle => "Dupin hasn't checked for updates yet.".into(),
            Status::Checking => "Dupin is already checking for updates.".into(),
            Status::Downloading => "Dupin is downloading an update.".into(),
            Status::Current => format!("Dupin {version} is up to date."),
            Status::Failed(e) => format!("Couldn't update Dupin. {}", e.lines().next().unwrap_or_default()),
            Status::Ready(new) => format!("Dupin {new} is ready. It installs when the launcher closes."),
            Status::Download { url } => {
                format!("Dupin can't replace itself here. Download the update from {url}")
            }
        }
    }

    pub fn can_check(&self) -> bool {
        matches!(
            self,
            Status::Idle | Status::Current | Status::Failed(_) | Status::Download { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_says_what_update_dupin_found() {
        let said = |status: Status| status.outcome("1.0");
        assert_eq!(said(Status::Current), "Dupin 1.0 is up to date.");
        assert_eq!(
            said(Status::Failed("offline\nmore".into())),
            "Couldn't update Dupin. offline"
        );
        assert!(said(Status::Ready("1.1".into())).starts_with("Dupin 1.1 is ready"));
        assert!(
            said(Status::Download {
                url: "https://example.com/d".into()
            })
            .ends_with("https://example.com/d")
        );
        assert!(said(Status::Downloading).contains("downloading"));
        assert!(said(Status::Off).contains("off"));
    }

    #[test]
    fn says_where_the_updater_is() {
        let text = |status: Status| status.text(true, false);
        assert_eq!(text(Status::Off), "Off");
        assert_eq!(text(Status::Idle), "Not checked yet");
        assert_eq!(text(Status::Checking), "Checking…");
        assert_eq!(text(Status::Downloading), "Downloading…");
        assert_eq!(text(Status::Current), "Up to date");
        assert_eq!(text(Status::Ready("0.3.0".into())), "Ready: 0.3.0");
        assert_eq!(
            text(Status::Failed("/usr/bin/curl failed: timed out\nmore".into())),
            "Couldn't update: /usr/bin/curl failed: timed out"
        );
        assert_eq!(Status::Idle.text(false, false), "Off");
        assert_eq!(Status::Current.text(false, false), "Up to date");
        assert_eq!(Status::Current.text(true, true), "Download only");
        assert_eq!(
            text(Status::Download {
                url: "https://example.com/Dupin.zip".into()
            }),
            "Download only"
        );
    }

    #[test]
    fn checks_only_when_nothing_is_under_way() {
        assert!(Status::Current.can_check());
        assert!(Status::Failed("x".into()).can_check());
        assert!(!Status::Off.can_check());
        assert!(!Status::Checking.can_check());
        assert!(!Status::Downloading.can_check());
        assert!(!Status::Ready("0.3.0".into()).can_check());
    }
}
