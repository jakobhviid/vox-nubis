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

/// The non-affiliation notice (SPEC.md, "The non-affiliation notice"), word for word everywhere it shows, and in the
/// person's language where it is translated (`i18n::tr` as it shows).
// Translators: the non-affiliation notice in the About window. Keep its meaning exactly; the names stay as they are.
pub const NOTICE: &str = crate::i18n::to_translate("Vox Nubis is an independent, unofficial project. It is not affiliated with, endorsed by, \
or sponsored by Nextcloud GmbH. \u{201c}Nextcloud\u{201d} and \u{201c}Nextcloud Talk\u{201d} are used only to describe \
the server this software works with, and remain the marks of their owner.");

/// The app icon's four drawings (DESIGN.md, "The icon"): the cloud on its tile or alone, each by day or by night.
/// Preferences chooses one for the desktop's light style and one for its dark style (`AppIcon::DEFAULT_LIGHT`,
/// `AppIcon::DEFAULT_DARK`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppIcon {
    #[default]
    Tile,
    Cloud,
    TileNight,
    CloudNight,
}

impl AppIcon {
    /// Every choice, in the order Preferences shows them: by day, then by night.
    pub const ALL: [AppIcon; 4] = [AppIcon::Tile, AppIcon::Cloud, AppIcon::TileNight, AppIcon::CloudNight];

    /// The light style's when none is chosen: the tile by day.
    pub const DEFAULT_LIGHT: AppIcon = AppIcon::Tile;

    /// The dark style's when none is chosen: the tile by night.
    pub const DEFAULT_DARK: AppIcon = AppIcon::TileNight;

    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::Tile => "tile",
            Self::Cloud => "cloud",
            Self::TileNight => "tile-night",
            Self::CloudNight => "cloud-night",
        }
    }

    /// From its name in the settings; None for anything else.
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|icon| icon.key() == key)
    }

    /// The same drawing by night: the dark style's when only the light style's was ever chosen (the settings of a
    /// version with one choice for both).
    pub fn by_night(self) -> Self {
        match self {
            Self::Tile | Self::TileNight => Self::TileNight,
            Self::Cloud | Self::CloudNight => Self::CloudNight,
        }
    }

    /// Its icon's name, as its drawing is named (`linux/packaging/icons`): the app's ID for the tile by day.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Tile => APP_ID,
            Self::Cloud => "dev.hviid.VoxNubis-cloud",
            Self::TileNight => "dev.hviid.VoxNubis-night",
            Self::CloudNight => "dev.hviid.VoxNubis-cloud-night",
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
    fn an_app_icon_reads_back_from_its_key_and_anything_else_is_none() {
        for icon in AppIcon::ALL {
            assert_eq!(AppIcon::parse(icon.key()), Some(icon));
            assert!(icon.icon_name().starts_with(APP_ID));
            assert_eq!(icon.by_night().by_night(), icon.by_night());
        }
        assert_eq!(AppIcon::parse(""), None);
        assert_eq!(AppIcon::parse("sand"), None);
        assert_eq!(AppIcon::Cloud.by_night(), AppIcon::CloudNight);
        assert_eq!(AppIcon::DEFAULT_LIGHT.by_night(), AppIcon::DEFAULT_DARK);
    }

    #[test]
    fn the_user_agent_names_the_app_and_platform() {
        assert_eq!(user_agent("Linux"), "Vox Nubis (Linux)");
    }
}
