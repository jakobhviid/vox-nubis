//! The product's names and notice, in one place for every platform (SPEC.md, "Names").

/// The app's name, as people see it.
pub const NAME: &str = "Vox Nubis";

/// The app's identifier: the desktop entry, the D-Bus name, the icon and the Mac's bundle identifier.
pub const APP_ID: &str = "dev.hviid.VoxNubis";

/// The name with what it works with, for stores, package descriptions and the About window's subtitle.
pub const FULL_NAME: &str = "Vox Nubis for Nextcloud Talk";

/// This build's version: the one its release was built as (`VOX_NUBIS_VERSION`, from `ci/version.sh`, which the
/// release tarball and the Flatpak's source set), else Cargo's, 0.0.0 for a build of one's own.
pub const VERSION: &str = match option_env!("VOX_NUBIS_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};

/// The non-affiliation notice (SPEC.md, "The non-affiliation notice"), word for word everywhere it shows.
pub const NOTICE: &str = "Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, \
or sponsored by Nextcloud GmbH. \u{201c}Nextcloud\u{201d} and \u{201c}Nextcloud Talk\u{201d} are used only to describe \
the server this software works with, and remain the marks of their owner.";

/// The app icon chosen in Preferences (DESIGN.md, "The icon"): the cloud on its tile, the default, or the cloud alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppIcon {
    #[default]
    Tile,
    Cloud,
}

impl AppIcon {
    /// Every choice, in the order Preferences shows them.
    pub const ALL: [AppIcon; 2] = [AppIcon::Tile, AppIcon::Cloud];

    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Tile => "tile",
            Self::Cloud => "cloud",
        }
    }

    /// From its name in the settings; the tile for anything else.
    pub fn parse(key: &str) -> Self {
        match key {
            "cloud" => Self::Cloud,
            _ => Self::Tile,
        }
    }

    /// Its icon's name, as its drawing is named (`linux/packaging/icons`): the app's ID for the tile.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Tile => APP_ID,
            Self::Cloud => "dev.hviid.VoxNubis-cloud",
        }
    }
}

/// What the app calls itself to the server, which Nextcloud shows on the app password it makes.
pub fn user_agent(platform: &str) -> String {
    format!("{NAME} ({platform})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_unofficial_and_names_the_owner() {
        assert!(NOTICE.contains("unofficial"));
        assert!(NOTICE.contains("Nextcloud GmbH"));
    }

    #[test]
    fn an_app_icon_reads_back_from_its_key_and_anything_else_is_the_tile() {
        for icon in AppIcon::ALL {
            assert_eq!(AppIcon::parse(icon.key()), icon);
            assert!(icon.icon_name().starts_with(APP_ID));
        }
        assert_eq!(AppIcon::parse(""), AppIcon::Tile);
        assert_eq!(AppIcon::parse("sand"), AppIcon::Tile);
    }

    #[test]
    fn the_user_agent_names_the_app_and_platform() {
        assert_eq!(user_agent("Linux"), "Vox Nubis (Linux)");
    }
}
